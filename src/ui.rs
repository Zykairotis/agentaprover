//! Native approval window, drawn with egui/eframe (pure Rust, no GTK/Qt).
//!
//! The window is intentionally a single-purpose modal: it shows exactly what
//! will run, who asked, and what kind of consent is required. It never touches
//! the password itself; the password step is delegated to the system Polkit
//! authentication agent, which runs `pkcheck` on a worker thread.

use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Label, Layout, Margin, Pos2, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};

use crate::cli::AuthMode;
use crate::polkit::{self, AuthOutcome};
use crate::request::{human_duration, Request};

const WINDOW_W: f32 = 540.0;
const WINDOW_H: f32 = 548.0;

const OUTER_MARGIN: f32 = 12.0;
const CARD_RADIUS: u8 = 14;
const PADDING: f32 = 18.0;
const BUTTON_H: f32 = 36.0;
const BUTTON_RADIUS: u8 = 9;
const APPROVE_W: f32 = 164.0;
const REJECT_W: f32 = 84.0;
const FOOTER_H: f32 = 32.0;
const PASSWORD_H: f32 = 40.0;
const ICON_W: f32 = 26.0;
const ICON_H: f32 = 32.0;
const ICON_TEXT_GAP: f32 = 44.0;
/// Below this many remaining seconds the footer hint switches to a warning
/// color so the expiry is harder to miss.
const URGENCY_SECS: u64 = 15;

const CARD_TOP: Color32 = Color32::from_rgb(0x23, 0x23, 0x28);
const CARD_BOTTOM: Color32 = Color32::from_rgb(0x16, 0x16, 0x1a);
const INNER_BG: Color32 = Color32::from_rgb(0x11, 0x11, 0x15);
const CODE_BG: Color32 = Color32::from_rgb(0x0c, 0x0c, 0x10);
const BORDER: Color32 = Color32::from_rgb(0x36, 0x36, 0x40);
const TEXT: Color32 = Color32::from_rgb(0xf1, 0xf1, 0xf4);
const MUTED: Color32 = Color32::from_rgb(0x99, 0x99, 0xa5);
const CODE_TEXT: Color32 = Color32::from_rgb(0xbf, 0xd0, 0xff);
const BLUE: Color32 = Color32::from_rgb(0x4d, 0x7d, 0xf6);
const BLUE_HOVER: Color32 = Color32::from_rgb(0x68, 0x92, 0xff);
const BLUE_TOP: Color32 = Color32::from_rgb(0x63, 0x93, 0xff);
const BLUE_BOTTOM: Color32 = Color32::from_rgb(0x3d, 0x67, 0xe6);
const BLUE_DEEP: Color32 = Color32::from_rgb(0x2f, 0x52, 0xc4);
const BLUE_DISABLED: Color32 = Color32::from_rgb(0x28, 0x33, 0x52);
const DANGER: Color32 = Color32::from_rgb(0xff, 0x74, 0x74);
const AMBER: Color32 = Color32::from_rgb(0xf5, 0xb5, 0x4a);
const HOLD_HINT: Color32 = Color32::from_rgb(0x9f, 0xb8, 0xff);
const REJECT_FILL_HOVER: Color32 = Color32::from_rgb(0x35, 0x23, 0x28);
const REJECT_FILL_PRESSED: Color32 = Color32::from_rgb(0x3d, 0x26, 0x2b);
const REJECT_BORDER_HOT: Color32 = Color32::from_rgb(0x8a, 0x4a, 0x52);
const REJECT_TEXT_HOT: Color32 = Color32::from_rgb(0xff, 0xa8, 0xa8);

/// A password that never appears in `Debug` output.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(password: String) -> Self {
        Self(password)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// What the caller should do after the window closes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Carries the sudo password when the request uses `--sudo`.
    Approved(Option<Secret>),
    Rejected,
    TimedOut,
    AuthFailed(String),
}

