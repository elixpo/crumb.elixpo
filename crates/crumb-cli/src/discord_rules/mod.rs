//! Per-channel rules and scheduled digests for the self-hosted Discord bot.
//!
//! Rules are written by the user in `.crumb/discord.json` and validated
//! strictly when loaded; the model can never create or change them. See
//! `docs/guides/discord-rules.md` for the format.
//!
//! - [`parse`] reads and validates the `rules` arrays.
//! - [`evaluate`] matches Gateway events against rules, with loop protection,
//!   cooldowns and daily caps, and finds due digests.
//! - [`execute`] carries out what a rule asks for through two traits that
//!   the inbound-turn code implements.
//! - [`persist`] keeps the digest ledger under `.crumb/discord/`.
//! - [`timing`] parses schedules, UTC offsets and durations.

// Wired into `crumb discord serve` once the Gateway and inbound-turn work
// lands; until then only the tests use it.
#![allow(dead_code)]

pub(crate) mod evaluate;
pub(crate) mod execute;
pub(crate) mod parse;
pub(crate) mod persist;
pub(crate) mod timing;

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use parse::{RuleError, RuleSet, Trigger, parse_rules};
use persist::DigestLedger;

const STATUS_TIME: &str = "%Y-%m-%d %H:%M UTC";

/// The project's Discord config file.
pub(crate) fn config_path(workspace: &Path) -> PathBuf {
    workspace.join(".crumb").join("discord.json")
}

/// Loads the rules from `.crumb/discord.json`. A missing file has no rules;
/// a file that is not valid JSON is reported as one error.
pub(crate) fn load(workspace: &Path) -> RuleSet {
    let path = config_path(workspace);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return RuleSet::default(),
        Err(error) => return file_error(format!("cannot read the file: {error}")),
    };
    match serde_json::from_str(&text) {
        Ok(document) => parse_rules(&document),
        Err(error) => file_error(format!("not valid JSON: {error}")),
    }
}

fn file_error(message: String) -> RuleSet {
    RuleSet {
        rules: Vec::new(),
        errors: vec![RuleError {
            location: ".crumb/discord.json".to_owned(),
            message,
        }],
    }
}

/// Lines for `crumb discord status` and `/discord status`: the rule count,
/// every skipped rule with its reason, and each digest's next run.
pub(crate) fn status_lines(
    set: &RuleSet,
    ledger: &DigestLedger,
    now: DateTime<Utc>,
) -> Vec<String> {
    let mut lines = vec![format!(
        "rules: {} active, {} skipped",
        set.rules.len(),
        set.errors.len()
    )];
    for error in &set.errors {
        lines.push(format!("  skipped {}: {}", error.location, error.message));
    }
    for rule in &set.rules {
        let Trigger::Schedule(schedule) = &rule.trigger else {
            continue;
        };
        let next = schedule.next_due(now).format(STATUS_TIME);
        let last = ledger.last_run(&rule.id).map_or_else(
            || "never".to_owned(),
            |time| time.format(STATUS_TIME).to_string(),
        );
        lines.push(format!(
            "  digest \"{}\": {}, next {next}, last {last}",
            rule.id,
            schedule.describe()
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_rules_and_reports_errors() {
        let workspace = tempfile::tempdir().expect("temporary directory");
        assert_eq!(load(workspace.path()), RuleSet::default());
        std::fs::create_dir_all(workspace.path().join(".crumb")).expect("directory");
        std::fs::write(config_path(workspace.path()), "{").expect("write");
        assert!(
            load(workspace.path()).errors[0]
                .message
                .contains("not valid JSON")
        );
        std::fs::write(
            config_path(workspace.path()),
            r#"{"servers": {"1": {"channels": {"2": {"auto_post": false, "rules": [
                {"name": "morning", "trigger": {"schedule": {"daily": "09:00", "tz": "+05:30"}},
                 "action": {"digest": {"channels": ["2"], "to": "owner_dm"}}},
                {"trigger": "mention", "action": "post_everywhere"}
            ]}}}}}"#,
        )
        .expect("write");
        let set = load(workspace.path());
        let now = DateTime::parse_from_rfc3339("2026-12-22T00:00:00Z")
            .expect("valid timestamp")
            .with_timezone(&Utc);
        let lines = status_lines(&set, &DigestLedger::default(), now);
        assert_eq!(lines[0], "rules: 1 active, 1 skipped");
        assert!(lines[1].contains("servers.1.channels.2.rules[1]"));
        assert!(lines[1].contains("unknown action \"post_everywhere\""));
        assert_eq!(
            lines[2],
            "  digest \"morning\": daily 09:00 +05:30, next 2026-12-22 03:30 UTC, last never"
        );
    }
}
