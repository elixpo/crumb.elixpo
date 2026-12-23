//! Hosted `crumb exec`: one run inside a throwaway sandbox, such as the
//! one chat.elixpo starts for a coding task.
//!
//! Hosted mode is on when `crumb exec` gets `--state-dir <dir>` or the
//! `CRUMB_STATE_DIR` variable. Then:
//!
//! - Crumb keeps its state in two folders only: the workspace's `.crumb/`
//!   and the state folder. Everything Crumb would keep under `~/.crumb`
//!   (user memory, profiles, custom agents, the sessions index, MCP
//!   sign-ins, marketplace caches) is read from and written to the state
//!   folder instead, and Crumb never writes to the home folder.
//! - The operating system keyring is off for the whole process
//!   ([`crumb_auth::disable_native_store`]): credentials come from the
//!   environment only. Nothing opens a browser or asks to sign in.
//! - The launcher's `--approvals` is the only approval authority: the
//!   workspace's own `permissions.mode` and `allow_*` lists are ignored,
//!   and the sandbox setting cannot be turned off from the workspace.
//! - Agent shell commands follow the sandbox rule in [`SandboxPolicy`].
//!
//! Outside hosted mode none of this changes anything.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use crumb_agent::{AgentConfig, ApprovalMode, CancellationToken, ToolPermissions, TurnStatus};
use crumb_harness::ToolHooks;

/// Environment variable that turns hosted mode on, like `--state-dir`.
pub(crate) const STATE_DIR_ENV: &str = "CRUMB_STATE_DIR";

static STATE_DIR: OnceLock<PathBuf> = OnceLock::new();
static SHELL_REFUSED: AtomicBool = AtomicBool::new(false);

/// Tools that start a process on the machine. Hosted mode refuses them when
/// [`SandboxPolicy::ShellRefused`] applies.
const SHELL_TOOLS: &[&str] = &[
    "run_shell",
    "run_shell_outside_sandbox",
    "run_disposable",
    "start_background",
];

/// What a refused shell tool tells the model.
pub(crate) const SHELL_REFUSED_MESSAGE: &str = "shell commands are refused here: this machine has no OS sandbox (Landlock or Seatbelt) and the approval mode is not full-access. Do not retry; tell the user. The launcher can pass --allow-unconfined when the machine itself is the sandbox.";

/// Picks the state folder: `--state-dir` first, then `CRUMB_STATE_DIR`.
/// An empty value is the same as none.
pub(crate) fn requested_state_dir(
    flag: Option<&Path>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    flag.map(Path::to_path_buf)
        .or_else(|| env(STATE_DIR_ENV).map(PathBuf::from))
        .filter(|dir| !dir.as_os_str().is_empty())
}

/// Turns hosted mode on for the rest of this process, creating the state
/// folder when needed. Returns the folder's canonical path.
///
/// # Errors
///
/// Returns an error when the folder cannot be created, or when hosted mode
/// is already on with another folder.
pub(crate) fn activate(dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("state folder `{}` could not be created", dir.display()))?;
    let dir = std::fs::canonicalize(dir)
        .with_context(|| format!("state folder `{}` could not be resolved", dir.display()))?;
    crumb_auth::disable_native_store();
    let active = STATE_DIR.get_or_init(|| dir.clone());
    if *active != dir {
        bail!("hosted mode is already using another state folder");
    }
    Ok(dir)
}

/// The state folder, when hosted mode is on.
pub(crate) fn state_dir() -> Option<&'static Path> {
    STATE_DIR.get().map(PathBuf::as_path)
}

/// Whether hosted mode is on.
pub(crate) fn active() -> bool {
    state_dir().is_some()
}

/// The folder that holds Crumb's per-user `.crumb` folder: the state folder
/// in hosted mode, the home folder otherwise.
pub(crate) fn user_home() -> Option<PathBuf> {
    match state_dir() {
        Some(dir) => Some(dir.to_path_buf()),
        None => directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf()),
    }
}

/// `<user home>/.crumb/<relative>`, or an error naming the missing home.
pub(crate) fn user_crumb_path(relative: &str) -> Result<PathBuf> {
    Ok(user_home()
        .context("home directory is unavailable")?
        .join(".crumb")
        .join(relative))
}

/// The user's persona profiles, from the state folder in hosted mode.
pub(crate) fn profile_store() -> Result<crumb_profile::ProfileStore> {
    if let Some(dir) = state_dir() {
        return Ok(crumb_profile::ProfileStore::new(
            dir.join(".crumb").join("profiles"),
        ));
    }
    crumb_profile::ProfileStore::discover()
}

/// The workspace's and the user's approved memory, with the user's half in
/// the state folder in hosted mode.
pub(crate) fn memory_set(workspace: &Path) -> Result<crumb_memory::MemorySet> {
    match state_dir() {
        Some(dir) => Ok(crumb_memory::MemorySet::discover_with_home(workspace, dir)),
        None => crumb_memory::MemorySet::discover(workspace),
    }
}