/// Show the approval window and block until the user decides, the request
/// expires, or authentication fails.
pub fn run(request: &Request, saved: Option<Secret>) -> Result<Decision> {
    let request = request.clone();
    let title = request.title.clone();
    let decision: Arc<Mutex<Option<Decision>>> = Arc::new(Mutex::new(None));
    let app = ApproverApp::new(request, saved, Arc::clone(&decision));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title.clone())
            .with_app_id("org.agentaprover.approve")
            .with_inner_size([WINDOW_W, WINDOW_H])
            .with_min_inner_size([WINDOW_W, WINDOW_H])
            .with_max_inner_size([WINDOW_W, WINDOW_H])
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_active(true)
            .with_taskbar(false)
            .with_window_level(egui::WindowLevel::AlwaysOnTop),
        centered: true,
        ..Default::default()
    };

    if let Err(err) = eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            configure_style(&cc.egui_ctx);
            Ok(Box::new(app) as Box<dyn eframe::App>)
        }),
    ) {
        return Err(anyhow::anyhow!("could not open the approval window: {err}"));
    }

    let decision = decision
        .lock()
        .map(|mut slot| slot.take())
        .unwrap_or(None)
        .unwrap_or(Decision::Rejected);
    Ok(decision)
}

struct ApproverApp {
    request: Request,
    decision: Arc<Mutex<Option<Decision>>>,
    deadline: Option<Instant>,
    hold_started: Option<Instant>,
    key_hold_started: Option<Instant>,
    auth_rx: Option<mpsc::Receiver<AuthOutcome>>,
    auth_started: Option<Instant>,
    auth_error: Option<String>,
    password: String,
    /// Last sudo password from the keyring; used when the field is left empty.
    saved: Option<Secret>,
    password_focused: bool,
    finished: bool,
}

impl ApproverApp {
    fn new(
        request: Request,
        saved: Option<Secret>,
        decision: Arc<Mutex<Option<Decision>>>,
    ) -> Self {
        let deadline = request
            .timeout
            .and_then(|timeout| Instant::now().checked_add(timeout));
        Self {
            request,
            decision,
            deadline,
            hold_started: None,
            key_hold_started: None,
            auth_rx: None,
            auth_started: None,
            auth_error: None,
            password: String::new(),
            saved,
            password_focused: false,
            finished: false,
        }
    }

