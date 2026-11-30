use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::request::Request;

#[derive(Serialize)]
struct Record<'a> {
    timestamp: u64,
    decision: &'a str,
    exit_code: Option<i32>,
    title: &'a str,
    reason: &'a str,
    description: Option<&'a str>,
    requester: &'a str,
    auth: &'a str,
    as_user: Option<&'a str>,
    program: String,
    args: &'a [String],
    cwd: String,
}

/// Append one JSON line to the audit log. The log is best-effort: a failure to
/// write it never changes the approval decision.
pub fn append(
    path: &Path,
    request: &Request,
    decision: &str,
    exit_code: Option<i32>,
) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating log directory {}", parent.display()))?;
        }
    }

    let record = Record {
        timestamp: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0),
        decision,
        exit_code,
        title: &request.title,
        reason: &request.reason,
        description: request.description.as_deref(),
        requester: &request.requester,
        auth: request.auth.as_str(),
        as_user: request.as_user.as_deref(),
        program: request.program.display().to_string(),
        args: &request.args,
        cwd: request.cwd.display().to_string(),
    };

    let line = serde_json::to_string(&record).context("serializing audit record")?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("opening audit log {}", path.display()))?;
    writeln!(file, "{line}").with_context(|| format!("writing audit log {}", path.display()))?;
    Ok(())
}