/// Makes the launcher's approval mode the only authority over a hosted
/// turn. The workspace's config comes from the repository being worked on,
/// so its own mode and allow lists are dropped, and it cannot turn the
/// sandbox off. Without `--approvals`, Crumb's default mode applies.
pub(crate) fn harden_permissions(config: &mut AgentConfig, approvals: Option<ApprovalMode>) {
    let defaults = ToolPermissions::default();
    config.permissions = ToolPermissions {
        mode: approvals.unwrap_or(defaults.mode),
        sandbox: true,
        ..defaults
    };
}

/// How agent shell commands run in this `crumb exec`, sent as the
/// `sandbox` event's `policy`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SandboxPolicy {
    /// Commands run confined: writes stay in the workspace, temp and
    /// toolchain caches, and credential folders cannot be read.
    Confined,
    /// `--approvals full-access`: commands run unconfined by design.
    FullAccess,
    /// `permissions.sandbox = false` in the workspace config (never in
    /// hosted mode).
    Off,
    /// No OS confinement here, and commands run anyway: outside hosted mode
    /// as before, or in hosted mode with `--allow-unconfined`.
    Unconfined,
    /// Hosted mode with no OS confinement and no `--allow-unconfined`:
    /// shell tools fail with [`SHELL_REFUSED_MESSAGE`].
    ShellRefused,
}

impl SandboxPolicy {
    /// The rule, from what this machine supports and what the launcher set.
    pub(crate) fn decide(
        available: bool,
        permissions: &ToolPermissions,
        hosted: bool,
        allow_unconfined: bool,
    ) -> Self {
        if permissions.mode == ApprovalMode::FullAccess {
            Self::FullAccess
        } else if !permissions.sandbox {
            Self::Off
        } else if available {
            Self::Confined
        } else if hosted && !allow_unconfined {
            Self::ShellRefused
        } else {
            Self::Unconfined
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Confined => "confined",
            Self::FullAccess => "full_access",
            Self::Off => "off",
            Self::Unconfined => "unconfined",
            Self::ShellRefused => "shell_refused",
        }
    }
}

/// The confinement this platform uses for agent commands, or `none` when
/// it is not available.
pub(crate) const fn sandbox_mechanism(available: bool) -> &'static str {
    if !available {
        "none"
    } else if cfg!(target_os = "macos") {
        "seatbelt"
    } else {
        "landlock"
    }
}

/// The `sandbox` event `crumb exec --stream-json` writes after `started`.
pub(crate) fn sandbox_event(available: bool, policy: SandboxPolicy) -> serde_json::Value {
    serde_json::json!({
        "type": "sandbox",
        "available": available,
        "mechanism": sandbox_mechanism(available),
        "policy": policy.as_str(),
    })
}

/// Probes the OS sandbox and applies the rule for this process. Returns the
/// `sandbox` event to report it.
pub(crate) fn apply_sandbox_rule(
    permissions: &ToolPermissions,
    allow_unconfined: bool,
) -> serde_json::Value {
    let available =
        cfg!(any(target_os = "linux", target_os = "macos")) && crumb_tools::sandbox_available();
    let policy = SandboxPolicy::decide(available, permissions, active(), allow_unconfined);
    if policy == SandboxPolicy::ShellRefused {
        SHELL_REFUSED.store(true, Ordering::SeqCst);
    }
    sandbox_event(available, policy)
}

/// Puts the shell refusal in front of a turn's hooks when the sandbox rule
/// asks for it; otherwise returns `hooks` unchanged.
pub(crate) fn with_shell_guard(hooks: Option<Arc<dyn ToolHooks>>) -> Option<Arc<dyn ToolHooks>> {
    if SHELL_REFUSED.load(Ordering::SeqCst) {
        Some(Arc::new(ShellGuard { inner: hooks }))
    } else {
        hooks
    }
}

/// Refuses shell tools before approval, then defers to the user's hooks.
pub(crate) struct ShellGuard {
    pub(crate) inner: Option<Arc<dyn ToolHooks>>,
}

impl ToolHooks for ShellGuard {
    fn before_tool(
        &self,
        tool: &str,
        arguments: &serde_json::Value,
        cancellation: &CancellationToken,
    ) -> Option<String> {
        if SHELL_TOOLS.contains(&tool) {
            return Some(SHELL_REFUSED_MESSAGE.to_owned());
        }
        self.inner
            .as_ref()
            .and_then(|hooks| hooks.before_tool(tool, arguments, cancellation))
    }

