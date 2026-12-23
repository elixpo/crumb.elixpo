//! Operating-system confinement for agent shell commands.
//!
//! On Linux, agent commands run under a Landlock ruleset. On macOS, agent
//! commands run under a Seatbelt (`sandbox-exec`) profile. Writes are limited
//! to the workspace, temporary directories, `/dev` and the usual toolchain
//! caches, so an agent command cannot change the user's other files (for
//! example `~/.bashrc`). Everything else stays readable and executable except
//! credential stores such as `~/.ssh`, `~/.gnupg`, `~/.config/gh` and Crumb's
//! own sign-ins ([`hidden_paths`]).
//!
//! Landlock only grants access, so hiding works as a read allowlist: the
//! directories leading to a hidden path keep only the right to list entries,
//! and each of their other entries is granted in full. Hidden paths can
//! therefore be listed but not opened. Entries are taken when the command
//! starts, so files created in those directories later are not readable by
//! that command. Credentials inside a writable cache (such as
//! `~/.cargo/credentials.toml`) stay readable; the command text check asks
//! before commands that name them.
//!
//! The command is started through Crumb's own executable
//! (`crumb __sandbox-exec --write <dir>… -- <program> <args>…`), which
//! restricts itself (or on macOS, execs `/usr/bin/sandbox-exec`) and then
//! replaces itself with the real program. This needs no `unsafe` code: on
//! Linux the restriction is applied by the helper process to itself while it
//! is still single-threaded.
//!
//! The sandbox is best effort: on kernels without Landlock, on macOS without
//! `sandbox-exec`, and on other platforms, commands run unconfined. The
//! interactive shell is never sandboxed; only agent-run commands are.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Hidden subcommand that applies the sandbox and runs the real program.
pub const SANDBOX_EXEC_ARG: &str = "__sandbox-exec";

/// macOS Seatbelt wrapper binary.
pub const SEATBELT_EXEC: &str = "/usr/bin/sandbox-exec";

/// Appended to failed command output when the sandbox was active, so the
/// model asks for approval instead of retrying blocked writes.
pub(crate) const SANDBOX_HINT: &str = "Note: agent commands run in a sandbox that only allows writing inside the workspace, temporary directories and toolchain caches, and cannot read credential stores such as ~/.ssh, ~/.gnupg or ~/.config/gh (so git over SSH and the gh CLI fail there; prefer the github tools). If the user really wants this command to write elsewhere or use those credentials, run it with run_shell_outside_sandbox, which asks the user to approve it; do not retry it with run_shell.";

/// Credential stores under the home directory hidden from agent commands.
const HIDDEN_IN_HOME: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker/config.json",
    ".netrc",
    ".git-credentials",
    ".pgpass",
    ".pypirc",
    ".password-store",
    ".local/share/keyrings",
    ".crumb/mcp-oauth",
    ".crumb/pollinations.key",
];

/// Credential stores under the configuration directory (`~/.config` or
/// `$XDG_CONFIG_HOME`).
const HIDDEN_IN_CONFIG: &[&str] = &["gh", "glab-cli", "gcloud", "hub"];

/// Credential stores hidden from agent commands: SSH and GPG keys, cloud and
/// forge sign-ins, keyrings, and Crumb's own tokens. Only paths that exist
/// are returned.
#[must_use]
pub fn hidden_paths() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|home| home.join(".config")));
    let mut paths = Vec::new();
    if let Some(home) = &home {
        paths.extend(HIDDEN_IN_HOME.iter().map(|path| home.join(path)));
        paths.extend(
            HIDDEN_IN_CONFIG
                .iter()
                .map(|path| home.join(".config").join(path)),
        );
    }
    if let Some(config) = &config {
        paths.extend(HIDDEN_IN_CONFIG.iter().map(|path| config.join(path)));
    }
    for variable in ["GNUPGHOME", "PASSWORD_STORE_DIR"] {
        if let Some(value) = std::env::var_os(variable) {
            paths.push(PathBuf::from(value));
        }
    }
    paths.retain(|path| path.is_absolute() && path.symlink_metadata().is_ok());
    paths.sort();
    paths.dedup();
    paths
}

/// What the read side of the ruleset grants.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct ReadGrants {
    /// Paths readable (and executable) with everything beneath them.
    pub full: Vec<PathBuf>,
    /// Directories leading to a hidden path: their entries can be listed,
    /// nothing more.
    pub list_only: Vec<PathBuf>,
}

