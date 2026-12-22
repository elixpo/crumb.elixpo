//! Which connectors unattended turns may use: the top-level `connectors` list
//! in `.crumb/discord.json`.
//!
//! ```json
//! {"connectors": ["github", "linear"], "servers": {"…": {"channels": []}}}
//! ```
//!
//! A missing file or key means no connectors. Other keys (`servers`,
//! `owner_id`, `allowed_users`, `auto_post`, …) belong to the Discord
//! settings and are ignored here. The file is the user's: agent tools cannot
//! write under `.crumb`, and unattended turns get no write tools at all.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::tools::McpServer;

/// The settings file, inside `.crumb`.
pub const UNATTENDED_CONFIG_FILE: &str = "discord.json";

const MAX_CONFIG_BYTES: u64 = 256 * 1024;

#[derive(Debug, Default, Deserialize)]
struct UnattendedConfig {
    #[serde(default)]
    connectors: Vec<String>,
}

/// Parses the `connectors` list from the file's text.
///
/// # Errors
///
/// Returns an error for invalid JSON, a `connectors` value that is not a
/// list of strings, or an entry that is not a valid server id.
pub fn parse_unattended_connectors(text: &str) -> Result<BTreeSet<String>> {
    let config: UnattendedConfig = serde_json::from_str(text)
        .with_context(|| format!(".crumb/{UNATTENDED_CONFIG_FILE} is not valid"))?;
    let mut connectors = BTreeSet::new();
    for id in config.connectors {
        let id = id.trim().to_owned();
        if !valid_connector_id(&id) {
            bail!(".crumb/{UNATTENDED_CONFIG_FILE} lists a connector that is not a valid id");
        }
        connectors.insert(id);
    }
    Ok(connectors)
}

/// Reads `.crumb/discord.json` from `start` or the nearest ancestor that has
/// one, the way `.crumb/agent.json` is found. No file means no connectors.
///
/// # Errors
///
/// Returns an error when the file exists but cannot be read or parsed.
/// Callers should then run the turn without connectors.
pub fn load_unattended_connectors(start: &Path) -> Result<BTreeSet<String>> {
    for directory in start.ancestors() {
        let path = directory.join(".crumb").join(UNATTENDED_CONFIG_FILE);
        match fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                if metadata.len() > MAX_CONFIG_BYTES {
                    bail!(".crumb/{UNATTENDED_CONFIG_FILE} is too large");
                }
                let text = fs::read_to_string(&path)
                    .with_context(|| format!("could not read .crumb/{UNATTENDED_CONFIG_FILE}"))?;
                return parse_unattended_connectors(&text);
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("could not read .crumb/{UNATTENDED_CONFIG_FILE}"));
            }
        }
    }
    Ok(BTreeSet::new())
}

/// The allowed connectors that are usable now. An MCP server counts when it
/// is configured, enabled and signed in (`signed_in` returns `Some(true)`;
/// `None`, an unreadable token store, counts as not signed in). `github`
/// also covers the native GitHub readers, which use the GitHub CLI login or
/// `GH_TOKEN` rather than an MCP sign-in, so it stays when no `github` MCP
/// server is configured.
#[must_use]
pub fn usable_connectors(
    allowed: &BTreeSet<String>,
    servers: &[McpServer],
    mut signed_in: impl FnMut(&McpServer) -> Option<bool>,
) -> BTreeSet<String> {
    allowed
        .iter()
        .filter(|id| match servers.iter().find(|server| &server.id == *id) {
            Some(server) => server.enabled && signed_in(server) == Some(true),
            None => id.as_str() == "github",
        })
        .cloned()
        .collect()
}

fn valid_connector_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}
