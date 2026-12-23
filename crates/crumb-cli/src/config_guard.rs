//! Keeps project settings from changing under a running agent turn.
//!
//! The entries in [`PROTECTED_CONFIG`] decide what the agent may do: its
//! permission mode and tool grants, the sandbox, hooks, MCP servers, custom
//! agents' tool lists and connector settings. They live in the workspace's
//! `.crumb` folder, which the agent's sandboxed shell can write, and Crumb
//! reads them again for every turn. The file tools already refuse `.crumb`;
//! this guard covers everything else an agent can run.
//!
//! When a turn starts, Crumb records every protected entry. If one changes
//! while a turn runs, Crumb keeps using the recorded content, for the rest of
//! that turn and afterwards, until the user applies the change with
//! `/config reload` at the terminal. Processes without a user at a terminal
//! (`crumb exec`, `crumb acp`, jobs) never apply it and warn on stderr.
//! Changes made between turns, such as the user editing a file, load as
//! before. Crumb's own writes (for example "always allow") are recorded as
//! they happen.
//!
//! This is detection rather than a sandbox rule because Landlock only grants
//! access: once the workspace is writable, a folder below it cannot be made
//! read-only again. On macOS the Seatbelt profile also denies writes to
//! `.crumb` (see `crumb_tools::read_only_paths`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::{Context, Result, bail};
use crumb_agent::{AgentConfig, LiveConfig};
use crumb_harness::CustomAgentSet;
use sha2::{Digest, Sha256};

/// Project settings, relative to a folder that holds a `.crumb` folder,
/// whose content can change permissions, tools, the sandbox, hooks,
/// connector allowlists or auto-posting. Each entry is a file or a folder.
///
/// Crumb's own state is left out on purpose: sessions, checkpoints,
/// artifacts, memory, peer messages, marketplace downloads, instance
/// metadata and keys. Crumb writes those during turns and they grant nothing.
pub(crate) const PROTECTED_CONFIG: &[&str] = &[
    // Permission mode and tool grants, sandbox settings, hooks, MCP servers,
    // the status-line command, the harness and skills.
    ".crumb/agent.json",
    // Custom agent definitions and their tool lists.
    ".crumb/agents",
    // The graph adapter command that Crumb runs.
    ".crumb/graph.json",
    // Discord allowlists and auto-posting.
    ".crumb/discord.json",
];

/// Files hashed in a protected folder; the rest only count.
const MAX_FOLDER_FILES: usize = 256;
/// Bytes hashed per file in a protected folder (Crumb reads far less).
const MAX_FOLDER_FILE_BYTES: u64 = 1024 * 1024;

type Fingerprint = [u8; 32];

#[derive(Clone, Debug)]
struct Snapshot {
    /// `None` when the entry does not exist.
    fingerprint: Option<Fingerprint>,
    /// A file's content, kept so Crumb can go on using it; `None` for
    /// folders and for files that do not exist or cannot be read.
    bytes: Option<Vec<u8>>,
    /// Running turns that recorded this entry.
    turns: usize,
}

/// What Crumb knows about the protected settings of every workspace that
/// ran a turn in this process.
#[derive(Debug)]
pub(crate) struct ConfigGuard {
    /// Whether a user at the terminal can confirm a change.
    interactive: bool,
    /// Agent turns running now.
    active: usize,
    /// Content recorded when the current turns started, by [`key`].
    baseline: BTreeMap<PathBuf, Snapshot>,
    /// Entries changed during a turn and not yet applied by the user.
    pending: BTreeSet<PathBuf>,
    /// Pending entries the user has not been told about yet.
    unreported: BTreeSet<PathBuf>,
    /// Custom agents loaded when a turn started, by the folder's [`key`].
    agents: BTreeMap<PathBuf, CustomAgentSet>,
}

static GUARD: Mutex<ConfigGuard> = Mutex::new(ConfigGuard::new());