/// Splits read access below `root` so that no grant covers a `hidden` path.
/// Paths are compared after resolving symbolic links; a link that leads to
/// or into a hidden path is never granted.
#[must_use]
pub fn read_grants(root: &Path, hidden: &[PathBuf]) -> ReadGrants {
    let hidden = hidden
        .iter()
        .filter_map(|path| std::fs::canonicalize(path).ok())
        .collect::<Vec<_>>();
    let mut grants = ReadGrants::default();
    let Ok(root) = std::fs::canonicalize(root) else {
        return grants;
    };
    if hidden.iter().any(|path| root.starts_with(path)) {
        return grants;
    }
    if hidden.iter().any(|path| path.starts_with(&root)) {
        collect_read_grants(&root, &hidden, &mut grants);
    } else {
        grants.full.push(root);
    }
    grants
}

/// `directory` (a real directory) leads to a hidden path: it is listed only,
/// and its entries are sorted into grants.
fn collect_read_grants(directory: &Path, hidden: &[PathBuf], grants: &mut ReadGrants) {
    grants.list_only.push(directory.to_path_buf());
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // Broken links lead nowhere and are left out.
        let Ok(target) = std::fs::canonicalize(&path) else {
            continue;
        };
        if hidden.iter().any(|hidden| target.starts_with(hidden)) {
            continue;
        }
        if hidden.iter().any(|hidden| hidden.starts_with(&target)) {
            // A link to a directory above a hidden path is left out; the real
            // directory is reached on its own path.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                collect_read_grants(&path, hidden, grants);
            }
        } else {
            grants.full.push(path);
        }
    }
}

/// Directories an agent command may write to.
#[must_use]
pub fn writable_paths(workspace: &Path) -> Vec<PathBuf> {
    let mut paths = vec![
        workspace.to_path_buf(),
        std::env::temp_dir(),
        PathBuf::from("/tmp"),
        PathBuf::from("/var/tmp"),
        PathBuf::from("/dev"),
    ];
    for variable in [
        "CARGO_HOME",
        "RUSTUP_HOME",
        "GOPATH",
        "GOCACHE",
        "XDG_CACHE_HOME",
    ] {
        if let Some(value) = std::env::var_os(variable) {
            paths.push(PathBuf::from(value));
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for cache in [".cargo", ".rustup", ".cache", ".npm", "go"] {
            paths.push(home.join(cache));
        }
    }
    paths.retain(|path| path.is_dir());
    paths.sort();
    paths.dedup();
    paths
}

/// What a sandboxed command may connect to.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NetworkAccess {
    /// Anything (`permissions.network.mode: "any"`).
    #[default]
    Any,
    /// Nothing: outgoing TCP is blocked on Linux, all network use on macOS.
    None,
    /// Only Crumb's loopback proxy on this port, which enforces the host
    /// allowlist.
    Proxy(u16),
}

impl NetworkAccess {
    /// Whether anything is restricted.
    #[must_use]
    pub const fn is_restricted(self) -> bool {
        !matches!(self, Self::Any)
    }
}

/// Arguments for `launcher` that run `program args…` inside the sandbox.
#[cfg(test)]
pub(crate) fn wrapped_arguments(
    writable: &[PathBuf],
    hidden: &[PathBuf],
    program: &Path,
    arguments: impl IntoIterator<Item = OsString>,
) -> Vec<OsString> {
    wrapped_arguments_with(writable, hidden, NetworkAccess::Any, program, arguments)
}

/// Like [`wrapped_arguments`]; `network` also limits outgoing connections
/// where the platform can enforce it.
pub(crate) fn wrapped_arguments_with(
    writable: &[PathBuf],
    hidden: &[PathBuf],
    network: NetworkAccess,
    program: &Path,
    arguments: impl IntoIterator<Item = OsString>,
) -> Vec<OsString> {
    let mut wrapped = vec![OsString::from(SANDBOX_EXEC_ARG)];
    match network {
        NetworkAccess::Any => {}
        NetworkAccess::None => wrapped.push(OsString::from(NO_NETWORK_FLAG)),
        NetworkAccess::Proxy(port) => {
            wrapped.push(OsString::from(NETWORK_PROXY_FLAG));
            wrapped.push(OsString::from(port.to_string()));
        }
    }
    for path in writable {
        wrapped.push(OsString::from("--write"));
        wrapped.push(path.clone().into_os_string());
    }
    for path in hidden {
        wrapped.push(OsString::from("--hide"));
        wrapped.push(path.clone().into_os_string());
    }
    wrapped.push(OsString::from("--"));
    wrapped.push(program.as_os_str().to_owned());
    wrapped.extend(arguments);
    wrapped
}

/// Flag of `__sandbox-exec` that blocks outgoing network connections.
const NO_NETWORK_FLAG: &str = "--no-network";

/// Flag of `__sandbox-exec` that allows outgoing connections only to the
/// loopback proxy on the given port.
const NETWORK_PROXY_FLAG: &str = "--network-proxy";

/// Parsed `__sandbox-exec` invocation.
#[derive(Debug, Eq, PartialEq)]
pub struct SandboxExec {
    pub writable: Vec<PathBuf>,
    pub hidden: Vec<PathBuf>,
    /// What the command may connect to.
    pub network: NetworkAccess,
    pub program: OsString,
    pub arguments: Vec<OsString>,
}