    fn finish(&mut self, ctx: &egui::Context, decision: Decision) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Ok(mut slot) = self.decision.lock() {
            *slot = Some(decision);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn begin_approval(&mut self, ctx: &egui::Context) {
        if self.finished || self.auth_rx.is_some() {
            return;
        }

        if self.request.via_sudo && self.password.is_empty() && self.saved.is_none() {
            self.auth_error = Some("Enter your sudo password to continue.".to_string());
            return;
        }
        // `pkexec` performs its own privileged authorization, so asking Polkit
        // for this process as well would prompt for the password twice.
        if self.request.auth.needs_password() && self.request.as_user.is_none() {
            let (tx, rx) = mpsc::channel();
            self.auth_rx = Some(rx);
            self.auth_started = Some(Instant::now());
            self.auth_error = None;
            self.hold_started = None;
            self.key_hold_started = None;
            std::thread::spawn(move || {
                let _ = tx.send(polkit::check_authorization());
            });
            ctx.request_repaint();
        } else {
            let typed = std::mem::take(&mut self.password);
            let password = self.request.via_sudo.then(|| {
                if typed.is_empty() {
                    self.saved.clone().unwrap_or_else(|| Secret::new(typed))
                } else {
                    Secret::new(typed)
                }
            });
            self.finish(ctx, Decision::Approved(password));
        }
    }

    fn poll_auth(&mut self, ctx: &egui::Context) {
        let received = self.auth_rx.as_ref().map(|rx| rx.try_recv());
        match received {
            None => {}
            Some(Err(TryRecvError::Empty)) => {
                ctx.request_repaint_after(Duration::from_millis(60));
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.auth_rx = None;
                self.finish(
                    ctx,
                    Decision::AuthFailed(
                        "the authentication helper exited without a result".to_string(),
                    ),
                );
            }
            Some(Ok(outcome)) => {
                self.auth_rx = None;
                self.resume_timeout();
                match outcome {
                    AuthOutcome::Authorized => self.finish(ctx, Decision::Approved(None)),
                    AuthOutcome::Denied(message) => {
                        self.auth_error = Some(sanitize(&message));
                        self.hold_started = None;
                        self.key_hold_started = None;
                    }
                    AuthOutcome::Error(message) => {
                        self.finish(ctx, Decision::AuthFailed(sanitize(&message)));
                    }
                }
            }
        }
    }

    /// The request must not expire while the system password dialog is open.
    fn resume_timeout(&mut self) {
        if let (Some(deadline), Some(started)) = (self.deadline, self.auth_started.take()) {
            self.deadline = Some(deadline + started.elapsed());
        }
    }

    fn poll_timeout(&mut self, ctx: &egui::Context) {
        if self.auth_rx.is_some() {
            return;
        }
        let Some(deadline) = self.deadline else {
            return;
        };
        let now = Instant::now();
        if now >= deadline {
            self.finish(ctx, Decision::TimedOut);
            return;
        }
        let remaining = deadline.saturating_duration_since(now);
        ctx.request_repaint_after(remaining.min(Duration::from_millis(200)));
    }

    fn active_hold(&self) -> Option<Instant> {
        match (self.hold_started, self.key_hold_started) {
            (Some(pointer), Some(keyboard)) => Some(pointer.min(keyboard)),
            (pointer, keyboard) => pointer.or(keyboard),
        }
    }

    /// Hold modes require the gesture, except that a sudo password the user
    /// typed just now is already a deliberate act: only reusing the saved
    /// password needs the hold.
    fn needs_hold(&self) -> bool {
        self.request.auth.needs_hold() && (!self.request.via_sudo || self.reusing_saved_password())
    }

    fn reusing_saved_password(&self) -> bool {
        self.saved.is_some() && self.password.is_empty()
    }

    fn hold_progress(&self) -> f32 {
        if !self.needs_hold() || self.auth_rx.is_some() {
            return 0.0;
        }
        let Some(started) = self.active_hold() else {
            return 0.0;
        };
        let total = self.request.hold_duration.as_secs_f32().max(0.001);
        (started.elapsed().as_secs_f32() / total).clamp(0.0, 1.0)
    }

    fn expires_text(&self) -> String {
        match self.deadline {
            None => "Never".to_string(),
            Some(_) if self.auth_rx.is_some() => "Authenticating\u{2026}".to_string(),
            Some(deadline) => {
                let secs = deadline.saturating_duration_since(Instant::now()).as_secs();
                if secs >= 60 {
                    format!("{} min {} s", secs / 60, secs % 60)
                } else {
                    format!("{secs} s")
                }
            }
        }
    }

    fn draw(&mut self, ctx: &egui::Context, ui: &mut Ui) {
        let card = ui.max_rect().shrink(OUTER_MARGIN);
        paint_card(ui.painter(), card);

        let inner = card.shrink(PADDING);
        let password_h = if self.request.via_sudo {
            PASSWORD_H
        } else {
            0.0
        };
        let actions_h = password_h + BUTTON_H + 10.0 + FOOTER_H;
        let actions_rect = Rect::from_min_max(
            Pos2::new(inner.left(), inner.bottom() - actions_h),
            inner.max,
        );
        let body_rect = Rect::from_min_max(
            inner.min,
            Pos2::new(inner.right(), actions_rect.top() - 16.0),
        );

        ui.scope_builder(
            UiBuilder::new()
                .max_rect(body_rect)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.set_width(body_rect.width());
                self.body(ui, ctx);
            },
        );

        ui.scope_builder(
            UiBuilder::new()
                .max_rect(actions_rect)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.set_width(actions_rect.width());
                self.actions(ui, ctx);
            },
        );
    }

    fn body(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.header(ui, ctx);
                ui.add_space(14.0);
                self.reason(ui);
                ui.add_space(12.0);
                self.details(ui);
            });
    }

    fn header(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let width = ui.available_width();
        let text_width = (width - ICON_TEXT_GAP).max(80.0);
        let title_galley = ui.painter().layout(
            self.request.title.clone(),
            FontId::proportional(18.0),
            TEXT,
            text_width,
        );
        let (subtitle, subtitle_color) = match &self.request.description {
            Some(description) => (description.clone(), Color32::from_rgb(0xc6, 0xc6, 0xd1)),
            None => (
                format!(
                    "{} is requesting permission to run a command.",
                    self.request.requester
                ),
                MUTED,
            ),
        };
        let subtitle_galley = ui.painter().layout(
            subtitle,
            FontId::proportional(12.0),
            subtitle_color,
            text_width,
        );
        let title_h = title_galley.size().y;
        let content_h = title_h + 4.0 + subtitle_galley.size().y;
        let height = content_h.max(ICON_H) + 2.0;

        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::drag());
        if response.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        let icon_rect = Rect::from_min_size(
            Pos2::new(rect.left() + 2.0, rect.top() + (height - ICON_H) / 2.0),
            Vec2::new(ICON_W, ICON_H),
        );
        paint_shield(ui.painter(), icon_rect);

        let x = rect.left() + ICON_TEXT_GAP;
        let mut y = rect.top() + (height - content_h) / 2.0;
        ui.painter().galley(Pos2::new(x, y), title_galley, TEXT);
        y += title_h + 4.0;
        ui.painter()
            .galley(Pos2::new(x, y), subtitle_galley, subtitle_color);
    }

    fn reason(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("REASON FOR REQUEST").size(9.0).color(MUTED));
        ui.add_space(5.0);
        ui.add(
            Label::new(
                RichText::new(self.request.reason.as_str())
                    .size(13.0)
                    .color(TEXT),
            )
            .wrap()
            .selectable(true),
        );
    }

    fn details(&mut self, ui: &mut Ui) {
        egui::Frame::new()
            .fill(INNER_BG)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(10)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = Vec2::new(14.0, 0.0);

                field(ui, "COMMAND", &self.request.command_display, true);
                ui.add_space(9.0);
                field(
                    ui,
                    "RESOLVED EXECUTABLE",
                    &self.request.executable_display,
                    true,
                );
                ui.add_space(9.0);
                field(
                    ui,
                    "WORKING DIRECTORY",
                    &self.request.cwd.display().to_string(),
                    true,
                );

                ui.add_space(10.0);
                ui.painter().hline(
                    ui.available_rect_before_wrap().x_range(),
                    ui.cursor().top(),
                    Stroke::new(1.0_f32, BORDER),
                );
                ui.add_space(10.0);

                let requester = self.request.requester.clone();
                let privileges = privileges_text(&self.request);
                let auth = auth_text(&self.request);
                let expires = self.expires_text();

                ui.columns(2, |columns| {
                    field(&mut columns[0], "REQUESTED BY", &requester, false);
                    field(&mut columns[1], "EXECUTION PRIVILEGES", &privileges, false);
                });
                ui.add_space(9.0);
                ui.columns(2, |columns| {
                    field(&mut columns[0], "AUTHENTICATION", &auth, false);
                    field(&mut columns[1], "REQUEST EXPIRES IN", &expires, false);
                });
            });
    }

    /// Masked sudo password input; Enter approves in click modes.
    fn password_field(&mut self, ui: &mut Ui, ctx: &egui::Context, enabled: bool) {
        let hint = if self.saved.is_some() {
            "Leave empty to use the saved password"
        } else {
            "sudo password"
        };
        let mut entered = false;
        egui::Frame::new()
            .fill(CODE_BG)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(CornerRadius::same(BUTTON_RADIUS))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                let field = ui.add_enabled(
                    enabled,
                    egui::TextEdit::singleline(&mut self.password)
                        .password(true)
                        .frame(false)
                        .text_color(TEXT)
                        .hint_text(RichText::new(hint).color(MUTED))
                        .desired_width(f32::INFINITY),
                );
                if !self.password_focused {
                    field.request_focus();
                    self.password_focused = true;
                }
                entered =
                    field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            });
        ui.add_space(PASSWORD_H - 34.0);
        if entered {
            // Hold modes ignore Enter: the hold gesture is the consent.
            if !self.needs_hold() {
                self.begin_approval(ctx);
            }
        }
    }
    fn actions(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let busy = self.auth_rx.is_some();
        let enabled = !busy && !self.finished;
        let needs_hold = self.needs_hold();
        let time = ui.input(|input| input.time);
        if self.request.via_sudo {
            self.password_field(ui, ctx, enabled);
        }
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), BUTTON_H),
            Layout::right_to_left(Align::Center),
            |ui| {
                let progress = self.hold_progress();
                let label = if busy {
                    "Authenticating\u{2026}".to_string()
                } else if needs_hold {
                    match self.active_hold() {
                        Some(started) => {
                            let remaining =
                                self.request.hold_duration.saturating_sub(started.elapsed());
                            format!("Keep holding\u{2026} {:.1}s", remaining.as_secs_f32())
                        }
                        None => "Hold to approve".to_string(),
                    }
                } else {
                    "Approve".to_string()
                };

                let approve = draw_button(
                    ui,
                    &label,
                    APPROVE_W,
                    ButtonKind::Primary,
                    progress,
                    enabled,
                    time,
                );
                ui.add_space(8.0);
                let reject = draw_button(
                    ui,
                    "Reject",
                    REJECT_W,
                    ButtonKind::Secondary,
                    0.0,
                    enabled,
                    time,
                );

                if enabled {
                    if needs_hold {
                        if approve.is_pointer_button_down_on() {
                            match self.hold_started {
                                None => {
                                    self.hold_started = Some(Instant::now());
                                    ctx.request_repaint();
                                }
                                Some(started)
                                    if started.elapsed() >= self.request.hold_duration =>
                                {
                                    self.hold_started = None;
                                    self.begin_approval(ctx);
                                }
                                Some(_) => {}
                            }
                        } else {
                            self.hold_started = None;
                        }
                    } else if approve.clicked() {
                        self.begin_approval(ctx);
                    }
                    if reject.clicked() {
                        self.finish(ctx, Decision::Rejected);
                    }
                }

                if self.active_hold().is_some() {
                    ctx.request_repaint_after(Duration::from_millis(16));
                }
            },
        );

        ui.add_space(8.0);
        self.footer(ui, busy);
    }

    fn footer(&mut self, ui: &mut Ui, busy: bool) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            if busy {
                ui.spinner();
            }
            let (mut text, mut color) = if let Some(error) = &self.auth_error {
                (format!("Authentication failed: {error}"), DANGER)
            } else if busy {
                (
                    "Waiting for system authentication\u{2026}".to_string(),
                    MUTED,
                )
            } else if self.active_hold().is_some() {
                ("Keep holding to approve.".to_string(), HOLD_HINT)
            } else {
                (
                    footer_text(&self.request, self.reusing_saved_password()),
                    MUTED,
                )
            };
            if color == MUTED && !busy && self.auth_error.is_none() {
                if let Some(deadline) = self.deadline {
                    let secs = deadline.saturating_duration_since(Instant::now()).as_secs();
                    if secs <= URGENCY_SECS {
                        color = AMBER;
                        text = format!("Expires in {secs}s \u{2022} {text}");
                    }
                }
            }
            ui.add(Label::new(RichText::new(text).size(10.5).color(color)).wrap());
        });
    }
}

