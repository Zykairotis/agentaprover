use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Result};
use clap::Parser;

/// Polkit action used for the password step. The matching policy file lives in
/// `data/org.agentaprover.approve.policy` and must be installed system-wide.
pub const DEFAULT_ACTION_ID: &str = "org.agentaprover.approve";
pub const DEFAULT_HOLD: &str = "1.5s";
pub const DEFAULT_TIMEOUT: &str = "120s";
pub const DEFAULT_REMEMBER: &str = "30m";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMode {
    /// A single click on the approve button.
    Click,
    /// Hold the approve button for `hold_duration`.
    Hold,
    /// A click followed by the system Polkit authentication dialog.
    Password,
    /// A hold followed by the system Polkit authentication dialog.
    HoldPassword,
}

impl AuthMode {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "click" => Ok(Self::Click),
            "hold" => Ok(Self::Hold),
            "password" => Ok(Self::Password),
            "hold+password" | "hold-password" | "hold_password" => Ok(Self::HoldPassword),
            other => bail!(
                "unknown --auth mode `{other}` (expected click, hold, password, or hold+password)"
            ),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Click => "click",
            Self::Hold => "hold",
            Self::Password => "password",
            Self::HoldPassword => "hold+password",
        }
    }

    pub fn needs_hold(self) -> bool {
        matches!(self, Self::Hold | Self::HoldPassword)
    }

    pub fn needs_password(self) -> bool {
        matches!(self, Self::Password | Self::HoldPassword)
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "approve",
    version,
    about = "Ask a human to approve a command before it runs",
    long_about = "A lightweight GUI approval gate for commands requested by agents, scripts and MCP \
                  servers. The command is shown exactly as it will be executed; approval can require \
                  a click, a hold gesture, the system password, or both. Password checks are delegated \
                  to the system Polkit authentication agent."
)]
pub struct Cli {
    /// Window title. Defaults to "Authorization required".
    #[arg(long, value_name = "TEXT")]
    pub title: Option<String>,

    /// Why the command must run. Shown verbatim to the user.
    #[arg(long, value_name = "TEXT", required = true)]
    pub reason: String,

    /// What the command will do, in the requester's own words. Shown in the
    /// window under the title.
    #[arg(long, value_name = "TEXT")]
    pub description: Option<String>,

    /// Name of the agent or person requesting approval.
    #[arg(long, value_name = "NAME")]
    pub requester: Option<String>,

    /// Approval mode: click, hold, password, or hold+password.
    #[arg(long, value_name = "MODE")]
    pub auth: Option<String>,

    /// Hold duration for hold modes (for example 2s or 1500ms).
    #[arg(long, value_name = "DURATION")]
    pub hold_duration: Option<String>,

    /// Time to wait for approval before rejecting (0 or "none" disables it).
    #[arg(long, value_name = "DURATION")]
    pub timeout: Option<String>,

    /// Run the command as this user through pkexec (for example root).
    #[arg(long = "as", value_name = "USER")]
    pub as_user: Option<String>,

    /// Run the command through `sudo` instead of `pkexec`. The sudo password is
    /// typed into the approval window (user defaults to root; combine with --as).
    #[arg(long)]
    pub sudo: bool,
    /// How long `--sudo` remembers the last password so a later request can
    /// reuse it (for example 30m; 0 or "none" disables). Default 30m.
    #[arg(long, value_name = "DURATION")]
    pub remember: Option<String>,
    /// Working directory for the command.
    #[arg(long, value_name = "DIR")]
    pub cwd: Option<PathBuf>,

    /// Append one JSON line per decision to this file.
    #[arg(long, value_name = "FILE")]
    pub log: Option<PathBuf>,

    /// Command and arguments to approve. Put them after `--`.
    #[arg(last = true, required = true, num_args = 1.., value_name = "COMMAND")]
    pub command: Vec<String>,
}

/// Parse `2s`, `1500ms`, `1.5s`, `2m`, or a plain number of seconds.
pub fn parse_duration(value: &str) -> Result<Duration> {
    let text = value.trim();
    if text.is_empty() {
        bail!("duration is empty");
    }
    if text.eq_ignore_ascii_case("none") {
        return Ok(Duration::ZERO);
    }

    let split = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    if number.is_empty() {
        bail!("invalid duration `{value}` (expected e.g. 500ms, 2s, 1m)");
    }

    let number: f64 = number
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid duration `{value}`"))?;
    if !number.is_finite() || number < 0.0 {
        bail!("duration must be a non-negative number");
    }

    let seconds = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "s" | "sec" | "secs" | "second" | "seconds" => number,
        "ms" | "millisecond" | "milliseconds" => number / 1000.0,
        "m" | "min" | "mins" | "minute" | "minutes" => number * 60.0,
        "h" | "hr" | "hrs" | "hour" | "hours" => number * 3600.0,
        other => bail!("unknown duration unit `{other}`"),
    };

    Ok(Duration::from_secs_f64(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_durations() {
        assert_eq!(parse_duration("2s").unwrap(), Duration::from_secs(2));
        assert_eq!(parse_duration("500ms").unwrap(), Duration::from_millis(500));
        assert_eq!(parse_duration("1.5s").unwrap(), Duration::from_millis(1500));
        assert_eq!(parse_duration("1m").unwrap(), Duration::from_secs(60));
        assert_eq!(parse_duration("7").unwrap(), Duration::from_secs(7));
        assert_eq!(parse_duration("none").unwrap(), Duration::ZERO);
    }

    #[test]
    fn rejects_bad_durations() {
        assert!(parse_duration("").is_err());
        assert!(parse_duration("-1s").is_err());
        assert!(parse_duration("2fortnights").is_err());
        assert!(parse_duration("abc").is_err());
    }

    #[test]
    fn parses_auth_modes() {
        assert_eq!(AuthMode::parse("click").unwrap(), AuthMode::Click);
        assert_eq!(AuthMode::parse("HOLD").unwrap(), AuthMode::Hold);
        assert_eq!(AuthMode::parse("password").unwrap(), AuthMode::Password);
        assert_eq!(
            AuthMode::parse("hold+password").unwrap(),
            AuthMode::HoldPassword
        );
        assert!(AuthMode::parse("yolo").is_err());
    }
}