/// Parses the arguments after [`SANDBOX_EXEC_ARG`].
///
/// # Errors
///
/// Returns an error for a missing `--` separator or program.
pub fn parse_sandbox_exec(
    arguments: impl IntoIterator<Item = OsString>,
) -> Result<SandboxExec, String> {
    let mut arguments = arguments.into_iter();
    let mut writable = Vec::new();
    let mut hidden = Vec::new();
    let mut network = NetworkAccess::Any;
    loop {
        match arguments.next() {
            Some(flag) if flag == NO_NETWORK_FLAG => network = NetworkAccess::None,
            Some(flag) if flag == NETWORK_PROXY_FLAG => {
                let port = arguments
                    .next()
                    .and_then(|port| port.to_str()?.parse::<u16>().ok())
                    .filter(|port| *port != 0)
                    .ok_or_else(|| "--network-proxy needs a port".to_owned())?;
                network = NetworkAccess::Proxy(port);
            }
            Some(flag) if flag == "--write" => {
                let path = arguments
                    .next()
                    .ok_or_else(|| "--write needs a directory".to_owned())?;
                writable.push(PathBuf::from(path));
            }
            Some(flag) if flag == "--hide" => {
                let path = arguments
                    .next()
                    .ok_or_else(|| "--hide needs a path".to_owned())?;
                hidden.push(PathBuf::from(path));
            }
            Some(separator) if separator == "--" => break,
            Some(other) => return Err(format!("unexpected argument {}", other.to_string_lossy())),
            None => return Err("missing -- before the program".to_owned()),
        }
    }
    let program = arguments
        .next()
        .ok_or_else(|| "missing program to run".to_owned())?;
    Ok(SandboxExec {
        writable,
        hidden,
        network,
        program,
        arguments: arguments.collect(),
    })
}

/// Whether an agent command's network restriction (off, or only the
/// allowlist proxy) is actually enforced. Never report a restriction as
/// enforced unless the operating system is applying it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkEnforcement {
    /// The OS sandbox limits the command's outgoing connections: on Linux,
    /// Landlock (ABI 4, Linux 6.7 or later) limits outgoing TCP; on macOS,
    /// Seatbelt (`sandbox-exec`) limits all network use.
    Enforced,
    /// A restriction was asked for, but this system cannot apply it: the
    /// command can still connect anywhere.
    NotSupported,
    /// The command may use the network; nothing was asked to be blocked.
    NotRequested,
}

impl NetworkEnforcement {
    /// The result where nothing could be enforced.
    #[must_use]
    pub const fn unenforced(network: bool) -> Self {
        if network {
            Self::NotRequested
        } else {
            Self::NotSupported
        }
    }
}

/// What a sandbox restriction enforced.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Restriction {
    /// Whether the file rules (writes and hidden credential paths) are
    /// enforced.
    pub files: bool,
    /// Whether the network rule is enforced.
    pub network: NetworkEnforcement,
}

/// Restricts the calling thread, and every thread or process it starts
/// afterwards, to writing only below `writable` and to reading everything
/// except `hidden`. Returns whether a restriction was enforced (`false` on
/// kernels without Landlock).
///
/// # Errors
///
/// Returns an error when Landlock is available but the ruleset fails.
pub fn restrict_current_thread(writable: &[PathBuf], hidden: &[PathBuf]) -> Result<bool, String> {
    restrict_current_thread_with(writable, hidden, NetworkAccess::Any)
        .map(|restriction| restriction.files)
}

/// The Landlock network rules for `network`: `None` when outgoing TCP is
/// not handled at all, otherwise the only ports a command may connect to
/// (none for [`NetworkAccess::None`], the proxy port for
/// [`NetworkAccess::Proxy`]).
#[must_use]
pub fn landlock_connect_ports(network: NetworkAccess) -> Option<Vec<u16>> {
    match network {
        NetworkAccess::Any => None,
        NetworkAccess::None => Some(Vec::new()),
        NetworkAccess::Proxy(port) => Some(vec![port]),
    }
}

