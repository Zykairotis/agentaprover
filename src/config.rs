use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub defaults: Defaults,
    #[serde(default)]
    pub audit: Audit,
}

#[derive(Debug, Default, Deserialize)]
pub struct Defaults {
    pub auth: Option<String>,
    pub hold_duration: Option<String>,
    pub timeout: Option<String>,
    pub remember: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct Audit {
    pub jsonl: Option<PathBuf>,
}

impl Config {
    /// Load `$XDG_CONFIG_HOME/agentaprover/config.toml` or
    /// `~/.config/agentaprover/config.toml`. A missing file is not an error.
    pub fn load() -> Result<Self> {
        let Some(path) = config_path() else {
            return Ok(Self::default());
        };
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading config {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("parsing config {}", path.display()))
    }
}

pub fn config_path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
        if !dir.is_empty() {
            return Some(PathBuf::from(dir).join("agentaprover").join("config.toml"));
        }
    }
    std::env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join(".config")
            .join("agentaprover")
            .join("config.toml")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_defaults_and_audit() {
        let config: Config = toml::from_str(
            r#"
            [defaults]
            auth = "hold+password"
            hold_duration = "3s"
            timeout = "2m"

            [audit]
            jsonl = "/tmp/approve-audit.jsonl"
            "#,
        )
        .unwrap();

        assert_eq!(config.defaults.auth.as_deref(), Some("hold+password"));
        assert_eq!(config.defaults.hold_duration.as_deref(), Some("3s"));
        assert_eq!(config.defaults.timeout.as_deref(), Some("2m"));
        assert_eq!(
            config.audit.jsonl.as_deref(),
            Some(std::path::Path::new("/tmp/approve-audit.jsonl"))
        );
    }

    #[test]
    fn empty_config_uses_defaults() {
        let config: Config = toml::from_str("").unwrap();
        assert!(config.defaults.auth.is_none());
        assert!(config.audit.jsonl.is_none());
    }
}
