//! Desktop Companion configuration: Relay endpoint and local encrypted SQLite event store path.

use std::path::PathBuf;

use sha2::{Digest, Sha256};

/// Default self-hosted E2EE Relay URL.
pub const DEFAULT_RELAY_URL: &str = "https://taskrx.caballus.tech";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub relay_url: String,
    pub data_dir: PathBuf,
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn default_data_dir() -> PathBuf {
    if let Some(xdg) = non_empty_env("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join("taskrx");
    }
    if let Some(home) = non_empty_env("HOME") {
        return PathBuf::from(home).join(".local/share/taskrx");
    }
    PathBuf::from(".local/share/taskrx")
}

fn sanitize_user_segment(user_id: &str) -> String {
    let trimmed = user_id.trim();
    if !trimmed.is_empty()
        && trimmed.len() <= 64
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return trimmed.to_string();
    }
    let mut prefix: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(24)
        .collect();
    if prefix.is_empty() {
        prefix.push_str("user");
    }
    let digest = Sha256::digest(user_id.as_bytes());
    let hex_suffix = format!(
        "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
    );
    format!("{prefix}-{hex_suffix}")
}

impl Default for Config {
    fn default() -> Self {
        Config {
            relay_url: DEFAULT_RELAY_URL.to_string(),
            data_dir: default_data_dir(),
        }
    }
}

impl Config {
    /// Reads `TASKRX_RELAY_URL` (falling back to `TASKRX_DEPLOYMENT_URL`) and
    /// `TASKRX_DATA_DIR` (falling back to `$XDG_DATA_HOME/taskrx` or `~/.local/share/taskrx`).
    pub fn from_env() -> Config {
        let mut config = Config::default();
        if let Some(url) = non_empty_env("TASKRX_RELAY_URL")
            .or_else(|| non_empty_env("TASKRX_DEPLOYMENT_URL"))
        {
            let trimmed = url.trim_end_matches('/').to_string();
            if !trimmed.is_empty() {
                config.relay_url = trimmed;
            }
        }
        if let Some(dir) = non_empty_env("TASKRX_DATA_DIR") {
            config.data_dir = PathBuf::from(dir);
        }
        config
    }

    /// Per-user encrypted SQLite WAL event store path, avoiding collisions across accounts.
    pub fn events_db_path(&self, user_id: &str) -> PathBuf {
        self.data_dir
            .join(format!("events-{}.db", sanitize_user_segment(user_id)))
    }

    /// Key-scoped fallback path used when re-pairing an existing `user_id` with a different
    /// Recovery Key, preserving the previous database file untouched.
    pub fn events_db_path_for_pubkey(&self, user_id: &str, mailbox_pubkey: &str) -> PathBuf {
        let digest = Sha256::digest(mailbox_pubkey.as_bytes());
        let key_hash = format!(
            "{:02x}{:02x}{:02x}{:02x}",
            digest[0], digest[1], digest[2], digest[3]
        );
        self.data_dir.join(format!(
            "events-{}-{key_hash}.db",
            sanitize_user_segment(user_id)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_db_paths_isolate_accounts_and_collisions() {
        let cfg = Config {
            relay_url: DEFAULT_RELAY_URL.to_string(),
            data_dir: PathBuf::from("/tmp/taskrx-test"),
        };
        assert_eq!(
            cfg.events_db_path("usr_abc-123"),
            PathBuf::from("/tmp/taskrx-test/events-usr_abc-123.db")
        );
        assert_ne!(
            cfg.events_db_path("user:a"),
            cfg.events_db_path("user/a"),
            "distinct non-ASCII-safe IDs must not collide"
        );
        assert_ne!(
            cfg.events_db_path("usr_1"),
            cfg.events_db_path_for_pubkey("usr_1", "pubkey_b64")
        );
    }
}