/// Like [`restrict_current_thread`]; `network` also limits outgoing TCP
/// connections. That needs Landlock ABI 4 (Linux 6.7); on older kernels
/// only the file rules are enforced, and the result says so with
/// [`NetworkEnforcement::NotSupported`].
///
/// # Errors
///
/// Returns an error when Landlock is available but the ruleset fails.
#[cfg(target_os = "linux")]
pub fn restrict_current_thread_with(
    writable: &[PathBuf],
    hidden: &[PathBuf],
    network: NetworkAccess,
) -> Result<Restriction, String> {
    use landlock::{
        ABI, Access, AccessFs, AccessNet, NetPort, Ruleset, RulesetAttr, RulesetCreatedAttr,
        path_beneath_rules,
    };

    let abi = ABI::V5;
    let reads = read_grants(Path::new("/"), hidden);
    let ports = landlock_connect_ports(network);
    let status = Ruleset::default()
        .handle_access(AccessFs::from_all(abi))
        .and_then(|ruleset| {
            // Handling a right without granting it denies it everywhere
            // except the ports added below. On kernels older than ABI 4
            // this is dropped (best effort); `landlock_restriction` reports
            // that.
            if ports.is_some() {
                ruleset.handle_access(AccessNet::ConnectTcp)
            } else {
                Ok(ruleset)
            }
        })
        .and_then(landlock::Ruleset::create)
        .and_then(|ruleset| {
            ruleset.add_rules(ports.iter().flatten().map(|port| {
                Ok::<_, landlock::RulesetError>(NetPort::new(*port, AccessNet::ConnectTcp))
            }))
        })
        .and_then(|ruleset| {
            ruleset.add_rules(path_beneath_rules(&reads.full, AccessFs::from_read(abi)))
        })
        .and_then(|ruleset| {
            ruleset.add_rules(path_beneath_rules(&reads.list_only, AccessFs::ReadDir))
        })
        .and_then(|ruleset| {
            ruleset.add_rules(path_beneath_rules(writable, AccessFs::from_all(abi)))
        })
        .and_then(landlock::RulesetCreated::restrict_self)
        .map_err(|error| error.to_string())?;
    Ok(landlock_restriction(
        !network.is_restricted(),
        &status.ruleset,
        status.landlock,
    ))
}

/// The Landlock ABI this kernel offers (`None` without Landlock), probed on
/// a short-lived thread. Network rules need ABI 4. Only used to explain why
/// network rules are unavailable, so ABIs above 5 read as 5.
#[must_use]
pub fn landlock_abi() -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        use landlock::{ABI, AccessFs, Ruleset, RulesetAttr, RulesetCreatedAttr};

        const KNOWN: [(ABI, u32); 5] = [
            (ABI::V5, 5),
            (ABI::V4, 4),
            (ABI::V3, 3),
            (ABI::V2, 2),
            (ABI::V1, 1),
        ];

        std::thread::Builder::new()
            .name("crumb-landlock-probe".to_owned())
            .spawn(|| {
                let status = Ruleset::default()
                    .handle_access(AccessFs::Execute)
                    .and_then(Ruleset::create)
                    .and_then(|ruleset| {
                        ruleset.add_rules(landlock::path_beneath_rules(["/"], AccessFs::Execute))
                    })
                    .and_then(landlock::RulesetCreated::restrict_self)
                    .ok()?;
                match status.landlock {
                    landlock::LandlockStatus::Available { effective_abi, .. } => KNOWN
                        .iter()
                        .find(|(abi, _)| effective_abi >= *abi)
                        .map(|(_, number)| *number),
                    _ => None,
                }
            })
            .ok()
            .and_then(|probe| probe.join().ok())
            .flatten()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// What a Landlock ruleset enforced, from its status and the ABI the running
/// kernel supports. Outgoing TCP rules need ABI 4; the crate drops them on
/// older kernels without an error, so the ABI decides.
#[cfg(target_os = "linux")]
fn landlock_restriction(
    network: bool,
    ruleset: &landlock::RulesetStatus,
    landlock: landlock::LandlockStatus,
) -> Restriction {
    let files = *ruleset != landlock::RulesetStatus::NotEnforced;
    let network_rules = matches!(
        landlock,
        landlock::LandlockStatus::Available { effective_abi, .. }
            if effective_abi >= landlock::ABI::V4
    );
    let network = if network {
        NetworkEnforcement::NotRequested
    } else if files && network_rules {
        NetworkEnforcement::Enforced
    } else {
        NetworkEnforcement::NotSupported
    };
    Restriction { files, network }
}

/// On non-Linux targets, thread-level Landlock confinement is not used.
///
/// # Errors
///
/// Never returns an error on non-Linux targets.
#[cfg(not(target_os = "linux"))]
pub fn restrict_current_thread_with(
    _writable: &[PathBuf],
    _hidden: &[PathBuf],
    network: NetworkAccess,
) -> Result<Restriction, String> {
    Ok(Restriction {
        files: false,
        network: NetworkEnforcement::unenforced(!network.is_restricted()),
    })
}