    fn after_tool(
        &self,
        tool: &str,
        arguments: &serde_json::Value,
        cancellation: &CancellationToken,
    ) -> Option<String> {
        self.inner
            .as_ref()
            .and_then(|hooks| hooks.after_tool(tool, arguments, cancellation))
    }

    fn turn_finished(&self, status: TurnStatus) {
        if let Some(hooks) = &self.inner {
            hooks.turn_finished(status);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use crumb_agent::{AgentConfig, ApprovalMode, CancellationToken, ToolPermissions};
    use crumb_harness::ToolHooks;
    use serde_json::json;

    use super::{
        SHELL_REFUSED_MESSAGE, SandboxPolicy, ShellGuard, harden_permissions, requested_state_dir,
        sandbox_event,
    };

    fn permissions(mode: ApprovalMode, sandbox: bool) -> ToolPermissions {
        ToolPermissions {
            mode,
            sandbox,
            ..ToolPermissions::default()
        }
    }

    #[test]
    fn the_flag_wins_over_the_environment_and_empty_means_none() {
        let env = |name: &str| (name == "CRUMB_STATE_DIR").then(|| "/from-env".to_owned());
        assert_eq!(
            requested_state_dir(Some(Path::new("/from-flag")), &env),
            Some(PathBuf::from("/from-flag"))
        );
        assert_eq!(
            requested_state_dir(None, &env),
            Some(PathBuf::from("/from-env"))
        );
        assert_eq!(requested_state_dir(None, &|_| Some(String::new())), None);
        assert_eq!(requested_state_dir(None, &|_| None), None);
    }

    #[test]
    fn unconfined_hosted_runs_refuse_shell_unless_the_launcher_allows_it() {
        let ask = permissions(ApprovalMode::AlwaysAsk, true);
        assert_eq!(
            SandboxPolicy::decide(false, &ask, true, false),
            SandboxPolicy::ShellRefused
        );
        assert_eq!(
            SandboxPolicy::decide(false, &ask, true, true),
            SandboxPolicy::Unconfined
        );
        assert_eq!(
            SandboxPolicy::decide(true, &ask, true, false),
            SandboxPolicy::Confined
        );
        // Full access is unconfined by design, hosted or not.
        let full = permissions(ApprovalMode::FullAccess, true);
        assert_eq!(
            SandboxPolicy::decide(false, &full, true, false),
            SandboxPolicy::FullAccess
        );
        // Outside hosted mode the best-effort behaviour is unchanged.
        assert_eq!(
            SandboxPolicy::decide(false, &ask, false, false),
            SandboxPolicy::Unconfined
        );
        assert_eq!(
            SandboxPolicy::decide(
                true,
                &permissions(ApprovalMode::AlwaysAsk, false),
                false,
                false
            ),
            SandboxPolicy::Off
        );
    }

    #[test]
    fn the_sandbox_event_names_the_mechanism_and_policy() {
        let event = sandbox_event(false, SandboxPolicy::ShellRefused);
        assert_eq!(
            event,
            json!({"type": "sandbox", "available": false, "mechanism": "none", "policy": "shell_refused"})
        );
        let event = sandbox_event(true, SandboxPolicy::Confined);
        let mechanism = if cfg!(target_os = "macos") {
            "seatbelt"
        } else {
            "landlock"
        };
        assert_eq!(event["mechanism"], mechanism);
        assert_eq!(event["policy"], "confined");
    }

    #[test]
    fn the_guard_refuses_shell_tools_with_a_clear_message_and_nothing_else() {
        let guard = ShellGuard { inner: None };
        let cancellation = CancellationToken::default();
        for tool in [
            "run_shell",
            "run_shell_outside_sandbox",
            "run_disposable",
            "start_background",
        ] {
            assert_eq!(
                guard.before_tool(tool, &json!({"command": "ls"}), &cancellation),
                Some(SHELL_REFUSED_MESSAGE.to_owned())
            );
        }
        assert_eq!(
            guard.before_tool("read_file", &json!({"path": "a"}), &cancellation),
            None
        );
        assert!(SHELL_REFUSED_MESSAGE.contains("--allow-unconfined"));
    }

    #[test]
    fn hosted_permissions_come_from_the_launcher_only() {
        let mut config = AgentConfig::default();
        config.permissions.mode = ApprovalMode::FullAccess;
        config.permissions.sandbox = false;
        config
            .permissions
            .allow_execution_tools
            .insert("run_shell".to_owned());
        harden_permissions(&mut config, Some(ApprovalMode::AlwaysAsk));
        assert_eq!(config.permissions.mode, ApprovalMode::AlwaysAsk);
        assert!(config.permissions.sandbox);
        assert!(config.permissions.allow_execution_tools.is_empty());
        harden_permissions(&mut config, None);
        assert_eq!(
            config.permissions.mode,
            ToolPermissions::default().mode,
            "without --approvals the product default applies, not the workspace's"
        );
    }
}