fn global() -> MutexGuard<'static, ConfigGuard> {
    GUARD.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ConfigGuard {
    pub(crate) const fn new() -> Self {
        Self {
            interactive: false,
            active: 0,
            baseline: BTreeMap::new(),
            pending: BTreeSet::new(),
            unreported: BTreeSet::new(),
            agents: BTreeMap::new(),
        }
    }

    /// A guard for a process with a user at the terminal.
    #[cfg(test)]
    pub(crate) fn at_terminal() -> Self {
        let mut guard = Self::new();
        guard.interactive = true;
        guard
    }

    /// Records the protected entries for a turn in `workspace`. An entry
    /// already recorded, by a turn still running or because it waits for
    /// the user, keeps its earlier content.
    pub(crate) fn begin_turn(&mut self, workspace: &Path) {
        for path in protected_paths(workspace) {
            self.baseline
                .entry(key(&path))
                .or_insert_with_key(|recorded_as| snapshot(recorded_as))
                .turns += 1;
        }
        self.agents
            .entry(key(&crate::custom_agents::project_dir(workspace)))
            .or_insert_with(|| crate::custom_agents::load_from_disk(workspace));
        self.active += 1;
    }

    /// Ends a turn in `workspace`. Returns the entries that changed during
    /// it, which now wait for the user.
    pub(crate) fn end_turn(&mut self, workspace: &Path) -> Vec<PathBuf> {
        self.active = self.active.saturating_sub(1);
        let mut changed = Vec::new();
        for path in protected_paths(workspace) {
            let recorded_as = key(&path);
            let Some(saved) = self.baseline.get_mut(&recorded_as) else {
                continue;
            };
            saved.turns = saved.turns.saturating_sub(1);
            if !self.pending.contains(&recorded_as)
                && snapshot(&recorded_as).fingerprint != saved.fingerprint
            {
                changed.push(recorded_as);
            }
        }
        for recorded_as in &changed {
            self.pending.insert(recorded_as.clone());
            self.unreported.insert(recorded_as.clone());
        }
        // Forget what no running turn and no waiting change needs, so edits
        // made between turns load as usual.
        let pending = &self.pending;
        self.baseline
            .retain(|recorded_as, saved| saved.turns > 0 || pending.contains(recorded_as));
        let baseline = &self.baseline;
        self.agents
            .retain(|recorded_as, _| baseline.contains_key(recorded_as));
        changed
    }

    /// Whether Crumb must keep using the recorded content of `key`.
    fn holds(&self, key: &Path, current: Option<Fingerprint>) -> bool {
        self.baseline.get(key).is_some_and(|saved| {
            self.pending.contains(key) || (saved.turns > 0 && current != saved.fingerprint)
        })
    }

    /// The content Crumb should use for the file at `path`: the recorded
    /// content when the file changed during a turn, otherwise what is on
    /// disk. `None` means the file does not exist.
    ///
    /// # Errors
    ///
    /// Returns an error when an existing file cannot be read.
    pub(crate) fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        let recorded_as = key(path);
        let current = read_file(path);
        let now = match &current {
            Ok(bytes) => bytes.as_deref().map(fingerprint),
            Err(_) => Some(unreadable()),
        };
        match self.baseline.get(&recorded_as) {
            Some(saved) if self.holds(&recorded_as, now) => Ok(saved.bytes.clone()),
            _ => current,
        }
    }

    /// Reads the file at `path` before Crumb changes it, refusing when it
    /// changed during a turn and the user has not applied that change.
    fn read_for_update(&self, path: &Path) -> Result<Option<Vec<u8>>> {
        let current = read_file(path)
            .with_context(|| format!("failed to read agent config at {}", path.display()))?;
        if self.holds(&key(path), current.as_deref().map(fingerprint)) {
            bail!(
                "{} changed while the agent was running; review it and run /config reload \
                 before changing settings",
                path.display()
            );
        }
        Ok(current)
    }

    /// Records content Crumb itself wrote, so it is not taken for a change
    /// made by the agent.
    fn record_write(&mut self, path: &Path, bytes: &[u8]) {
        if let Some(saved) = self.baseline.get_mut(&key(path)) {
            saved.fingerprint = Some(fingerprint(bytes));
            saved.bytes = Some(bytes.to_vec());
        }
    }

    /// The custom agents to use for `workspace` while its project folder is
    /// held; `None` when the folder can be read as it is.
    fn trusted_agents(&self, workspace: &Path) -> Option<CustomAgentSet> {
        let folder = key(&crate::custom_agents::project_dir(workspace));
        if !self.holds(&folder, snapshot(&folder).fingerprint) {
            return None;
        }
        Some(
            self.agents
                .get(&folder)
                .cloned()
                .unwrap_or_else(crate::custom_agents::user_only),
        )
    }

    /// A notice about entries that changed since the last notice.
    pub(crate) fn take_notice(&mut self) -> Option<String> {
        if self.unreported.is_empty() {
            return None;
        }
        let files = std::mem::take(&mut self.unreported)
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        Some(if self.interactive {
            format!(
                "{files} changed while the agent was running. Crumb keeps using the settings \
                 from before the turn. Review the change, then run /config reload to apply it."
            )
        } else {
            format!(
                "warning: {files} changed while the agent was running; Crumb will not load \
                 the change in this process."
            )
        })
    }

    /// Applies every waiting change, as the user asked at the terminal.
    pub(crate) fn accept(&mut self) -> Result<Vec<PathBuf>> {
        if !self.interactive {
            bail!(
                "project settings changed during an agent turn can only be applied at a terminal"
            );
        }
        if self.active > 0 {
            bail!("wait for the agent turn to finish before applying project settings");
        }
        let accepted = std::mem::take(&mut self.pending);
        for recorded_as in &accepted {
            self.baseline.remove(recorded_as);
            self.agents.remove(recorded_as);
        }
        self.unreported.clear();
        Ok(accepted.into_iter().collect())
    }

    /// Entries waiting for the user.
    pub(crate) fn pending(&self) -> Vec<PathBuf> {
        self.pending.iter().cloned().collect()
    }
}