impl eframe::App for ApproverApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.finished {
            return;
        }

        self.poll_auth(ctx);
        if self.finished {
            return;
        }
        self.poll_timeout(ctx);
        if self.finished {
            return;
        }

        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) && self.auth_rx.is_none() {
            self.finish(ctx, Decision::Rejected);
            return;
        }

        // Keyboard equivalent of the approve button: Enter/Space activates it,
        // and hold modes require the key to be held for the same duration.
        if self.auth_rx.is_none() && !ctx.wants_keyboard_input() {
            let (enter, space_pressed, space_down) = ctx.input(|input| {
                (
                    input.key_pressed(egui::Key::Enter),
                    input.key_pressed(egui::Key::Space),
                    input.key_down(egui::Key::Space),
                )
            });

            if self.needs_hold() {
                if space_down {
                    match self.key_hold_started {
                        None => {
                            self.key_hold_started = Some(Instant::now());
                            ctx.request_repaint();
                        }
                        Some(started) if started.elapsed() >= self.request.hold_duration => {
                            self.key_hold_started = None;
                            self.begin_approval(ctx);
                            if self.finished {
                                return;
                            }
                        }
                        Some(_) => {}
                    }
                } else {
                    self.key_hold_started = None;
                }
                if self.key_hold_started.is_some() {
                    ctx.request_repaint_after(Duration::from_millis(16));
                }
            } else if enter || space_pressed {
                self.begin_approval(ctx);
                if self.finished {
                    return;
                }
            }
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                self.draw(ctx, ui);
            });
    }
}

