//! Runs one inbound turn with the owner's Crumb and read-only tools.
//!
//! The real runner reuses the path `crumb exec` and scheduled jobs take:
//! an [`AgentRuntime`] running `run_local_job` with the owner's
//! configuration, on the inbound worker thread so the interactive shell
//! never waits for it. Each Discord channel gets its own runtime and session,
//! labelled `discord: #channel`, so these turns show up in `/sessions`
//! without mixing into the terminal conversation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use crumb_agent::{
    AgentConfig, AgentMode, CancellationToken, HarnessConfig, RiskClass, ToolDescriptor, ToolHost,
    ToolTransport, set_session_label,
};

use crate::agent_runtime::AgentRuntime;

/// Channel sessions kept warm at once; the least recently created goes first.
const MAX_CHANNEL_SESSIONS: usize = 32;

/// Which tools an inbound turn may use. There is one policy on purpose:
/// nothing from Discord can widen it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolPolicy {
    /// Discord read tools, web reads and connector (MCP) reads. No file
    /// access, no shell, no writes, no helpers, no posting.
    DiscordReadOnly,
}

impl ToolPolicy {
    /// Whether the policy keeps a tool.
    #[must_use]
    pub fn allows(self, tool: &ToolDescriptor) -> bool {
        let Self::DiscordReadOnly = self;
        match tool.name.as_str() {
            "web_fetch" | "web_search" | "current_time" => true,
            name if name.starts_with("discord_") => tool.risk == RiskClass::ReadOnly,
            _ => {
                matches!(tool.transport, ToolTransport::Mcp { .. })
                    && tool.risk == RiskClass::ReadOnly
            }
        }
    }

    /// `host` narrowed to the tools the policy keeps.
    #[must_use]
    pub fn restrict(self, host: &ToolHost) -> ToolHost {
        let dropped: Vec<&str> = host
            .tools()
            .filter(|tool| !self.allows(tool))
            .map(|tool| tool.name.as_str())
            .collect();
        host.without(&dropped)
    }
}

/// One turn to run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TurnRequest {
    /// Groups turns into one session: the Discord channel id.
    pub session_key: String,
    /// Shown in `/sessions`, such as `discord: #general`.
    pub session_label: String,
    /// The fenced prompt.
    pub prompt: String,
    pub tools: ToolPolicy,
}

/// Runs a turn and returns the model's reply text.
pub trait TurnRunner {
    /// # Errors
    ///
    /// Returns an error when the turn fails; nothing is posted then.
    fn run(&mut self, request: &TurnRequest) -> Result<String>;
}

/// The real runner: the owner's Crumb through [`AgentRuntime`].
pub struct CrumbAgentTurns {
    workspace: PathBuf,
    config: AgentConfig,
    sessions: BTreeMap<String, (u64, AgentRuntime)>,
    created: u64,
}

impl CrumbAgentTurns {
    /// Loads the owner's agent configuration for `workspace`. Inbound turns
    /// always use the native harness, whose tools Crumb controls, in auto
    /// mode: the tool set is already read-only, and network reads still
    /// follow the owner's approval settings.
    ///
    /// # Errors
    ///
    /// Returns an error when the workspace or configuration is unusable.
    pub fn new(workspace: &Path) -> Result<Self> {
        let workspace = std::fs::canonicalize(workspace)
            .with_context(|| format!("workspace `{}` is unavailable", workspace.display()))?;
        let mut config = crate::read_agent_config(&workspace)?;
        config.harness = Some(HarnessConfig::Native);
        config.mode = AgentMode::Auto;
        Ok(Self {
            workspace,
            config,
            sessions: BTreeMap::new(),
            created: 0,
        })
    }

