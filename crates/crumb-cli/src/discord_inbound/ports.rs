//! The small surfaces inbound turns need from the rest of the Discord work.
//!
//! Milestone 1 (the Gateway and REST client) provides [`InboundSource`],
//! [`DraftChannel`] and [`CommandRegistry`]; milestone 2 (the tools) provides
//! [`ContextReader`] through its read API and [`PostAudit`] through its audit
//! log. Tests use fakes, so nothing here touches the network.

use std::sync::mpsc::Receiver;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::events::{InboundEvent, InteractionHandle};

/// Yields decoded Gateway events until the connection is closed for good.
pub trait InboundSource {
    /// Blocks for the next event. `None` ends the service.
    fn next_event(&mut self) -> Option<InboundEvent>;
}

/// The Gateway task can hand events over a channel; this is the whole adapter.
impl InboundSource for Receiver<InboundEvent> {
    fn next_event(&mut self) -> Option<InboundEvent> {
        self.recv().ok()
    }
}

/// Where a message was sent.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SentMessage {
    pub channel_id: String,
    pub message_id: String,
}

/// Discord REST calls that post or answer, with the bot token held by the
/// implementation. Payloads are complete Discord JSON bodies built here, so
/// rules such as `allowed_mentions` are tested in this module.
pub trait DraftChannel: Send + Sync {
    /// Opens (or reuses) the DM channel with `user_id` and posts `message`.
    ///
    /// # Errors
    ///
    /// Returns an error when Discord refuses or cannot be reached.
    fn send_direct_message(&self, user_id: &str, message: &Value) -> Result<SentMessage>;

    /// `POST /channels/{channel_id}/messages`.
    ///
    /// # Errors
    ///
    /// Returns an error when Discord refuses or cannot be reached.
    fn post_message(&self, channel_id: &str, message: &Value) -> Result<SentMessage>;

    /// `PATCH /channels/{channel_id}/messages/{message_id}`.
    ///
    /// # Errors
    ///
    /// Returns an error when Discord refuses or cannot be reached.
    fn edit_message(&self, message: &SentMessage, body: &Value) -> Result<()>;

    /// `POST /interactions/{id}/{token}/callback`: the acknowledgement, which
    /// Discord needs within 3 seconds.
    ///
    /// # Errors
    ///
    /// Returns an error when Discord refuses or cannot be reached.
    fn respond_to_interaction(
        &self,
        interaction: &InteractionHandle,
        response: &Value,
    ) -> Result<()>;

    /// `PATCH /webhooks/{application_id}/{token}/messages/@original`: the
    /// follow-up after a deferred acknowledgement.
    ///
    /// # Errors
    ///
    /// Returns an error when Discord refuses or cannot be reached.
    fn edit_original_response(
        &self,
        interaction: &InteractionHandle,
        message: &Value,
    ) -> Result<()>;
}

/// One message of recent channel context. Everything but the id is untrusted.
#[derive(Clone, Debug, Default)]
pub struct ContextMessage {
    pub id: String,
    pub author_name: String,
    pub author_is_bot: bool,
    pub content: String,
    /// RFC 3339, as Discord sends it.
    pub timestamp: String,
}

/// Reads recent channel or thread messages over REST.
pub trait ContextReader: Send + Sync {
    /// Up to `limit` messages before `before` (or the newest), newest first,
    /// as `GET /channels/{id}/messages` returns them.
    ///
    /// # Errors
    ///
    /// Returns an error when Discord refuses or cannot be reached.
    fn recent_messages(
        &self,
        channel_id: &str,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ContextMessage>>;

    /// The channel's name, for session labels. `None` when unknown.
    fn channel_name(&self, _channel_id: &str) -> Option<String> {
        None
    }
}

/// One post the bot made. Ids and a content hash only, never content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PostRecord {
    pub guild_id: Option<String>,
    pub channel_id: String,
    pub message_id: Option<String>,
    /// What allowed the post: `draft-approved`, `draft-edited`,
    /// `terminal-approved` or `auto-post`.
    pub rule: &'static str,
    /// Lowercase hex SHA-256 of the posted text.
    pub content_sha256: String,
    pub at_unix: u64,
}

/// The local audit log milestone 2 defines.
pub trait PostAudit: Send + Sync {
    /// Appends one record. Failures are the log's own to report; a post that
    /// already happened is never undone.
    fn record_post(&self, record: &PostRecord);
}

/// Global application commands and the application owner, over REST.
pub trait CommandRegistry {
    /// `PUT /applications/{application_id}/commands` (bulk overwrite).
    ///
    /// # Errors
    ///
    /// Returns an error when Discord refuses or cannot be reached.
    fn put_global_commands(&self, application_id: &str, commands: &Value) -> Result<()>;

    /// The owner's user id from `GET /applications/@me` (`owner.id`, or the
    /// team's `owner_user_id`).
    ///
    /// # Errors
    ///
    /// Returns an error when Discord refuses or cannot be reached.
    fn application_owner_id(&self) -> Result<String>;
}

/// Seconds since the Unix epoch; a trait so tests control expiry and caps.
pub trait Clock: Send + Sync {
    fn now_unix(&self) -> u64;
}

/// The system clock.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_unix(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs())
    }
}