/// Whether this system can block outgoing network connections for an agent
/// command started through the sandbox with the network off. On Linux,
/// probes Landlock on a short-lived thread (ABI 4, Linux 6.7 or later, is
/// needed); on macOS, `sandbox-exec` must work; elsewhere it is never
/// supported. Never [`NetworkEnforcement::NotRequested`].
#[must_use]
pub fn network_block_support() -> NetworkEnforcement {
    #[cfg(target_os = "macos")]
    {
        if sandbox_available() {
            NetworkEnforcement::Enforced
        } else {
            NetworkEnforcement::NotSupported
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::thread::Builder::new()
            .name("crumb-network-probe".to_owned())
            .spawn(|| {
                restrict_current_thread_with(&[], &[], NetworkAccess::None)
                    .map_or(NetworkEnforcement::NotSupported, |restriction| {
                        restriction.network
                    })
            })
            .ok()
            .and_then(|probe| probe.join().ok())
            .unwrap_or(NetworkEnforcement::NotSupported)
    }
}

fn escape_seatbelt_string(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\0' => {}
            other => escaped.push(other),
        }
    }
    escaped
}

fn expand_seatbelt_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut expanded = Vec::new();
    for path in paths {
        if let Ok(canonical) = std::fs::canonicalize(path)
            && canonical != *path
        {
            expanded.push(canonical);
        }
        expanded.push(path.clone());
    }
    expanded.sort();
    expanded.dedup();
    expanded
}

/// Builds a macOS Seatbelt (SBPL) profile that allows reads everywhere except
/// `hidden`, and denies writes everywhere except `writable`.
#[must_use]
pub fn seatbelt_profile(writable: &[PathBuf], hidden: &[PathBuf]) -> String {
    seatbelt_profile_with(writable, hidden, NetworkAccess::Any)
}

/// Like [`seatbelt_profile`]; `network` also limits network use:
/// [`NetworkAccess::None`] denies all of it, and [`NetworkAccess::Proxy`]
/// denies every outgoing connection except to `localhost` on the proxy
/// port.
#[must_use]
pub fn seatbelt_profile_with(
    writable: &[PathBuf],
    hidden: &[PathBuf],
    network: NetworkAccess,
) -> String {
    use std::fmt::Write as _;

    let mut profile = String::from("(version 1)\n(allow default)\n(deny file-write*)\n");
    match network {
        NetworkAccess::Any => {}
        NetworkAccess::None => profile.push_str("(deny network*)\n"),
        NetworkAccess::Proxy(port) => {
            let _ = writeln!(
                profile,
                "(deny network-outbound)\n(allow network-outbound (remote ip \"localhost:{port}\"))"
            );
        }
    }
    let writable = expand_seatbelt_paths(writable);
    if !writable.is_empty() {
        profile.push_str("(allow file-write*\n");
        for path in writable {
            let escaped = escape_seatbelt_string(&path.to_string_lossy());
            let _ = writeln!(profile, "    (subpath \"{escaped}\")");
        }
        profile.push_str(")\n");
    }
    let hidden = expand_seatbelt_paths(hidden);
    if !hidden.is_empty() {
        profile.push_str("(deny file-read*\n");
        for path in hidden {
            let escaped = escape_seatbelt_string(&path.to_string_lossy());
            let _ = writeln!(profile, "    (subpath \"{escaped}\")");
        }
        profile.push_str(")\n");
    }
    profile
}

