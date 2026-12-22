//! Inbound Discord turns (#572, milestone 3).
//!
//! A mention of the bot, a DM, `/ask` or `/summarize` from the owner or an
//! allowlisted member becomes a Crumb turn with read-only tools. The reply
//! is a draft the owner approves, edits or rejects with buttons in a DM (or
//! from the terminal with `/discord drafts|approve|reject`), unless the owner
//! switched auto-posting on for that channel.
//!
//! This module depends on the Gateway client and the Discord tools only
//! through the small traits in [`ports`], so it can be wired to them in a
//! few lines and tested without a network.
//!
//! Approving drafts from VS Code is not part of this milestone. The ACP
//! client can later list and act on the same [`drafts::DraftStore`] through
//! [`terminal::discord_subcommand`].

pub mod access;
pub mod allowlist;
pub mod app_commands;
mod buttons;
mod delivery;
pub mod drafts;
pub mod events;
pub mod fencing;
pub mod ports;
pub mod runner;
pub mod terminal;

use std::sync::mpsc::{TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;

use anyhow::{Context, Result};
use serde_json::json;

use access::{Caller, addresses_bot, classify, strip_bot_mention};
use allowlist::{InboundConfig, InboundConfigSource};
use app_commands::{SlashCommand, parse_command};
use drafts::{Draft, DraftStore, channel_post, content_hash};
use events::{
    Author, InboundEvent, InboundMessage, Interaction, InteractionHandle, InteractionKind,
};
use fencing::TurnTask;
use ports::{
    Clock, ContextReader, DraftChannel, InboundSource, PostAudit, PostRecord, SentMessage,
};
use runner::TurnRunner;

/// Turns waiting for the worker; further triggers get a "busy" answer.
const MAX_QUEUED_TURNS: usize = 8;

/// Interaction callback types used here.
pub(crate) mod callback {
    /// Reply now.
    pub const MESSAGE: u8 = 4;
    /// "Thinking…" now, the reply later.
    pub const DEFERRED_MESSAGE: u8 = 5;
    /// Acknowledge a button or modal; edit its message later.
    pub const DEFERRED_UPDATE: u8 = 6;
    /// Replace the button's message now.
    pub const UPDATE_MESSAGE: u8 = 7;
    /// Open a modal.
    pub const MODAL: u8 = 9;
    /// Message flag: only the invoker sees it.
    pub const EPHEMERAL: u64 = 1 << 6;
}

/// Who the bot is and who owns it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BotIdentity {
    pub bot_user_id: String,
    pub application_id: String,
    /// From `GET /applications/@me`; `owner_id` in the config overrides it.
    pub owner: String,
}

/// What the service is built from.
pub struct InboundParts {
    pub channel: Arc<dyn DraftChannel>,
    pub reader: Arc<dyn ContextReader>,
    pub config: Arc<dyn InboundConfigSource>,
    pub audit: Arc<dyn PostAudit>,
    pub clock: Arc<dyn Clock>,
    pub store: DraftStore,
}

/// Why a turn runs and where its answer goes.
#[derive(Clone, Debug)]
pub enum Origin {
    /// A mention or DM; the answer replies to this message.
    Message { message_id: String },
    /// `/ask` or `/summarize`, already acknowledged with an ephemeral defer.
    Slash { interaction: InteractionHandle },
}

/// One accepted trigger, waiting for its turn.
#[derive(Clone, Debug)]
pub struct TurnJob {
    pub guild_id: Option<String>,
    pub channel_id: String,
    pub asker: Author,
    pub caller: Caller,
    pub task: TurnTask,
    pub origin: Origin,
}

/// Inbound turns for one bot.
pub struct InboundService {
    channel: Arc<dyn DraftChannel>,
    reader: Arc<dyn ContextReader>,
    config: Arc<dyn InboundConfigSource>,
    audit: Arc<dyn PostAudit>,
    clock: Arc<dyn Clock>,
    store: DraftStore,
    identity: Mutex<BotIdentity>,
}