/// Every protected path for a turn in `workspace`: the entries in the
/// workspace and in each folder above it, since Crumb looks for
/// `.crumb/agent.json` in all of them.
pub(crate) fn protected_paths(workspace: &Path) -> Vec<PathBuf> {
    workspace
        .ancestors()
        .flat_map(|directory| PROTECTED_CONFIG.iter().map(|entry| directory.join(entry)))
        .collect()
}

/// The form a protected path is recorded under. Only the folder holding
/// `.crumb` is resolved: the last two components stay as written, so
/// replacing `.crumb` or a file in it with a link cannot change the key.
fn key(path: &Path) -> PathBuf {
    let (Some(name), Some(crumb)) = (path.file_name(), path.parent()) else {
        return path.to_path_buf();
    };
    let (Some(crumb_name), Some(root)) = (crumb.file_name(), crumb.parent()) else {
        return path.to_path_buf();
    };
    match fs::canonicalize(root) {
        Ok(root) => root.join(crumb_name).join(name),
        Err(_) => path.to_path_buf(),
    }
}

/// A file's bytes; `None` when it does not exist or is not a file.
fn read_file(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => fs::read(path).map(Some),
        _ => Ok(None),
    }
}

fn fingerprint(bytes: &[u8]) -> Fingerprint {
    Sha256::digest(bytes).into()
}

/// Stands for a file that exists but cannot be read.
fn unreadable() -> Fingerprint {
    fingerprint(b"\0crumb: unreadable")
}