/// Whether this system can enforce the agent command sandbox. On Linux, probes
/// Landlock on a short-lived thread; on macOS, probes `/usr/bin/sandbox-exec`.
#[must_use]
pub fn sandbox_available() -> bool {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new(SEATBELT_EXEC)
            .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::thread::Builder::new()
            .name("crumb-sandbox-probe".to_owned())
            .spawn(|| restrict_current_thread(&[], &[]).unwrap_or(false))
            .ok()
            .and_then(|probe| probe.join().ok())
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapped_arguments_round_trip_through_the_parser() {
        let writable = vec![PathBuf::from("/work"), PathBuf::from("/tmp")];
        let hidden = vec![PathBuf::from("/home/me/.ssh")];
        let wrapped = wrapped_arguments(
            &writable,
            &hidden,
            Path::new("/bin/sh"),
            [OsString::from("-c"), OsString::from("echo --write -- x")],
        );
        assert_eq!(wrapped[0], SANDBOX_EXEC_ARG);

        let parsed = parse_sandbox_exec(wrapped.into_iter().skip(1)).expect("parses");
        assert_eq!(parsed.writable, writable);
        assert_eq!(parsed.hidden, hidden);
        assert_eq!(parsed.program, "/bin/sh");
        assert_eq!(parsed.arguments, ["-c", "echo --write -- x"]);
    }

    #[test]
    fn the_network_flag_round_trips_and_defaults_to_allowed() {
        for network in [NetworkAccess::None, NetworkAccess::Proxy(41_234)] {
            let wrapped = wrapped_arguments_with(
                &[PathBuf::from("/work")],
                &[],
                network,
                Path::new("/bin/sh"),
                [OsString::from("-c"), OsString::from("true")],
            );
            let parsed = parse_sandbox_exec(wrapped.into_iter().skip(1)).expect("parses");
            assert_eq!(parsed.network, network);
            assert_eq!(parsed.writable, [PathBuf::from("/work")]);
            assert_eq!(parsed.arguments, ["-c", "true"]);
        }
        let online = wrapped_arguments(&[], &[], Path::new("/bin/sh"), []);
        assert_eq!(
            parse_sandbox_exec(online.into_iter().skip(1))
                .expect("parses")
                .network,
            NetworkAccess::Any
        );
        for port in ["0", "70000", "x"] {
            let arguments = [NETWORK_PROXY_FLAG, port, "--", "sh"].map(OsString::from);
            assert!(parse_sandbox_exec(arguments).is_err(), "port {port}");
        }
        assert!(parse_sandbox_exec([OsString::from(NETWORK_PROXY_FLAG)]).is_err());
    }

    #[test]
    fn seatbelt_profiles_follow_the_network_access() {
        assert!(!seatbelt_profile(&[], &[]).contains("network"));
        assert!(seatbelt_profile_with(&[], &[], NetworkAccess::None).contains("(deny network*)\n"));
        let proxied = seatbelt_profile_with(&[], &[], NetworkAccess::Proxy(41_234));
        assert!(proxied.contains(
            "(deny network-outbound)\n(allow network-outbound (remote ip \"localhost:41234\"))\n"
        ));
        assert!(!proxied.contains("(deny network*)"));
    }

    #[test]
    fn landlock_rules_allow_only_the_proxy_port() {
        assert_eq!(landlock_connect_ports(NetworkAccess::Any), None);
        assert_eq!(
            landlock_connect_ports(NetworkAccess::None),
            Some(Vec::new())
        );
        assert_eq!(
            landlock_connect_ports(NetworkAccess::Proxy(41_234)),
            Some(vec![41_234])
        );
    }

    /// Needs Landlock ABI 4 (Linux 6.7); skipped with a message otherwise.
    #[cfg(target_os = "linux")]
    #[test]
    fn restricted_threads_can_connect_only_to_the_proxy_port() {
        use std::net::{TcpListener, TcpStream};

        if landlock_abi().is_none_or(|abi| abi < 4) {
            eprintln!("skipped: Landlock ABI 4 is not available on this kernel");
            return;
        }
        let proxy = TcpListener::bind("127.0.0.1:0").expect("proxy listener");
        let other = TcpListener::bind("127.0.0.1:0").expect("other listener");
        let proxy_port = proxy.local_addr().expect("address").port();
        let other_address = other.local_addr().expect("address");
        let (restriction, to_proxy, to_other) = std::thread::spawn(move || {
            let restriction =
                restrict_current_thread_with(&[], &[], NetworkAccess::Proxy(proxy_port))
                    .expect("ruleset");
            let to_proxy = TcpStream::connect(("127.0.0.1", proxy_port)).is_ok();
            let to_other = TcpStream::connect(other_address).map_err(|error| error.kind());
            (restriction, to_proxy, to_other)
        })
        .join()
        .expect("thread");
        assert_eq!(restriction.network, NetworkEnforcement::Enforced);
        assert!(to_proxy, "the proxy port stays reachable");
        assert_eq!(
            to_other.expect_err("a direct connection is refused"),
            std::io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn malformed_invocations_are_rejected() {
        assert!(parse_sandbox_exec([OsString::from("--write")]).is_err());
        assert!(parse_sandbox_exec([OsString::from("--hide")]).is_err());
        assert!(parse_sandbox_exec([OsString::from("sh")]).is_err());
        assert!(parse_sandbox_exec([OsString::from("--")]).is_err());
    }

    #[test]
    fn writable_paths_include_the_workspace_and_temp() {
        let workspace = tempfile::tempdir().expect("workspace");
        let paths = writable_paths(workspace.path());
        assert!(paths.contains(&workspace.path().to_path_buf()));
        assert!(paths.iter().all(|path| path.is_dir()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn restricted_threads_can_only_write_to_allowed_paths() {
        let workspace = tempfile::tempdir().expect("workspace");
        let outside = tempfile::tempdir().expect("outside");
        let allowed = workspace.path().to_path_buf();
        let blocked = outside.path().join("file");
        // Landlock applies to the calling thread, so other tests are untouched.
        let result = std::thread::spawn(move || {
            let enforced =
                restrict_current_thread(std::slice::from_ref(&allowed), &[]).expect("ruleset");
            let inside = std::fs::write(allowed.join("file"), "ok").is_ok();
            let elsewhere = std::fs::write(&blocked, "no").is_ok();
            let readable = std::fs::read_dir("/").is_ok();
            (enforced, inside, elsewhere, readable)
        })
        .join()
        .expect("thread");
        let (enforced, inside, elsewhere, readable) = result;
        if !enforced {
            // Kernel without Landlock: nothing to check.
            return;
        }
        assert!(inside, "the workspace stays writable");
        assert!(!elsewhere, "writes elsewhere are blocked");
        assert!(readable, "reading stays allowed");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn network_enforcement_follows_the_landlock_abi() {
        use landlock::{ABI, LandlockStatus, RulesetStatus};

        let available = |abi| LandlockStatus::Available {
            effective_abi: abi,
            kernel_abi: None,
        };
        let enforced =
            |network, ruleset, landlock| landlock_restriction(network, &ruleset, landlock).network;
        // Network asked off on a 6.7+ kernel: blocked.
        assert_eq!(
            enforced(false, RulesetStatus::FullyEnforced, available(ABI::V5)),
            NetworkEnforcement::Enforced
        );
        assert_eq!(
            enforced(false, RulesetStatus::PartiallyEnforced, available(ABI::V4)),
            NetworkEnforcement::Enforced
        );
        // Older kernels apply the file rules only.
        let old =
            landlock_restriction(false, &RulesetStatus::PartiallyEnforced, available(ABI::V3));
        assert_eq!(
            old,
            Restriction {
                files: true,
                network: NetworkEnforcement::NotSupported
            }
        );
        // No Landlock at all.
        assert_eq!(
            landlock_restriction(
                false,
                &RulesetStatus::NotEnforced,
                LandlockStatus::NotImplemented
            ),
            Restriction {
                files: false,
                network: NetworkEnforcement::NotSupported
            }
        );
        assert_eq!(
            enforced(
                false,
                RulesetStatus::NotEnforced,
                LandlockStatus::NotEnabled
            ),
            NetworkEnforcement::NotSupported
        );
        // Network on: nothing to enforce, whatever the kernel.
        assert_eq!(
            enforced(true, RulesetStatus::FullyEnforced, available(ABI::V5)),
            NetworkEnforcement::NotRequested
        );
        assert_eq!(
            enforced(
                true,
                RulesetStatus::NotEnforced,
                LandlockStatus::NotImplemented
            ),
            NetworkEnforcement::NotRequested
        );
    }

    #[test]
    fn the_network_probe_never_says_not_requested() {
        assert_ne!(network_block_support(), NetworkEnforcement::NotRequested);
        assert_eq!(
            NetworkEnforcement::unenforced(false),
            NetworkEnforcement::NotSupported
        );
        assert_eq!(
            NetworkEnforcement::unenforced(true),
            NetworkEnforcement::NotRequested
        );
    }

    /// A home folder with a key folder, a token file, a config folder holding
    /// one hidden and one ordinary entry, and a link into the key folder.
    fn fake_home() -> (tempfile::TempDir, PathBuf, Vec<PathBuf>) {
        let directory = tempfile::tempdir().expect("home");
        let home = directory.path().canonicalize().expect("canonical home");
        std::fs::create_dir_all(home.join(".ssh")).expect("ssh");
        std::fs::write(home.join(".ssh/id_ed25519"), "key").expect("key");
        std::fs::write(home.join(".netrc"), "machine x").expect("netrc");
        std::fs::create_dir_all(home.join(".config/gh")).expect("gh");
        std::fs::write(home.join(".config/gh/hosts.yml"), "token").expect("hosts");
        std::fs::create_dir_all(home.join(".config/git")).expect("git");
        std::fs::write(home.join(".config/git/config"), "[user]").expect("git config");
        std::fs::write(home.join(".bashrc"), "# shell").expect("bashrc");
        std::fs::create_dir_all(home.join("project")).expect("project");
        #[cfg(unix)]
        std::os::unix::fs::symlink(home.join(".ssh"), home.join("keys")).expect("link");
        let hidden = vec![
            home.join(".ssh"),
            home.join(".netrc"),
            home.join(".config/gh"),
        ];
        (directory, home, hidden)
    }

    #[test]
    fn read_grants_leave_out_hidden_paths_and_links_to_them() {
        let (_directory, home, hidden) = fake_home();
        let grants = read_grants(&home, &hidden);
        assert_eq!(grants.list_only, vec![home.clone(), home.join(".config")]);
        for granted in [
            home.join(".bashrc"),
            home.join("project"),
            home.join(".config/git"),
        ] {
            assert!(
                grants.full.contains(&granted),
                "{} is granted",
                granted.display()
            );
        }
        for path in &grants.full {
            let target = path.canonicalize().expect("granted paths resolve");
            assert!(
                !hidden.iter().any(|hidden| target.starts_with(hidden)),
                "{} must not be granted",
                path.display()
            );
        }
        assert!(!grants.full.contains(&home.join("keys")));
    }

    #[test]
    fn read_grants_are_whole_when_nothing_is_hidden_below() {
        let (_directory, home, hidden) = fake_home();
        let project = home.join("project");
        assert_eq!(
            read_grants(&project, &hidden),
            ReadGrants {
                full: vec![project],
                list_only: Vec::new(),
            }
        );
        assert_eq!(
            read_grants(&home.join(".ssh"), &hidden),
            ReadGrants::default()
        );
        // Missing hidden paths change nothing.
        assert_eq!(
            read_grants(&home, &[home.join(".aws")]).full,
            vec![home.clone()]
        );
    }

    #[test]
    fn hidden_paths_are_absolute_and_exist() {
        for path in hidden_paths() {
            assert!(path.is_absolute());
            assert!(path.symlink_metadata().is_ok());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn restricted_threads_cannot_read_hidden_paths() {
        let (_directory, home, hidden) = fake_home();
        let workspace = tempfile::tempdir().expect("workspace");
        let writable = vec![workspace.path().to_path_buf()];
        let result = std::thread::spawn(move || {
            let enforced = restrict_current_thread(&writable, &hidden).expect("ruleset");
            let read = |path: &str| std::fs::read(home.join(path)).is_ok();
            (
                enforced,
                read(".ssh/id_ed25519"),
                read("keys/id_ed25519"),
                read(".netrc"),
                read(".config/gh/hosts.yml"),
                read(".bashrc"),
                read(".config/git/config"),
                std::fs::read_dir(&home).is_ok(),
                std::fs::read("/etc/hostname").is_ok() || std::fs::read_dir("/usr").is_ok(),
            )
        })
        .join()
        .expect("thread");
        let (enforced, key, linked_key, netrc, gh, bashrc, git, home_listing, system) = result;
        if !enforced {
            return;
        }
        assert!(
            !key && !linked_key && !netrc && !gh,
            "credentials are hidden"
        );
        assert!(bashrc && git, "other home files stay readable");
        assert!(home_listing, "home can still be listed");
        assert!(system, "the rest of the system stays readable");
    }

    #[test]
    fn seatbelt_profile_escapes_paths_and_includes_writable_and_hidden() {
        let writable = vec![PathBuf::from(r#"/tmp/work "quoted"\dir"#)];
        let hidden = vec![PathBuf::from("/Users/me/.ssh")];
        let profile = seatbelt_profile(&writable, &hidden);
        assert!(profile.starts_with("(version 1)\n(allow default)\n(deny file-write*)\n"));
        assert!(profile.contains(r#"(subpath "/tmp/work \"quoted\"\\dir")"#));
        assert!(profile.contains("(deny file-read*"));
        assert!(profile.contains(r#"(subpath "/Users/me/.ssh")"#));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn seatbelt_confines_writes_to_workspace_and_hides_credentials() {
        if !sandbox_available() {
            return;
        }
        let workspace = tempfile::tempdir().expect("workspace");
        let outside = tempfile::tempdir().expect("outside");
        let secret_dir = tempfile::tempdir().expect("secret");
        let secret_file = secret_dir.path().join("id_ed25519");
        std::fs::write(&secret_file, "secret-key").expect("write secret");

        let writable = vec![workspace.path().to_path_buf(), PathBuf::from("/dev")];
        let hidden = vec![secret_dir.path().to_path_buf()];
        let profile = seatbelt_profile(&writable, &hidden);

        let inside_file = workspace.path().join("ok.txt");
        let outside_file = outside.path().join("blocked.txt");

        let inside_status = std::process::Command::new(SEATBELT_EXEC)
            .args(["-p", &profile, "/bin/sh", "-c"])
            .arg(format!("echo ok > \"{}\"", inside_file.display()))
            .status()
            .expect("run inside write");
        assert!(inside_status.success(), "workspace write should succeed");
        assert_eq!(
            std::fs::read_to_string(&inside_file).expect("read written file"),
            "ok\n"
        );

        let outside_status = std::process::Command::new(SEATBELT_EXEC)
            .args(["-p", &profile, "/bin/sh", "-c"])
            .arg(format!("echo no > \"{}\"", outside_file.display()))
            .stderr(std::process::Stdio::null())
            .status()
            .expect("run outside write");
        assert!(!outside_status.success(), "outside write should fail");
        assert!(!outside_file.exists());

        let secret_status = std::process::Command::new(SEATBELT_EXEC)
            .args(["-p", &profile, "/bin/cat"])
            .arg(&secret_file)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .expect("run hidden read");
        assert!(
            !secret_status.success(),
            "hidden credential read should fail"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn seatbelt_allows_git_and_cargo_in_workspace() {
        if !sandbox_available() {
            return;
        }
        let workspace = tempfile::tempdir().expect("workspace");
        let writable = writable_paths(workspace.path());
        let profile = seatbelt_profile(&writable, &[]);
        let status = std::process::Command::new(SEATBELT_EXEC)
            .args([
                "-p",
                &profile,
                "/bin/sh",
                "-c",
                "git --version >/dev/null && cargo --version >/dev/null",
            ])
            .current_dir(workspace.path())
            .status()
            .expect("run toolchain check");
        assert!(status.success(), "git and cargo should work under seatbelt");
    }
}