fn configure_style(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.style_mut(|style| {
        style.visuals.panel_fill = Color32::TRANSPARENT;
        style.visuals.window_fill = Color32::TRANSPARENT;
        style.visuals.extreme_bg_color = INNER_BG;
        style.visuals.faint_bg_color = CARD_BOTTOM;
        style.visuals.selection.bg_fill = Color32::from_rgb(0x2f, 0x4f, 0xa8);
        style.visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
        style.visuals.widgets.noninteractive.fg_stroke.color = MUTED;
        style.visuals.widgets.inactive.fg_stroke.color = MUTED;
        style.visuals.widgets.hovered.fg_stroke.color = TEXT;
        style.visuals.widgets.active.fg_stroke.color = TEXT;
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.scroll.bar_width = 6.0;
        style.spacing.scroll.bar_inner_margin = 2.0;
        style.spacing.scroll.bar_outer_margin = 0.0;
    });
}

/// Card background: a soft drop shadow against the desktop (the window itself
/// is transparent), a top-to-bottom gradient, a crisp border and a faint inner
/// highlight that reads as a beveled edge.
fn paint_card(painter: &egui::Painter, card: Rect) {
    painter.rect_stroke(
        card.expand(3.0),
        CornerRadius::same(CARD_RADIUS + 3),
        Stroke::new(6.0_f32, Color32::from_black_alpha(90)),
        StrokeKind::Outside,
    );
    painter.rect_stroke(
        card.expand(7.0),
        CornerRadius::same(CARD_RADIUS + 7),
        Stroke::new(8.0_f32, Color32::from_black_alpha(30)),
        StrokeKind::Outside,
    );

    paint_vertical_gradient(painter, card, CARD_RADIUS, CARD_TOP, CARD_BOTTOM);

    painter.rect_stroke(
        card,
        CornerRadius::same(CARD_RADIUS),
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    painter.rect_stroke(
        card.shrink(1.0),
        CornerRadius::same(CARD_RADIUS.saturating_sub(1)),
        Stroke::new(1.0_f32, Color32::from_white_alpha(7)),
        StrokeKind::Inside,
    );
}

/// Vertical color gradient built from stacked filled strips. Strips are at
/// least as tall as the corner radius so the rounded corners stay clean.
fn paint_vertical_gradient(
    painter: &egui::Painter,
    rect: Rect,
    radius: u8,
    top: Color32,
    bottom: Color32,
) {
    let steps = (rect.height() / radius.max(1) as f32).floor().max(2.0) as usize;
    let steps = steps.clamp(2, 64);
    let step_h = rect.height() / steps as f32;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let color = mix(top, bottom, t);
        let y = rect.top() + step_h * i as f32;
        let h = if i == steps - 1 {
            rect.bottom() - y
        } else {
            step_h + 0.5
        };
        let corners = if i == 0 {
            CornerRadius {
                nw: radius,
                ne: radius,
                sw: 0,
                se: 0,
            }
        } else if i == steps - 1 {
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: radius,
                se: radius,
            }
        } else {
            CornerRadius::same(0)
        };
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), h)),
            corners,
            color,
        );
    }
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let channel = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(
        channel(a.r(), b.r()),
        channel(a.g(), b.g()),
        channel(a.b(), b.b()),
    )
}