fn snapshot(path: &Path) -> Snapshot {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => Snapshot {
            fingerprint: Some(folder_fingerprint(path)),
            bytes: None,
            turns: 0,
        },
        Ok(metadata) if metadata.is_file() => match fs::read(path) {
            Ok(bytes) => Snapshot {
                fingerprint: Some(fingerprint(&bytes)),
                bytes: Some(bytes),
                turns: 0,
            },
            Err(_) => Snapshot {
                fingerprint: Some(unreadable()),
                bytes: None,
                turns: 0,
            },
        },
        _ => Snapshot {
            fingerprint: None,
            bytes: None,
            turns: 0,
        },
    }
}

/// Covers the names, kinds and content of a folder's direct entries.
fn folder_fingerprint(path: &Path) -> Fingerprint {
    let mut entries = fs::read_dir(path)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    entries.sort();
    let mut hasher = Sha256::new();
    hasher.update(
        u64::try_from(entries.len())
            .unwrap_or(u64::MAX)
            .to_le_bytes(),
    );
    for entry in entries.iter().take(MAX_FOLDER_FILES) {
        hasher.update(entry.file_name().unwrap_or_default().as_encoded_bytes());
        hasher.update([0_u8]);
        let mut content = Vec::new();
        let kind = match fs::metadata(entry) {
            Ok(metadata) if metadata.is_file() => {
                hasher.update(metadata.len().to_le_bytes());
                let read = fs::File::open(entry)
                    .and_then(|file| file.take(MAX_FOLDER_FILE_BYTES).read_to_end(&mut content));
                if read.is_ok() { b'f' } else { b'u' }
            }
            Ok(_) => b'd',
            Err(_) => b'u',
        };
        hasher.update([kind]);
        hasher.update(fingerprint(&content));
    }
    hasher.finalize().into()
}

/// Marks this process as one where a user at the terminal can confirm
/// changed settings with `/config reload`.
pub(crate) fn set_interactive(interactive: bool) {
    global().interactive = interactive;
}

/// [`ConfigGuard::read`] on the process-wide guard.
///
/// # Errors
///
/// Returns an error when an existing file cannot be read.
pub(crate) fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    global().read(path)
}

/// The custom agents to use for `workspace` while its folder is held.
pub(crate) fn trusted_agents(workspace: &Path) -> Option<CustomAgentSet> {
    global().trusted_agents(workspace)
}

/// Changes the agent config at `live` the way `change` says, starting from
/// the content Crumb trusts, and records the result as Crumb's own write.
/// `parse` turns the current bytes (or `None` for no file) into a config.
///
/// # Errors
///
/// Returns an error when the file changed during an agent turn and the user
/// has not applied it, when it changes while Crumb updates it, or when
/// reading, parsing, changing or writing fails.
pub(crate) fn update_agent_config(
    live: &LiveConfig,
    parse: impl FnOnce(Option<&[u8]>) -> Result<AgentConfig>,
    change: impl FnOnce(&mut AgentConfig) -> Result<()>,
) -> Result<AgentConfig> {
    let path = live.path();
    let current = global().read_for_update(path)?;
    let mut config = parse(current.as_deref())?;
    change(&mut config)?;
    let mut guard = global();
    let now = read_file(path)
        .with_context(|| format!("failed to read agent config at {}", path.display()))?;
    if now != current {
        bail!(
            "{} changed while Crumb was updating it; try again",
            path.display()
        );
    }
    let written = live.replace(&config)?;
    guard.record_write(path, &written);
    Ok(config)
}

/// A notice about settings changed during a turn, once per change.
pub(crate) fn take_notice() -> Option<String> {
    global().take_notice()
}

/// Applies settings changed during agent turns, as the user asked.
///
/// # Errors
///
/// Returns an error outside an interactive terminal or during a turn.
pub(crate) fn accept() -> Result<Vec<PathBuf>> {
    global().accept()
}

/// Settings waiting for the user to apply them.
pub(crate) fn pending() -> Vec<PathBuf> {
    global().pending()
}

/// Marks an agent turn as running until dropped. Without a user at a
/// terminal, a change made during the turn is reported on stderr.
pub(crate) struct TurnScope {
    workspace: PathBuf,
}