    fn runtime_for(&mut self, request: &TurnRequest) -> Result<&mut AgentRuntime> {
        if !self.sessions.contains_key(&request.session_key) {
            if self.sessions.len() >= MAX_CHANNEL_SESSIONS
                && let Some(oldest) = self
                    .sessions
                    .iter()
                    .min_by_key(|(_, (created, _))| *created)
                    .map(|(key, _)| key.clone())
            {
                self.sessions.remove(&oldest);
            }
            let policy = request.tools;
            let mut runtime = AgentRuntime::new()?
                .with_tool_filter(Arc::new(move |host: &ToolHost| policy.restrict(host)));
            let session = runtime.prepare_local_job(self.config.mode, &self.workspace)?;
            // A label is a convenience: a failure leaves the session unnamed.
            let _ = set_session_label(
                &crate::agent_runtime::session_root(&self.workspace),
                session.as_str(),
                &request.session_label,
            );
            self.created += 1;
            self.sessions
                .insert(request.session_key.clone(), (self.created, runtime));
        }
        self.sessions
            .get_mut(&request.session_key)
            .map(|(_, runtime)| runtime)
            .context("inbound session is unavailable")
    }
}

impl TurnRunner for CrumbAgentTurns {
    fn run(&mut self, request: &TurnRequest) -> Result<String> {
        let config = self.config.clone();
        let workspace = self.workspace.clone();
        let runtime = self.runtime_for(request)?;
        let cancellation = CancellationToken::default();
        let result = runtime.run_local_job(&request.prompt, &config, &workspace, &cancellation)?;
        Ok(crumb_ui::visible_agent_text(&result.final_response))
    }
}

#[cfg(test)]
mod tests {
    use crumb_agent::{ToolHandler, ToolOutput};
    use serde_json::{Value, json};

    use super::*;

    struct Noop;

    impl ToolHandler for Noop {
        fn call(
            &self,
            _arguments: &Value,
            _cancellation: &CancellationToken,
        ) -> Result<ToolOutput> {
            Ok(ToolOutput::text("ok"))
        }
    }

    fn register(host: &mut ToolHost, name: &str, risk: RiskClass, transport: ToolTransport) {
        host.register(
            ToolDescriptor {
                name: name.to_owned(),
                description: name.to_owned(),
                input_schema: json!({"type": "object"}),
                risk,
                transport,
            },
            Arc::new(Noop),
        )
        .expect("registers");
    }

    #[test]
    fn read_only_policy_keeps_discord_web_and_connector_reads() {
        let mcp = || ToolTransport::Mcp {
            server_id: "gmail".to_owned(),
        };
        let mut host = ToolHost::default();
        for (name, risk) in [
            ("read_file", RiskClass::ReadOnly),
            ("list_directory", RiskClass::ReadOnly),
            ("write_file", RiskClass::WriteWorkspace),
            ("run_command", RiskClass::ProcessExecution),
            ("spawn_agents", RiskClass::ReadOnly),
            ("update_tasks", RiskClass::ReadOnly),
            ("ask_user", RiskClass::ReadOnly),
            ("web_fetch", RiskClass::NetworkAccess),
            ("current_time", RiskClass::ReadOnly),
            ("discord_read_channel", RiskClass::ReadOnly),
            ("discord_search", RiskClass::ReadOnly),
            ("discord_post", RiskClass::OutwardWrite),
            ("a2a_send", RiskClass::PeerCommunication),
        ] {
            register(&mut host, name, risk, ToolTransport::Native);
        }
        register(&mut host, "gmail_search", RiskClass::ReadOnly, mcp());
        register(&mut host, "gmail_send", RiskClass::OutwardWrite, mcp());
        register(&mut host, "fs_write", RiskClass::WriteWorkspace, mcp());

        let restricted = ToolPolicy::DiscordReadOnly.restrict(&host);
        let kept: Vec<&str> = restricted.tools().map(|tool| tool.name.as_str()).collect();
        assert_eq!(
            kept,
            [
                "current_time",
                "discord_read_channel",
                "discord_search",
                "gmail_search",
                "web_fetch"
            ]
        );
        for tool in restricted.tools() {
            assert!(!matches!(
                tool.risk,
                RiskClass::WriteWorkspace
                    | RiskClass::ProcessExecution
                    | RiskClass::OutwardWrite
                    | RiskClass::Destructive
                    | RiskClass::SystemMutation
            ));
        }
    }
}