fn paint_shield(painter: &egui::Painter, rect: Rect) {
    let cx = rect.center().x;
    let top = rect.top();
    let bottom = rect.bottom();
    let left = rect.left();
    let right = rect.right();
    let points = vec![
        Pos2::new(cx, top),
        Pos2::new(right, top + rect.height() * 0.18),
        Pos2::new(right, top + rect.height() * 0.55),
        Pos2::new(cx, bottom),
        Pos2::new(left, top + rect.height() * 0.55),
        Pos2::new(left, top + rect.height() * 0.18),
    ];
    painter.add(egui::Shape::convex_polygon(
        points,
        Color32::from_rgba_unmultiplied(BLUE.r(), BLUE.g(), BLUE.b(), 30),
        Stroke::new(1.4_f32, BLUE),
    ));

    let mid = rect.center().y + 2.0;
    painter.line_segment(
        [
            Pos2::new(cx - rect.width() * 0.22, mid),
            Pos2::new(cx - rect.width() * 0.05, mid + rect.height() * 0.14),
        ],
        Stroke::new(1.8_f32, HOLD_HINT),
    );
    painter.line_segment(
        [
            Pos2::new(cx - rect.width() * 0.05, mid + rect.height() * 0.14),
            Pos2::new(cx + rect.width() * 0.26, mid - rect.height() * 0.14),
        ],
        Stroke::new(1.8_f32, HOLD_HINT),
    );
}

