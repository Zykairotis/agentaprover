use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};

use crate::cli::AuthMode;

/// Everything the approval window and the executor need. The executable is
/// resolved once, before the window opens, and that same absolute path is the
/// one that gets executed.
#[derive(Debug, Clone)]
pub struct Request {
    pub title: String,
    pub reason: String,
    /// Optional description of the action, written by the requester.
    pub description: Option<String>,
    pub requester: String,
    pub auth: AuthMode,
    pub hold_duration: Duration,
    pub timeout: Option<Duration>,
    pub as_user: Option<String>,
    /// Elevate with `sudo -S` (password typed into the approval window) instead of `pkexec`.
    pub via_sudo: bool,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub command_display: String,
    pub executable_display: String,
    pub cwd: PathBuf,
}

pub fn resolve_program(program: &str) -> Result<PathBuf> {
    if program.is_empty() {
        bail!("empty command");
    }

    let candidate = Path::new(program);
    if candidate.components().count() > 1 || candidate.is_absolute() {
        let resolved = candidate
            .canonicalize()
            .with_context(|| format!("resolving executable `{program}`"))?;
        ensure_executable(&resolved)?;
        return Ok(resolved);
    }

    let path = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path) {
        let dir = if dir.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            dir
        };
        let candidate = dir.join(program);
        if is_executable(&candidate) {
            return candidate
                .canonicalize()
                .with_context(|| format!("resolving executable `{program}`"));
        }
    }

    bail!("command not found in PATH: `{program}`")
}

pub fn resolve_cwd(dir: Option<&Path>) -> Result<PathBuf> {
    let dir = match dir {
        Some(dir) => dir.to_path_buf(),
        None => std::env::current_dir().context("reading current directory")?,
    };
    let dir = dir
        .canonicalize()
        .with_context(|| format!("resolving working directory {}", dir.display()))?;
    if !dir.is_dir() {
        bail!("working directory is not a directory: {}", dir.display());
    }
    Ok(dir)
}

fn ensure_executable(path: &Path) -> Result<()> {
    if is_executable(path) {
        Ok(())
    } else {
        bail!("not an executable file: {}", path.display())
    }
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
}

/// Render argv for the approval window. This is display only; execution never
/// goes through a shell.
pub fn display_argv(argv: &[String]) -> String {
    argv.iter()
        .map(|arg| quote_arg(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote_arg(arg: &str) -> String {
    if arg.is_empty() {
        return "''".to_string();
    }
    let safe = arg.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(
                c,
                '-' | '_' | '.' | '/' | ':' | '=' | '@' | '%' | '+' | ',' | '~'
            )
    });
    if safe {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

pub fn human_duration(duration: Duration) -> String {
    let seconds = duration.as_secs_f64();
    if seconds >= 3600.0 && seconds % 3600.0 == 0.0 {
        format!("{} hours", seconds as u64 / 3600)
    } else if seconds >= 60.0 && seconds % 60.0 == 0.0 {
        format!("{} minutes", seconds as u64 / 60)
    } else if seconds.fract() == 0.0 {
        format!("{} seconds", seconds as u64)
    } else {
        format!("{seconds:.1} seconds")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_only_when_needed() {
        assert_eq!(quote_arg("git"), "git");
        assert_eq!(quote_arg("feat/memory-reduction"), "feat/memory-reduction");
        assert_eq!(quote_arg("hello world"), "'hello world'");
        assert_eq!(quote_arg("it's"), "'it'\\''s'");
        assert_eq!(quote_arg(""), "''");
        assert_eq!(quote_arg("$HOME"), "'$HOME'");
    }

    #[test]
    fn formats_durations() {
        assert_eq!(human_duration(Duration::from_secs(2)), "2 seconds");
        assert_eq!(human_duration(Duration::from_millis(1500)), "1.5 seconds");
        assert_eq!(human_duration(Duration::from_secs(120)), "2 minutes");
    }

    #[test]
    fn resolves_executable_in_path() {
        let resolved = resolve_program("sh").unwrap();
        assert!(resolved.is_absolute());
        assert!(resolved.is_file());
    }

    #[test]
    fn resolves_relative_executable() {
        let dir = std::env::temp_dir().join(format!(
            "approve-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("tool");
        std::fs::write(&script, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

        let resolved = resolve_program(script.to_str().unwrap()).unwrap();
        assert_eq!(resolved, script.canonicalize().unwrap());

        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(resolve_program(script.to_str().unwrap()).is_err());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reports_missing_command() {
        let err = resolve_program("definitely-not-a-real-command-xyz").unwrap_err();
        assert!(err.to_string().contains("not found"));
    }
}
