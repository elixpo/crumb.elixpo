//! The inbound-turn keys of `.crumb/discord.json`.
//!
//! The file is shared with the milestone 2 tools, which own the
//! `channels` list of each server. This reader only looks at the keys
//! inbound turns add and ignores the rest, so both can read the same file:
//!
//! ```json
//! {
//!   "owner_id": "123",
//!   "draft_ttl_hours": 24,
//!   "servers": {
//!     "456": {
//!       "channels": ["789"],
//!       "allowed_users": ["321"],
//!       "auto_post": {"789": {"daily_cap": 5, "min_interval_seconds": 120}}
//!     }
//!   }
//! }
//! ```
//!
//! Only the user edits this file. Inbound turns get no write tools, so the
//! model cannot switch auto-posting on.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

/// Drafts expire after this many hours unless the file says otherwise.
pub const DEFAULT_DRAFT_TTL_HOURS: u64 = 24;
/// Auto-posts per channel per UTC day unless the file says otherwise.
pub const DEFAULT_DAILY_CAP: u32 = 10;
/// Minimum seconds between auto-posts in one channel by default.
pub const DEFAULT_MIN_INTERVAL_SECONDS: u64 = 60;
/// Upper bound for a configured daily cap.
const MAX_DAILY_CAP: u32 = 200;
/// Upper bound for a configured draft lifetime: one week.
const MAX_DRAFT_TTL_HOURS: u64 = 24 * 7;

/// The inbound-turn view of `.crumb/discord.json`.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq)]
pub struct InboundConfig {
    /// Overrides the owner discovered from `GET /applications/@me`.
    #[serde(default)]
    pub owner_id: Option<String>,
    #[serde(default)]
    pub draft_ttl_hours: Option<u64>,
    #[serde(default)]
    pub servers: BTreeMap<String, ServerRules>,
}

/// Per-server inbound rules.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq)]
pub struct ServerRules {
    /// Members other than the owner who may trigger turns here and by DM.
    #[serde(default)]
    pub allowed_users: Vec<String>,
    /// Channels where replies are posted without a draft.
    #[serde(default)]
    pub auto_post: BTreeMap<String, AutoPostSetting>,
}

/// `true`, `false`, or limits (which switch it on).
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(untagged)]
pub enum AutoPostSetting {
    Enabled(bool),
    Limits {
        #[serde(default)]
        daily_cap: Option<u32>,
        #[serde(default)]
        min_interval_seconds: Option<u64>,
    },
}

/// Effective auto-post limits for one channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AutoPostLimits {
    pub daily_cap: u32,
    pub min_interval_seconds: u64,
}

impl InboundConfig {
    /// Whether `user_id` is allowlisted in `guild_id`, or in any server when
    /// `guild_id` is `None` (a DM).
    #[must_use]
    pub fn allows_member(&self, guild_id: Option<&str>, user_id: &str) -> bool {
        let listed = |rules: &ServerRules| rules.allowed_users.iter().any(|id| id == user_id);
        match guild_id {
            Some(guild) => self.servers.get(guild).is_some_and(listed),
            None => self.servers.values().any(listed),
        }
    }

    /// Auto-post limits for a channel, or `None` when it stays on drafts.
    /// DMs never auto-post.
    #[must_use]
    pub fn auto_post(&self, guild_id: Option<&str>, channel_id: &str) -> Option<AutoPostLimits> {
        let setting = self.servers.get(guild_id?)?.auto_post.get(channel_id)?;
        let (daily_cap, min_interval_seconds) = match *setting {
            AutoPostSetting::Enabled(false) => return None,
            AutoPostSetting::Enabled(true) => (None, None),
            AutoPostSetting::Limits {
                daily_cap,
                min_interval_seconds,
            } => (daily_cap, min_interval_seconds),
        };
        let daily_cap = daily_cap.unwrap_or(DEFAULT_DAILY_CAP).min(MAX_DAILY_CAP);
        (daily_cap > 0).then_some(AutoPostLimits {
            daily_cap,
            min_interval_seconds: min_interval_seconds.unwrap_or(DEFAULT_MIN_INTERVAL_SECONDS),
        })
    }

    /// How long a draft waits for the owner, in seconds.
    #[must_use]
    pub fn draft_ttl_seconds(&self) -> u64 {
        self.draft_ttl_hours
            .unwrap_or(DEFAULT_DRAFT_TTL_HOURS)
            .clamp(1, MAX_DRAFT_TTL_HOURS)
            * 3600
    }
}

/// Reads the inbound view of the config, fresh for every event, so edits
/// apply without a restart.
pub trait InboundConfigSource: Send + Sync {
    /// # Errors
    ///
    /// Returns an error when the file exists but cannot be read or parsed.
    fn load(&self) -> Result<InboundConfig>;
}

/// `.crumb/discord.json` in a workspace. A missing file means no allowlist:
/// only the owner can trigger turns.
pub struct JsonConfigFile {
    path: PathBuf,
}

impl JsonConfigFile {
    #[must_use]
    pub fn in_workspace(workspace: &Path) -> Self {
        Self {
            path: workspace.join(".crumb").join("discord.json"),
        }
    }
}

impl InboundConfigSource for JsonConfigFile {
    fn load(&self) -> Result<InboundConfig> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("`{}` is not valid", self.path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(InboundConfig::default())
            }
            Err(error) => {
                Err(error).with_context(|| format!("`{}` could not be read", self.path.display()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> InboundConfig {
        serde_json::from_str(text).expect("config parses")
    }

    #[test]
    fn reads_inbound_keys_and_ignores_tool_keys() {
        let config = parse(
            r#"{"owner_id": "1", "servers": {"g": {"channels": ["c"], "allowed_users": ["u"],
                "auto_post": {"c": true, "d": {"daily_cap": 3}, "e": false}}}}"#,
        );
        assert_eq!(config.owner_id.as_deref(), Some("1"));
        assert!(config.allows_member(Some("g"), "u"));
        assert!(!config.allows_member(Some("other"), "u"));
        assert!(config.allows_member(None, "u"));
        assert!(!config.allows_member(None, "stranger"));
        assert_eq!(
            config.auto_post(Some("g"), "c"),
            Some(AutoPostLimits {
                daily_cap: DEFAULT_DAILY_CAP,
                min_interval_seconds: DEFAULT_MIN_INTERVAL_SECONDS
            })
        );
        assert_eq!(
            config
                .auto_post(Some("g"), "d")
                .map(|limits| limits.daily_cap),
            Some(3)
        );
        assert_eq!(config.auto_post(Some("g"), "e"), None);
        assert_eq!(config.auto_post(Some("g"), "unlisted"), None);
        assert_eq!(config.auto_post(None, "c"), None);
    }

    #[test]
    fn draft_lifetime_is_bounded() {
        assert_eq!(InboundConfig::default().draft_ttl_seconds(), 24 * 3600);
        assert_eq!(parse(r#"{"draft_ttl_hours": 0}"#).draft_ttl_seconds(), 3600);
        assert_eq!(
            parse(r#"{"draft_ttl_hours": 100000}"#).draft_ttl_seconds(),
            7 * 24 * 3600
        );
    }

    #[test]
    fn missing_file_is_an_empty_allowlist() {
        let workspace = tempfile::tempdir().expect("workspace");
        let loaded = JsonConfigFile::in_workspace(workspace.path())
            .load()
            .expect("missing file is fine");
        assert_eq!(loaded, InboundConfig::default());
    }
}
