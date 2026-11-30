use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitStatus, Stdio};

use anyhow::{Context, Result};

use crate::request::Request;
use crate::ui::Secret;

/// Run the approved command with the caller's stdio, so output streams straight
/// back to the agent or script that invoked `approve`.
///
/// With `--sudo`, `password` is written to `sudo -S` over a private pipe. The
/// command's own stdin is then empty, because sudo owns that pipe.
pub fn execute(request: &Request, password: Option<&Secret>) -> Result<i32> {
    let mut command = build(request);
    let context = || format!("could not execute {}", request.program.display());
    let status = match password {
        Some(password) if request.via_sudo => {
            let mut child = command
                .stdin(Stdio::piped())
                .spawn()
                .with_context(context)?;
            if let Some(mut stdin) = child.stdin.take() {
                // A closed pipe just means sudo did not need the password.
                let _ = writeln!(stdin, "{}", password.expose());
            }
            child.wait().with_context(context)?
        }
        _ => command.status().with_context(context)?,
    };

    Ok(exit_code(status))
}

/// Build the child command. `pkexec` does not accept `--` as an argument
/// separator: it treats the first non-option as the program, so a literal `--`
/// would make it try to execute a program named `--`.
fn build(request: &Request) -> Command {
    let mut command = if let (true, Some(user)) = (request.via_sudo, &request.as_user) {
        let mut command = Command::new("sudo");
        command
            .args(["-S", "-p", "", "-u", user, "--"])
            .arg(&request.program)
            .args(&request.args);
        command
    } else if let Some(user) = &request.as_user {
        let mut command = Command::new("pkexec");
        command
            .arg("--user")
            .arg(user)
            .arg(&request.program)
            .args(&request.args);
        command
    } else {
        let mut command = Command::new(&request.program);
        command.args(&request.args);
        command
    };

    command.current_dir(&request.cwd);
    command
}

fn exit_code(status: ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        code
    } else if let Some(signal) = status.signal() {
        128 + signal
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use crate::cli::AuthMode;

    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;

    fn request_for(program: &str) -> Request {
        Request {
            title: "test".into(),
            reason: "test".into(),
            description: None,
            requester: "test".into(),
            auth: AuthMode::Click,
            hold_duration: Duration::from_secs(2),
            timeout: None,
            as_user: None,
            via_sudo: false,
            program: PathBuf::from(program),
            args: Vec::new(),
            command_display: program.into(),
            executable_display: program.into(),
            cwd: std::env::current_dir().unwrap(),
        }
    }

    #[test]
    fn propagates_success() {
        assert_eq!(execute(&request_for("/bin/true"), None).unwrap(), 0);
    }

    #[test]
    fn propagates_child_exit_code() {
        assert_eq!(execute(&request_for("/bin/false"), None).unwrap(), 1);
    }

    #[test]
    fn builds_sudo_stdin_argv() {
        let mut request = request_for("/usr/bin/true");
        request.as_user = Some("root".into());
        request.via_sudo = true;
        request.args = vec!["--flag".into()];
        let command = build(&request);
        assert_eq!(command.get_program(), "sudo");
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "-S",
                "-p",
                "",
                "-u",
                "root",
                "--",
                "/usr/bin/true",
                "--flag"
            ]
        );
    }

    #[test]
    fn builds_pkexec_argv_without_separator() {
        let mut request = request_for("/usr/bin/true");
        request.as_user = Some("root".into());
        request.args = vec!["--flag".into()];

        let command = build(&request);
        assert_eq!(command.get_program(), "pkexec");
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["--user", "root", "/usr/bin/true", "--flag"]);
    }
}