fn field(ui: &mut Ui, name: &str, value: &str, monospace: bool) {
    ui.label(RichText::new(name).size(8.5).color(MUTED));
    ui.add_space(3.0);
    if monospace {
        // Commands, executables and paths sit in dark code chips so they stand
        // apart from the requester-supplied prose around them.
        egui::Frame::new()
            .fill(CODE_BG)
            .corner_radius(6)
            .inner_margin(Margin::symmetric(7, 4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    Label::new(RichText::new(value).size(11.5).color(CODE_TEXT).monospace())
                        .wrap()
                        .selectable(true),
                );
            });
    } else {
        ui.add(
            Label::new(RichText::new(value).size(11.5).color(TEXT))
                .wrap()
                .selectable(true),
        );
    }
}

fn elevator(request: &Request) -> &'static str {
    if request.via_sudo {
        "sudo"
    } else {
        "pkexec"
    }
}
fn privileges_text(request: &Request) -> String {
    match request.as_user.as_deref() {
        None => "Normal user".to_string(),
        Some(user) => format!("{user} (via {})", elevator(request)),
    }
}

fn auth_text(request: &Request) -> String {
    match request.auth {
        AuthMode::Click => "Single click".to_string(),
        AuthMode::Hold => format!("Hold for {}", human_duration(request.hold_duration)),
        AuthMode::Password => "System password".to_string(),
        AuthMode::HoldPassword => "Hold + system password".to_string(),
    }
}

fn footer_text(request: &Request, reusing: bool) -> String {
    let hold = human_duration(request.hold_duration);
    let elevator = elevator(request);
    if request.via_sudo {
        return match (reusing, request.auth) {
            (true, AuthMode::Hold | AuthMode::HoldPassword) => {
                format!("Hold for {hold} to use the saved sudo password.")
            }
            (true, _) => "Approve to use the saved sudo password.".to_string(),
            (false, _) => "Enter your sudo password, then approve.".to_string(),
        };
    }
    match (request.as_user.is_some(), request.auth) {
        (true, AuthMode::Click) | (true, AuthMode::Password) => {
            format!("{elevator} will request authorization after you approve.")
        }
        (true, AuthMode::Hold) | (true, AuthMode::HoldPassword) => {
            format!("Hold for {hold}; {elevator} will then request authorization.")
        }
        (false, AuthMode::Click) => "The command runs only after you approve it.".to_string(),
        (false, AuthMode::Hold) => format!("Hold for {hold} to approve."),
        (false, AuthMode::Password) => {
            "The system authentication dialog opens after you approve.".to_string()
        }
        (false, AuthMode::HoldPassword) => {
            format!("Hold for {hold} to proceed to system authentication.")
        }
    }
}