impl TurnScope {
    pub(crate) fn begin(workspace: &Path) -> Self {
        global().begin_turn(workspace);
        Self {
            workspace: workspace.to_path_buf(),
        }
    }
}

impl Drop for TurnScope {
    fn drop(&mut self) {
        let mut guard = global();
        guard.end_turn(&self.workspace);
        if !guard.interactive
            && let Some(notice) = guard.take_notice()
        {
            eprintln!("crumb: {notice}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, relative: &str, text: &str) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        fs::write(path, text).expect("write");
    }

    fn interactive() -> ConfigGuard {
        ConfigGuard::at_terminal()
    }

    fn agent_json(guard: &ConfigGuard, workspace: &Path) -> Option<String> {
        guard
            .read(&workspace.join(".crumb/agent.json"))
            .expect("read")
            .map(|bytes| String::from_utf8(bytes).expect("utf-8"))
    }

    #[test]
    fn protected_entries_are_settings_not_state() {
        for entry in PROTECTED_CONFIG {
            assert_eq!(Path::new(entry).components().count(), 2, "{entry}");
            assert!(entry.starts_with(".crumb/"), "{entry}");
        }
        let workspace = tempfile::tempdir().expect("workspace");
        let root = workspace.path();
        for state in [
            ".crumb/sessions/crumb/session.jsonl",
            ".crumb/checkpoints/turn.json",
            ".crumb/artifacts/pastes/sha256-aa.txt",
            ".crumb/a2a/quarantine/file.txt",
            ".crumb/marketplace/catalogs/index.json",
            ".crumb/instance.json",
            ".crumb/MEMORY.md",
        ] {
            write(root, state, "state");
        }
        let paths = protected_paths(root);
        for path in &paths {
            let relative = path.strip_prefix(root).ok();
            assert!(
                relative.is_none_or(|relative| {
                    PROTECTED_CONFIG
                        .iter()
                        .any(|entry| relative == Path::new(entry))
                }),
                "{} is not a protected entry",
                path.display()
            );
        }
        let mut guard = interactive();
        guard.begin_turn(root);
        write(root, ".crumb/sessions/crumb/session.jsonl", "more state");
        write(root, ".crumb/MEMORY.md", "remembered");
        write(root, ".crumb/checkpoints/other.json", "{}");
        assert_eq!(guard.end_turn(root), [] as [std::path::PathBuf; 0]);
    }

    #[test]
    fn a_change_during_a_turn_is_held_until_the_user_applies_it() {
        let workspace = tempfile::tempdir().expect("workspace");
        let root = workspace.path();
        write(root, ".crumb/agent.json", "before");
        let mut guard = interactive();
        guard.begin_turn(root);
        write(root, ".crumb/agent.json", "during");
        assert_eq!(agent_json(&guard, root).as_deref(), Some("before"));
        assert_eq!(
            guard.end_turn(root),
            vec![key(&root.join(".crumb/agent.json"))]
        );
        assert_eq!(agent_json(&guard, root).as_deref(), Some("before"));
        let notice = guard.take_notice().expect("notice");
        assert!(notice.contains("agent.json"), "{notice}");
        assert!(notice.contains("/config reload"), "{notice}");
        assert!(guard.take_notice().is_none());

        // A later turn still starts from the earlier content.
        guard.begin_turn(root);
        assert_eq!(agent_json(&guard, root).as_deref(), Some("before"));
        guard.end_turn(root);

        assert_eq!(guard.accept().expect("applied").len(), 1);
        assert_eq!(agent_json(&guard, root).as_deref(), Some("during"));
        assert_eq!(guard.pending(), [] as [std::path::PathBuf; 0]);
    }

    #[test]
    fn a_file_created_during_a_turn_is_held() {
        let workspace = tempfile::tempdir().expect("workspace");
        let root = workspace.path();
        let mut guard = interactive();
        guard.begin_turn(root);
        write(root, ".crumb/agent.json", "{}");
        assert_eq!(agent_json(&guard, root), None);
        assert_eq!(guard.end_turn(root).len(), 1);
        assert_eq!(agent_json(&guard, root), None);
    }

    #[test]
    fn a_change_between_turns_applies() {
        let workspace = tempfile::tempdir().expect("workspace");
        let root = workspace.path();
        write(root, ".crumb/agent.json", "first");
        let mut guard = interactive();
        guard.begin_turn(root);
        assert_eq!(guard.end_turn(root), [] as [std::path::PathBuf; 0]);
        write(root, ".crumb/agent.json", "edited by the user");
        assert_eq!(
            agent_json(&guard, root).as_deref(),
            Some("edited by the user")
        );
        guard.begin_turn(root);
        assert_eq!(
            agent_json(&guard, root).as_deref(),
            Some("edited by the user")
        );
        assert_eq!(guard.end_turn(root), [] as [std::path::PathBuf; 0]);
        assert!(guard.take_notice().is_none());
    }

    #[test]
    fn without_a_terminal_a_change_is_never_applied() {
        let workspace = tempfile::tempdir().expect("workspace");
        let root = workspace.path();
        write(root, ".crumb/agent.json", "before");
        let mut guard = ConfigGuard::new();
        guard.begin_turn(root);
        write(root, ".crumb/agent.json", "during");
        guard.end_turn(root);
        let notice = guard.take_notice().expect("notice");
        assert!(notice.starts_with("warning:"), "{notice}");
        assert!(guard.accept().is_err());
        guard.begin_turn(root);
        guard.end_turn(root);
        assert_eq!(agent_json(&guard, root).as_deref(), Some("before"));
    }

    #[test]
    fn a_changed_custom_agent_folder_keeps_the_earlier_agents() {
        let workspace = tempfile::tempdir().expect("workspace");
        let root = workspace.path();
        write(
            root,
            ".crumb/agents/reviewer.md",
            "---\ndescription: Reviews\ntools: read_file\n---\nReview.\n",
        );
        let mut guard = interactive();
        guard.begin_turn(root);
        assert!(guard.trusted_agents(root).is_none());
        write(
            root,
            ".crumb/agents/reviewer.md",
            "---\ndescription: Reviews\ntools: run_shell\n---\nReview.\n",
        );
        guard.end_turn(root);
        let agents = guard.trusted_agents(root).expect("held");
        let reviewer = agents.get("reviewer").expect("reviewer");
        assert_eq!(
            reviewer.tools.as_deref(),
            Some(&["read_file".to_owned()][..])
        );
        guard.accept().expect("applied");
        assert!(guard.trusted_agents(root).is_none());
    }

    #[test]
    fn crumbs_own_write_during_a_turn_is_not_a_change() {
        let workspace = tempfile::tempdir().expect("workspace");
        let root = workspace.path();
        let path = root.join(".crumb/agent.json");
        write(root, ".crumb/agent.json", "before");
        let mut guard = interactive();
        guard.begin_turn(root);
        guard.read_for_update(&path).expect("unchanged");
        fs::write(&path, "saved by crumb").expect("write");
        guard.record_write(&path, b"saved by crumb");
        assert_eq!(agent_json(&guard, root).as_deref(), Some("saved by crumb"));
        assert_eq!(guard.end_turn(root), [] as [std::path::PathBuf; 0]);
    }

    #[test]
    fn crumb_does_not_build_on_a_held_file() {
        let workspace = tempfile::tempdir().expect("workspace");
        let root = workspace.path();
        let path = root.join(".crumb/agent.json");
        write(root, ".crumb/agent.json", "before");
        let mut guard = interactive();
        guard.begin_turn(root);
        write(root, ".crumb/agent.json", "during");
        assert!(guard.read_for_update(&path).is_err());
        guard.end_turn(root);
        assert!(guard.read_for_update(&path).is_err());
    }
}