impl InboundService {
    #[must_use]
    pub fn new(parts: InboundParts, identity: BotIdentity) -> Self {
        Self {
            channel: parts.channel,
            reader: parts.reader,
            config: parts.config,
            audit: parts.audit,
            clock: parts.clock,
            store: parts.store,
            identity: Mutex::new(identity),
        }
    }

    fn identity(&self) -> BotIdentity {
        self.identity
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The config, or an empty allowlist (owner only) when it is unreadable.
    fn load_config(&self) -> InboundConfig {
        self.config.load().unwrap_or_default()
    }

    /// The effective owner: the config override, else the discovered owner.
    fn owner_id(&self, config: &InboundConfig) -> String {
        config
            .owner_id
            .clone()
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| self.identity().owner)
    }

    /// Handles one event on the Gateway thread. Interactions are
    /// acknowledged here, within Discord's 3 seconds; a returned job is the
    /// slow part, for the turn worker.
    pub fn handle_event(&self, event: InboundEvent) -> Option<TurnJob> {
        match event {
            InboundEvent::Ready {
                bot_user_id,
                application_id,
            } => {
                let mut identity = self
                    .identity
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                identity.bot_user_id = bot_user_id;
                identity.application_id = application_id;
                None
            }
            InboundEvent::Message(message) => self.on_message(message),
            InboundEvent::Interaction(interaction) => match &interaction.kind {
                InteractionKind::Command { name, options } => {
                    self.on_command(&interaction, name, options)
                }
                InteractionKind::Button { .. } | InteractionKind::ModalSubmit { .. } => {
                    self.on_draft_interaction(&interaction);
                    None
                }
                InteractionKind::Other => None,
            },
        }
    }

    fn on_message(&self, message: InboundMessage) -> Option<TurnJob> {
        let bot = self.identity().bot_user_id;
        if !addresses_bot(&message, &bot) {
            return None;
        }
        let config = self.load_config();
        let owner = self.owner_id(&config);
        let caller = classify(
            &config,
            &owner,
            &bot,
            &message.author,
            message.guild_id.as_deref(),
        );
        let request = strip_bot_mention(&message.content, &bot);
        if !caller.is_allowed() || request.is_empty() {
            return None;
        }
        Some(TurnJob {
            guild_id: message.guild_id,
            channel_id: message.channel_id,
            asker: message.author,
            caller,
            task: TurnTask::Answer { request },
            origin: Origin::Message {
                message_id: message.id,
            },
        })
    }

    fn on_command(
        &self,
        interaction: &Interaction,
        name: &str,
        options: &[(String, String)],
    ) -> Option<TurnJob> {
        let config = self.load_config();
        let owner = self.owner_id(&config);
        let bot = self.identity().bot_user_id;
        let guild = interaction.guild_id.as_deref();
        let caller = classify(&config, &owner, &bot, &interaction.user, guild);
        if caller == Caller::Automated {
            return None;
        }
        if !caller.is_allowed() {
            self.reply_ephemeral(
                &interaction.handle,
                "Only the bot owner and people they allow can use Crumb here.",
            );
            return None;
        }
        let command = match parse_command(name, options) {
            Ok(Some(command)) => command,
            Ok(None) => return None,
            Err(message) => {
                self.reply_ephemeral(&interaction.handle, &message);
                return None;
            }
        };
        let channel_id = interaction.channel_id.clone()?;
        let defer = json!({
            "type": callback::DEFERRED_MESSAGE,
            "data": {"flags": callback::EPHEMERAL}
        });
        self.channel
            .respond_to_interaction(&interaction.handle, &defer)
            .ok()?;
        let task = match command {
            SlashCommand::Ask { question } => TurnTask::Answer { request: question },
            SlashCommand::Summarize { since_minutes } => TurnTask::Summarize { since_minutes },
        };
        Some(TurnJob {
            guild_id: interaction.guild_id.clone(),
            channel_id,
            asker: interaction.user.clone(),
            caller,
            task,
            origin: Origin::Slash {
                interaction: interaction.handle.clone(),
            },
        })
    }