fn sanitize(message: &str) -> String {
    let text = message.split_whitespace().collect::<Vec<_>>().join(" ");
    const MAX: usize = 240;
    if text.chars().count() > MAX {
        let mut text: String = text.chars().take(MAX).collect();
        text.push('\u{2026}');
        text
    } else {
        text
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonKind {
    Primary,
    Secondary,
}

fn draw_button(
    ui: &mut Ui,
    label: &str,
    width: f32,
    kind: ButtonKind,
    progress: f32,
    enabled: bool,
    time: f64,
) -> egui::Response {
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, BUTTON_H), sense);
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let radius = CornerRadius::same(BUTTON_RADIUS);
    let painter = ui.painter();

    match kind {
        ButtonKind::Primary => {
            if enabled {
                let (top, bottom) = if pressed {
                    (BLUE_BOTTOM, BLUE_DEEP)
                } else {
                    (BLUE_TOP, BLUE_BOTTOM)
                };
                paint_vertical_gradient(painter, rect, BUTTON_RADIUS, top, bottom);
                // A light band along the top gives the button dimension.
                let band_alpha = if pressed { 0 } else { 16 };
                painter.rect_filled(
                    Rect::from_min_size(rect.min, Vec2::new(rect.width(), rect.height() * 0.45)),
                    CornerRadius {
                        nw: BUTTON_RADIUS,
                        ne: BUTTON_RADIUS,
                        sw: 0,
                        se: 0,
                    },
                    Color32::from_white_alpha(band_alpha),
                );
                if hovered && !pressed {
                    // Soft glow reaching slightly outside the button.
                    painter.rect_stroke(
                        rect.expand(2.5),
                        CornerRadius::same(BUTTON_RADIUS + 2),
                        Stroke::new(
                            2.5_f32,
                            Color32::from_rgba_unmultiplied(BLUE.r(), BLUE.g(), BLUE.b(), 60),
                        ),
                        StrokeKind::Outside,
                    );
                }
            } else {
                painter.rect_filled(rect, radius, BLUE_DISABLED);
                // While the system dialog is up, a slow breathing border shows
                // the request is still live.
                let pulse = (time as f32 * 2.0).sin() * 0.5 + 0.5;
                painter.rect_stroke(
                    rect,
                    radius,
                    Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(
                            BLUE_HOVER.r(),
                            BLUE_HOVER.g(),
                            BLUE_HOVER.b(),
                            40 + (50.0 * pulse) as u8,
                        ),
                    ),
                    StrokeKind::Inside,
                );
            }

            if progress > 0.0 && enabled {
                let inner = rect.shrink(1.5);
                let filled = (inner.width() * progress.clamp(0.0, 1.0)).max(2.0);
                let fill_rect = Rect::from_min_size(inner.min, Vec2::new(filled, inner.height()));
                let edge = if progress >= 0.999 { 8 } else { 0 };
                painter.rect_filled(
                    fill_rect,
                    CornerRadius {
                        nw: 8,
                        sw: 8,
                        ne: edge,
                        se: edge,
                    },
                    Color32::from_white_alpha(50),
                );
            }
        }
        ButtonKind::Secondary => {
            let (fill, border) = if !enabled {
                (Color32::from_rgb(0x22, 0x22, 0x27), BORDER)
            } else if pressed {
                (REJECT_FILL_PRESSED, REJECT_BORDER_HOT)
            } else if hovered {
                (REJECT_FILL_HOVER, REJECT_BORDER_HOT)
            } else {
                (Color32::from_rgb(0x2a, 0x2a, 0x31), BORDER)
            };
            painter.rect_filled(rect, radius, fill);
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(1.0_f32, border),
                StrokeKind::Inside,
            );
        }
    }

    let text_color = if !enabled {
        Color32::from_rgb(0x6e, 0x6e, 0x7a)
    } else if kind == ButtonKind::Primary {
        Color32::WHITE
    } else if hovered || pressed {
        REJECT_TEXT_HOT
    } else {
        TEXT
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        text_color,
    );

    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}
