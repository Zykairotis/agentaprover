mod audit;
mod cli;
mod config;
mod exec;
mod polkit;
mod request;
mod ui;

use std::path::PathBuf;

use anyhow::{bail, Result};
use clap::Parser;

use crate::cli::{parse_duration, AuthMode, Cli, DEFAULT_HOLD, DEFAULT_TIMEOUT};
use crate::config::Config;
use crate::request::Request;
use crate::ui::Decision;

/// The command was not run because the user rejected the request.
const EXIT_REJECTED: i32 = 200;
/// The command was not run because the approval request expired.
const EXIT_TIMED_OUT: i32 = 201;
/// The approval utility itself failed (configuration, UI, execution setup).
const EXIT_INTERNAL: i32 = 202;
/// Polkit or its authentication agent could not perform the authentication.
const EXIT_AUTH_FAILED: i32 = 203;
/// The requested command could not be resolved before the window opened.
const EXIT_COMMAND_NOT_FOUND: i32 = 127;

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("approve: {err:#}");
            std::process::exit(EXIT_INTERNAL);
        }
    }
}

fn run() -> Result<i32> {
    let cli = Cli::parse();
    let config = Config::load()?;

    let auth = AuthMode::parse(
        cli.auth
            .as_deref()
            .or(config.defaults.auth.as_deref())
            .unwrap_or("click"),
    )?;

    let hold_raw = cli
        .hold_duration
        .as_deref()
        .or(config.defaults.hold_duration.as_deref())
        .unwrap_or(DEFAULT_HOLD);
    let hold_duration = parse_duration(hold_raw)?;
    if auth.needs_hold() && hold_duration.is_zero() {
        bail!(
            "hold duration must be greater than zero for --auth {}",
            auth.as_str()
        );
    }

    let timeout_raw = cli
        .timeout
        .as_deref()
        .or(config.defaults.timeout.as_deref())
        .unwrap_or(DEFAULT_TIMEOUT);
    let timeout_duration = parse_duration(timeout_raw)?;
    let timeout = if timeout_duration.is_zero() {
        None
    } else {
        Some(timeout_duration)
    };

    let program = match request::resolve_program(&cli.command[0]) {
        Ok(program) => program,
        Err(err) => {
            eprintln!("approve: {err:#}");
            return Ok(EXIT_COMMAND_NOT_FOUND);
        }
    };

    let cwd = request::resolve_cwd(cli.cwd.as_deref())?;

    let requester = cli
        .requester
        .clone()
        .or_else(|| std::env::var("USER").ok())
        .or_else(|| std::env::var("LOGNAME").ok())
        .unwrap_or_else(|| "unknown".to_string());
    let title = cli
        .title
        .clone()
        .unwrap_or_else(|| "Authorization required".to_string());
    let as_user = cli
        .as_user
        .clone()
        .map(|user| user.trim().to_string())
        .filter(|user| !user.is_empty())
        .or_else(|| cli.sudo.then(|| "root".to_string()));

    let args = cli.command[1..].to_vec();
    let command_display = request::display_argv(&cli.command);
    let executable_display = program.display().to_string();

    let request = Request {
        title,
        reason: cli.reason.clone(),
        description: cli
            .description
            .clone()
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty()),
        requester,
        auth,
        hold_duration,
        timeout,
        as_user,
        via_sudo: cli.sudo,
        program,
        args,
        command_display,
        executable_display,
        cwd,
    };

    let log_path = cli
        .log
        .clone()
        .or(config.audit.jsonl.clone())
        .map(expand_tilde);

    let decision = match ui::run(&request) {
        Ok(decision) => decision,
        Err(err) => {
            eprintln!("approve: {err:#}");
            write_audit(&log_path, &request, "error", EXIT_INTERNAL);
            return Ok(EXIT_INTERNAL);
        }
    };

    let (decision_name, exit_code) = match decision {
        Decision::Approved(password) => {
            let code = match exec::execute(&request, password.as_ref()) {
                Ok(code) => code,
                Err(err) => {
                    eprintln!("approve: {err:#}");
                    write_audit(&log_path, &request, "error", EXIT_INTERNAL);
                    return Ok(EXIT_INTERNAL);
                }
            };
            ("approved", code)
        }
        Decision::Rejected => {
            eprintln!("approve: request rejected");
            ("rejected", EXIT_REJECTED)
        }
        Decision::TimedOut => {
            eprintln!("approve: request timed out");
            ("timed_out", EXIT_TIMED_OUT)
        }
        Decision::AuthFailed(message) => {
            eprintln!("approve: authentication failed: {message}");
            ("auth_failed", EXIT_AUTH_FAILED)
        }
    };

    write_audit(&log_path, &request, decision_name, exit_code);
    Ok(exit_code)
}

fn write_audit(log_path: &Option<PathBuf>, request: &Request, decision: &str, exit_code: i32) {
    let Some(path) = log_path.as_ref() else {
        return;
    };
    if let Err(err) = audit::append(path, request, decision, Some(exit_code)) {
        eprintln!("approve: warning: could not write audit log: {err:#}");
    }
}

fn expand_tilde(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };
    let Some(rest) = text.strip_prefix("~/") else {
        return path;
    };
    match std::env::var_os("HOME") {
        Some(home) => PathBuf::from(home).join(rest),
        None => path,
    }
}