    /// Answers an interaction at once with a message only the presser sees.
    fn reply_ephemeral(&self, interaction: &InteractionHandle, text: &str) {
        let response = json!({
            "type": callback::MESSAGE,
            "data": {
                "content": text,
                "flags": callback::EPHEMERAL,
                "allowed_mentions": {"parse": []}
            }
        });
        let _ = self.channel.respond_to_interaction(interaction, &response);
    }

    /// Tells a slash-command invoker the queue is full; mentions are dropped.
    fn report_busy(&self, job: &TurnJob) {
        if let Origin::Slash { interaction } = &job.origin {
            let _ = self.channel.edit_original_response(
                interaction,
                &json!({"content": "Crumb is busy with other questions. Try again in a minute."}),
            );
        }
    }

    /// Pending drafts, for the terminal.
    #[must_use]
    pub fn store(&self) -> &DraftStore {
        &self.store
    }
}

/// Where a reply goes.
pub struct PostTarget<'a> {
    pub guild_id: Option<&'a str>,
    pub channel_id: &'a str,
    /// The message to reply to, if any.
    pub reply_to: Option<&'a str>,
}

impl Draft {
    /// Where this draft is posted once approved.
    #[must_use]
    pub fn target(&self) -> PostTarget<'_> {
        PostTarget {
            guild_id: self.guild_id.as_deref(),
            channel_id: &self.channel_id,
            reply_to: self.reply_to.as_deref(),
        }
    }
}

/// Posts `text` to `target` and writes the audit record (ids and a hash).
/// The text is cleaned and capped; mentions never ping.
///
/// # Errors
///
/// Returns an error when Discord refuses the post.
pub fn post_reply(
    channel: &dyn DraftChannel,
    audit: &dyn PostAudit,
    target: &PostTarget<'_>,
    text: &str,
    rule: &'static str,
    now: u64,
) -> Result<SentMessage> {
    let body = channel_post(text, target.reply_to);
    let sent = channel.post_message(target.channel_id, &body)?;
    audit.record_post(&PostRecord {
        guild_id: target.guild_id.map(str::to_owned),
        channel_id: target.channel_id.to_owned(),
        message_id: Some(sent.message_id.clone()),
        rule,
        content_sha256: content_hash(body["content"].as_str().unwrap_or_default()),
        at_unix: now,
    });
    Ok(sent)
}

/// Runs the service until `source` ends: events are handled on the calling
/// thread and turns on one worker thread, so a slow turn never delays an
/// acknowledgement. The interactive shell runs this inside its background
/// job; `crumb discord serve` runs it in the foreground.
///
/// # Errors
///
/// Returns an error when the turn worker cannot start.
pub fn serve(
    service: &Arc<InboundService>,
    source: &mut dyn InboundSource,
    runner: impl TurnRunner + Send + 'static,
) -> Result<()> {
    let (jobs, queue) = sync_channel::<TurnJob>(MAX_QUEUED_TURNS);
    let worker_service = Arc::clone(service);
    let worker = thread::Builder::new()
        .name("crumb-discord-turns".to_owned())
        .spawn(move || {
            let mut runner = runner;
            for job in queue {
                worker_service.complete_turn(&job, &mut runner);
            }
        })
        .context("failed to start the Discord turn worker")?;
    while let Some(event) = source.next_event() {
        if let Some(job) = service.handle_event(event)
            && let Err(TrySendError::Full(job) | TrySendError::Disconnected(job)) =
                jobs.try_send(job)
        {
            service.report_busy(&job);
        }
    }
    drop(jobs);
    let _ = worker.join();
    Ok(())
}

#[cfg(test)]
mod tests;
