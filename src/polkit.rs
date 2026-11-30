use std::process::Command;

use crate::cli::DEFAULT_ACTION_ID;

#[derive(Debug, Clone)]
pub enum AuthOutcome {
    Authorized,
    /// The user cancelled or failed authentication. Usually worth retrying.
    Denied(String),
    /// Polkit, the agent, or the policy is broken or missing.
    Error(String),
}

/// Ask the system Polkit authority to authorize this process for the approval
/// action. With `--allow-user-interaction`, the registered authentication agent
/// (hyprpolkitagent on Hyprland) owns the password prompt; this application
/// never sees or stores a password.
pub fn check_authorization() -> AuthOutcome {
    let pid = std::process::id().to_string();
    let output = Command::new("pkcheck")
        .args([
            "--action-id",
            DEFAULT_ACTION_ID,
            "--process",
            &pid,
            "--allow-user-interaction",
        ])
        .output();

    let output = match output {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return AuthOutcome::Error(
                "pkcheck is not installed; install polkit to use password approval".to_string(),
            );
        }
        Err(err) => return AuthOutcome::Error(format!("could not run pkcheck: {err}")),
    };

    if output.status.success() {
        return AuthOutcome::Authorized;
    }

    let code = output.status.code().unwrap_or(-1);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let message = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.contains("polkit\\56result"))
        .collect::<Vec<_>>()
        .join(" ");

    let lower = message.to_ascii_lowercase();
    let setup_error = code == 2
        || lower.contains("not registered")
        || lower.contains("error checking")
        || lower.contains("not installed");

    if setup_error {
        let detail = if message.is_empty() {
            format!("pkcheck exited with code {code}")
        } else {
            message
        };
        AuthOutcome::Error(detail)
    } else {
        let detail = if message.is_empty() {
            format!("authentication was not granted (pkcheck exit {code})")
        } else {
            message
        };
        AuthOutcome::Denied(detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcome_is_send() {
        // The UI runs this on a worker thread.
        fn assert_send<T: Send>() {}
        assert_send::<AuthOutcome>();
    }
}
