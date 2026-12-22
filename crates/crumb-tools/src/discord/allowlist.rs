//! `.crumb/discord.json`: the servers and channels the Discord tools may
//! touch. It is the user's file; the Discord tools only read it, and the
//! workspace write tool refuses paths under `.crumb`.
//!
//! ```json
//! {"servers": {"<server id>": {"channels": ["<channel id>", "…"]}}}
//! ```
//!
//! A listed server with an empty `channels` list allows every channel in it.
//! A server that is not listed is refused, and direct messages are never
//! touched. A thread is allowed when its own id or its parent channel is.
//! Other keys are ignored, so later settings can live in the same file.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use super::remote::{DiscordChannel, is_snowflake};

pub const ALLOWLIST_FILE: &str = "discord.json";
const MAX_ALLOWLIST_BYTES: u64 = 256 * 1024;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq)]
pub struct Allowlist {
    #[serde(default)]
    servers: BTreeMap<String, ServerRule>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq)]
struct ServerRule {
    #[serde(default)]
    channels: Vec<String>,
}

/// Where a refusal or an allowed target came from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Verdict {
    Allowed,
    Refused(String),
}

impl Allowlist {
    /// Finds `.crumb/discord.json` in `start` or the nearest ancestor that
    /// has one, the way `.crumb/agent.json` is found. Returns the parsed list
    /// and its `.crumb` directory, or `None` when there is no such file.
    ///
    /// # Errors
    ///
    /// Returns an error when the file exists but cannot be read or parsed.
    pub fn find(start: &Path) -> Result<Option<(Self, PathBuf)>> {
        for directory in start.ancestors() {
            let crumb = directory.join(".crumb");
            let path = crumb.join(ALLOWLIST_FILE);
            match fs::metadata(&path) {
                Ok(metadata) if metadata.is_file() => {
                    if metadata.len() > MAX_ALLOWLIST_BYTES {
                        bail!(".crumb/{ALLOWLIST_FILE} is too large");
                    }
                    let text = fs::read_to_string(&path)
                        .with_context(|| format!("could not read .crumb/{ALLOWLIST_FILE}"))?;
                    return Ok(Some((Self::parse(&text)?, crumb)));
                }
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("could not read .crumb/{ALLOWLIST_FILE}"));
                }
            }
        }
        Ok(None)
    }

    /// Parses the file's text; every id must be a Discord id.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid JSON or an id that is not a Discord id.
    pub fn parse(text: &str) -> Result<Self> {
        let list: Self = serde_json::from_str(text)
            .with_context(|| format!(".crumb/{ALLOWLIST_FILE} is not valid"))?;
        for (server, rule) in &list.servers {
            if !is_snowflake(server) || !rule.channels.iter().all(|id| is_snowflake(id)) {
                bail!(".crumb/{ALLOWLIST_FILE} has an id that is not a Discord id");
            }
        }
        Ok(list)
    }

    /// The listed server ids.
    pub fn servers(&self) -> impl Iterator<Item = &str> {
        self.servers.keys().map(String::as_str)
    }

    /// The allowed channels of a server: `None` when the server is not
    /// listed, an empty slice when every channel is allowed.
    #[must_use]
    pub fn channels(&self, server: &str) -> Option<&[String]> {
        self.servers
            .get(server)
            .map(|rule| rule.channels.as_slice())
    }

    #[must_use]
    pub fn server(&self, server: &str) -> Verdict {
        if self.servers.contains_key(server) {
            Verdict::Allowed
        } else {
            Verdict::Refused(format!(
                "Server {server} is not allowed in .crumb/{ALLOWLIST_FILE}. Only the user can \
                 add it there."
            ))
        }
    }

    /// Whether a channel or thread may be read or posted to.
    #[must_use]
    pub fn channel(&self, channel: &DiscordChannel) -> Verdict {
        let Some(server) = &channel.guild_id else {
            return Verdict::Refused(
                "Direct messages are not available to the Discord tools.".to_owned(),
            );
        };
        let Some(allowed) = self.channels(server) else {
            return self.server(server);
        };
        let parent = channel.parent_id.as_ref().filter(|_| channel.is_thread());
        if allowed.is_empty()
            || allowed.contains(&channel.id)
            || parent.is_some_and(|parent| allowed.contains(parent))
        {
            Verdict::Allowed
        } else {
            Verdict::Refused(format!(
                "Channel {} is not allowed for server {server} in .crumb/{ALLOWLIST_FILE}. Only \
                 the user can add it there.",
                channel.id
            ))
        }
    }
}
