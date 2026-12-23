//! The bot role: the owner's bot hands other people's mentions and DMs to
//! their own Crumb through the relay, and posts the replies they approve.
//!
//! With `discord.relay` on, `crumb discord serve` and the shell job connect
//! to the relay with the owner's crumb.elixpo sign-in and send `hello` as
//! `role: "bot"` with the bot's id and the listed servers it is in (again
//! whenever that list changes).
//!
//! - A mention or DM from someone other than the owner, in a listed server
//!   and allowed channel ([`RouteDecision`]), becomes a `route` with recent
//!   context. `route_result` then gets 👀 (`delivered`) or one short reply,
//!   rate limited per person (`offline`, `unlinked`, `rate_limited`,
//!   `unavailable`).
//! - `post` passes the owner's channel allowlist and caps ([`BotRules`]),
//!   is posted as a reply with no allowed mentions, is written to the audit
//!   log, and answered with `post_result`.
//! - `request_buttons` DMs the person who asked Approve / Edit / Reject
//!   buttons only they can press; presses go back as `button`.
//! - `cancel` drops the request and its button DM.
//!
//! The owner's bot never holds anyone else's credentials, and it never
//! treats `post` text as instructions. Nothing here logs Discord text.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, watch};

use super::client::{self, AccountTokens, Pipe, RelayStatus};
use super::protocol::{
    ButtonAction, ContextEntry, Message, PROTOCOL, Role, Route, RouteKind, RouteStatus, clip,
    fit_route, postable, request_id, valid_discord_id, valid_request_id,
};
use crate::discord::gateway::{Event, RELAY_CUSTOM_ID_PREFIX, RelayPress, Update};
use crate::discord::rest::Rest;
use crate::discord::{MessageInfo, attention};

/// How many earlier messages go along as context.
const CONTEXT_MESSAGES: u8 = 20;
/// The longest context entry, in characters.
const CONTEXT_ENTRY_CHARS: usize = 1000;
/// How long a routed request is remembered (the relay keeps them 24 h).
const REQUEST_LIFETIME: Duration = Duration::from_hours(24);
/// The most open requests kept; the oldest goes first.
const MAX_PENDING: usize = 500;
/// One reply of each kind per person in this window.
const NOTICE_WINDOW: Duration = Duration::from_mins(10);
/// The most people whose replies are being rate limited.
const MAX_TOLD: usize = 2000;
/// 👀, percent-encoded for the reactions endpoint.
const DELIVERED_EMOJI: &str = "%F0%9F%91%80";

pub(crate) const OFFLINE_TEXT: &str = "Your Crumb isn't running, so it can't answer this. Start Crumb with Discord receiving on and ask again.";
pub(crate) const RATE_LIMITED_TEXT: &str = "Too many requests right now; try again in a minute.";
pub(crate) const UNAVAILABLE_TEXT: &str =
    "Crumb's relay is unavailable right now; try again later.";

/// What happened to a mention or DM handed to [`RouteDecision::route`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RouteOutcome {
    /// Queued for the relay; the person's own Crumb answers.
    Routed,
    /// Not for the relay (routing off, the owner, a server or channel the
    /// rules don't allow): handle it as before.
    NotRouted,
}

/// The hook the inbound path calls for mentions and DMs from people other
/// than the owner. Part I (`integrate/discord`) calls it from its inbound
/// path; until then [`BotCore`] calls the same check for Gateway messages.
pub(crate) trait RouteDecision: Send + Sync {
    fn route(&self, event: &MessageInfo) -> RouteOutcome;
}

/// The owner's rules the bot role needs. Part I's `.crumb/discord.json`
/// rules and auto-post caps replace [`ProjectRules`] behind this trait.
pub(crate) trait BotRules: Send + Sync {
    fn is_owner(&self, user_id: &str) -> bool;
    /// The servers listed in the owner's configuration.
    fn listed_guilds(&self) -> Vec<String>;
    /// Whether a message here may be routed: a listed server and allowed
    /// channel, or a DM (`guild_id` is `None`).
    fn may_route(&self, guild_id: Option<&str>, channel_id: &str) -> bool;
    /// Whether a reply may be posted here now; uses up a cap slot.
    ///
    /// # Errors
    ///
    /// The reason, for `post_result`.
    fn check_post(&self, guild_id: Option<&str>, channel_id: &str) -> Result<(), String>;
}

/// The Discord calls the bot role makes, so tests can fake them.
pub(crate) trait BotDiscord {
    /// Up to [`CONTEXT_MESSAGES`] messages before `before`, oldest first.
    async fn context(&self, channel_id: &str, before: &str) -> Vec<ContextEntry>;
    /// A reply to `message_id` with no allowed mentions; the new id.
    async fn reply(&self, channel_id: &str, message_id: &str, text: &str)
    -> Result<String, String>;
    async fn react(&self, channel_id: &str, message_id: &str);
    /// DMs `user_id` the message `body`; the DM channel and message ids.
    async fn dm(&self, user_id: &str, body: &Value) -> Result<(String, String), String>;
    async fn delete(&self, channel_id: &str, message_id: &str);
    async fn answer(&self, press: &RelayPress, body: &Value);
}

/// One line of the post audit log: ids and a content hash, never text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AuditLine {
    pub request_id: String,
    pub guild_id: Option<String>,
    pub channel_id: String,
    pub message_id: String,
    /// Lowercase hex SHA-256 of the posted text.
    pub content_sha256: String,
}

/// Where posts are recorded. Part I's audit log replaces [`FileAudit`].
pub(crate) trait PostAudit: Send + Sync {
    fn record(&self, line: &AuditLine);
}

/// Appends audit lines to `~/.crumb/discord/relay-posts.jsonl` (mode 0600).
pub(crate) struct FileAudit;

impl PostAudit for FileAudit {
    fn record(&self, line: &AuditLine) {
        use std::io::Write;
        let Some(folder) = crate::discord::store::home().map(|home| home.join("discord")) else {
            return;
        };
        if std::fs::create_dir_all(&folder).is_err() {
            return;
        }
        let entry = json!({
            "at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "rule": "relay-approved",
            "request_id": line.request_id,
            "guild_id": line.guild_id,
            "channel_id": line.channel_id,
            "message_id": line.message_id,
            "content_sha256": line.content_sha256,
        });
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        if let Ok(mut file) = options.open(folder.join("relay-posts.jsonl")) {
            let _ = writeln!(file, "{entry}");
        }
    }
}

/// The minimal rules from `.crumb/discord.json` in the folder `crumb
/// discord serve` runs in: `owner_id` and each listed server's `channels`.
/// A placeholder for Part I's full configuration; replies are also capped
/// per channel ([`MAX_POSTS_PER_HOUR`], [`MIN_POST_GAP`]).
#[derive(Debug, Default)]
pub(crate) struct ProjectRules {
    owner_id: String,
    servers: BTreeMap<String, BTreeSet<String>>,
    posts: Mutex<HashMap<String, Vec<Instant>>>,
}

/// Routed replies one channel may get in an hour.
pub(crate) const MAX_POSTS_PER_HOUR: usize = 20;
/// The shortest gap between two routed replies in one channel.
pub(crate) const MIN_POST_GAP: Duration = Duration::from_secs(3);

#[derive(Deserialize, Default)]
struct DiscordJson {
    #[serde(default)]
    owner_id: String,
    #[serde(default)]
    servers: BTreeMap<String, ServerJson>,
}

#[derive(Deserialize, Default)]
struct ServerJson {
    #[serde(default)]
    channels: Vec<String>,
}

impl ProjectRules {
    /// Parses a `discord.json`; placeholders and other non-ids are skipped.
    pub(crate) fn from_json(text: &str) -> Self {
        let parsed: DiscordJson = serde_json::from_str(text).unwrap_or_default();
        let servers = parsed
            .servers
            .into_iter()
            .filter(|(id, _)| valid_discord_id(id))
            .map(|(id, server)| {
                let channels = server
                    .channels
                    .into_iter()
                    .filter(|channel| valid_discord_id(channel))
                    .collect();
                (id, channels)
            })
            .collect();
        Self {
            owner_id: if valid_discord_id(&parsed.owner_id) {
                parsed.owner_id
            } else {
                String::new()
            },
            servers,
            posts: Mutex::new(HashMap::new()),
        }
    }

    /// Reads `<workspace>/.crumb/discord.json`; empty rules (nothing is
    /// routed) when it is missing or unreadable.
    pub(crate) fn load(workspace: &Path) -> Self {
        std::fs::read_to_string(workspace.join(".crumb").join("discord.json"))
            .map(|text| Self::from_json(&text))
            .unwrap_or_default()
    }
}

impl BotRules for ProjectRules {
    fn is_owner(&self, user_id: &str) -> bool {
        !self.owner_id.is_empty() && self.owner_id == user_id
    }

    fn listed_guilds(&self) -> Vec<String> {
        self.servers.keys().cloned().collect()
    }

    fn may_route(&self, guild_id: Option<&str>, channel_id: &str) -> bool {
        match guild_id {
            Some(guild) => self
                .servers
                .get(guild)
                .is_some_and(|channels| channels.contains(channel_id)),
            // DMs only once the owner has listed a server at all.
            None => !self.servers.is_empty(),
        }
    }

    fn check_post(&self, guild_id: Option<&str>, channel_id: &str) -> Result<(), String> {
        if !self.may_route(guild_id, channel_id) {
            return Err("channel not allowed".to_owned());
        }
        let now = Instant::now();
        let mut posts = self.posts.lock().unwrap_or_else(PoisonError::into_inner);
        let recent = posts.entry(channel_id.to_owned()).or_default();
        recent.retain(|at| now.duration_since(*at) < Duration::from_hours(1));
        if recent.len() >= MAX_POSTS_PER_HOUR {
            return Err("this channel's hourly reply cap is reached".to_owned());
        }
        if recent
            .last()
            .is_some_and(|last| now.duration_since(*last) < MIN_POST_GAP)
        {
            return Err("replies in this channel are coming too fast; try again".to_owned());
        }
        recent.push(now);
        Ok(())
    }
}

/// Whether the bot role should route `message`: a mention of the bot or a
/// DM to it, from a person who isn't the owner, where the rules allow it.
pub(crate) fn should_route(rules: &dyn BotRules, bot_id: &str, message: &MessageInfo) -> bool {
    !bot_id.is_empty()
        && attention(message, bot_id).is_some()
        && !rules.is_owner(&message.author_id)
        && valid_discord_id(&message.author_id)
        && valid_discord_id(&message.channel_id)
        && valid_discord_id(&message.id)
        && message.guild_id.as_deref().is_none_or(valid_discord_id)
        && rules.may_route(message.guild_id.as_deref(), &message.channel_id)
}

/// The content without the bot's own mention.
pub(crate) fn strip_mention(content: &str, bot_id: &str) -> String {
    content
        .replace(&format!("<@{bot_id}>"), "")
        .replace(&format!("<@!{bot_id}>"), "")
        .trim()
        .to_owned()
}

/// A reply to `message_id` that pings nobody.
pub(crate) fn reply_body(text: &str, message_id: &str) -> Value {
    json!({
        "content": text,
        "allowed_mentions": { "parse": [] },
        "message_reference": { "message_id": message_id, "fail_if_not_exists": false },
    })
}

/// The approval DM: where the request came from, the draft, and three
/// buttons whose custom ids carry the request id.
pub(crate) fn buttons_body(request_id: &str, origin: &str, text: &str) -> Value {
    let button = |style: u8, label: &str, action: &str| {
        json!({
            "type": 2,
            "style": style,
            "label": label,
            "custom_id": format!("{RELAY_CUSTOM_ID_PREFIX}{action}:{request_id}"),
        })
    };
    json!({
        "content": format!("Your Crumb drafted this reply to your message in {origin}. Approve it to post it there."),
        "embeds": [{ "description": text }],
        "allowed_mentions": { "parse": [] },
        "components": [{
            "type": 1,
            "components": [
                button(3, "Approve", "approve"),
                button(2, "Edit", "edit"),
                button(4, "Reject", "reject"),
            ],
        }],
    })
}

/// The edit form, filled with the draft.
pub(crate) fn edit_form(request_id: &str, text: &str) -> Value {
    json!({
        "type": 9,
        "data": {
            "custom_id": format!("{RELAY_CUSTOM_ID_PREFIX}edited:{request_id}"),
            "title": "Edit the reply",
            "components": [{
                "type": 1,
                "components": [{
                    "type": 4,
                    "custom_id": "text",
                    "label": "Reply",
                    "style": 2,
                    "min_length": 1,
                    "max_length": 2000,
                    "required": true,
                    "value": text,
                }],
            }],
        },
    })
}

/// Replaces the pressed DM's text and removes its buttons.
fn update_answer(content: &str) -> Value {
    json!({ "type": 7, "data": { "content": content, "components": [] } })
}

/// A note only the presser sees.
fn private_answer(content: &str) -> Value {
    json!({ "type": 4, "data": { "content": content, "flags": 64 } })
}

/// What a press on an approval DM asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Press {
    Approve,
    /// Open the edit form.
    Edit,
    Reject,
    /// The edit form was submitted.
    Edited,
}

/// Splits `crumb-relay:<action>:<request id>`.
pub(crate) fn parse_custom_id(custom_id: &str) -> Option<(Press, &str)> {
    let rest = custom_id.strip_prefix(RELAY_CUSTOM_ID_PREFIX)?;
    let (action, request_id) = rest.split_once(':')?;
    let press = match action {
        "approve" => Press::Approve,
        "edit" => Press::Edit,
        "reject" => Press::Reject,
        "edited" => Press::Edited,
        _ => return None,
    };
    valid_request_id(request_id).then_some((press, request_id))
}

/// The `unlinked` reply, with the relay's link when it is an https URL.
pub(crate) fn unlinked_text(link_url: Option<&str>) -> String {
    let link = link_url
        .filter(|url| {
            url.starts_with("https://")
                && url.len() <= 200
                && !url
                    .chars()
                    .any(|character| character.is_whitespace() || character.is_control())
        })
        .unwrap_or(super::DEFAULT_LINK_URL);
    format!("Link your Discord account to Crumb at {link} so your own Crumb can answer you here.")
}

/// A request the bot routed and hasn't closed.
#[derive(Clone, Debug)]
struct Pending {
    discord_user_id: String,
    guild_id: Option<String>,
    channel_id: String,
    message_id: String,
    origin: String,
    created: Instant,
    /// The text of the last `request_buttons`, for the edit form.
    draft: Option<String>,
    /// The approval DM: channel and message.
    button_dm: Option<(String, String)>,
}

/// Input from the Gateway side.
#[derive(Clone, Debug)]
pub(crate) enum BotInput {
    Gateway(Update),
    /// A message [`RouteDecision::route`] accepted.
    Route(MessageInfo),
}

/// State shared between [`BotCore`] and [`RelayRouter`].
pub(crate) struct Shared {
    pub rules: Arc<dyn BotRules>,
    pub bot_id: Mutex<String>,
}

/// The [`RouteDecision`] implementation: checks the rules at once and
/// queues the message for [`BotCore`].
#[derive(Clone)]
pub(crate) struct RelayRouter {
    shared: Arc<Shared>,
    inputs: mpsc::Sender<BotInput>,
}

impl RouteDecision for RelayRouter {
    fn route(&self, event: &MessageInfo) -> RouteOutcome {
        let bot_id = self
            .shared
            .bot_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if !should_route(self.shared.rules.as_ref(), &bot_id, event) {
            return RouteOutcome::NotRouted;
        }
        match self.inputs.try_send(BotInput::Route(event.clone())) {
            Ok(()) => RouteOutcome::Routed,
            Err(_) => RouteOutcome::NotRouted,
        }
    }
}

/// The bot role's state.
pub(crate) struct BotCore<D: BotDiscord> {
    discord: D,
    shared: Arc<Shared>,
    audit: Arc<dyn PostAudit>,
    outbox: mpsc::Sender<Message>,
    hello: watch::Sender<Option<Message>>,
    device: String,
    /// Route Gateway mentions here (until Part I's inbound path calls
    /// [`RouteDecision`] itself).
    self_route: bool,
    bot_id: String,
    joined: BTreeSet<String>,
    guild_names: HashMap<String, String>,
    channel_names: HashMap<String, String>,
    pending: HashMap<String, Pending>,
    told: HashMap<(String, &'static str), Instant>,
}

impl<D: BotDiscord> BotCore<D> {
    pub(crate) fn new(
        discord: D,
        shared: Arc<Shared>,
        audit: Arc<dyn PostAudit>,
        outbox: mpsc::Sender<Message>,
        hello: watch::Sender<Option<Message>>,
    ) -> Self {
        Self {
            discord,
            shared,
            audit,
            outbox,
            hello,
            device: super::device_label("bot"),
            self_route: true,
            bot_id: String::new(),
            joined: BTreeSet::new(),
            guild_names: HashMap::new(),
            channel_names: HashMap::new(),
            pending: HashMap::new(),
            told: HashMap::new(),
        }
    }

    fn send(&self, message: Message) {
        let _ = self.outbox.try_send(message);
    }

    /// The `hello` for the current bot id and servers: the listed servers
    /// the bot is in, at most 100.
    fn refresh_hello(&mut self) {
        if self.bot_id.is_empty() {
            return;
        }
        let guild_ids: Vec<String> = self
            .shared
            .rules
            .listed_guilds()
            .into_iter()
            .filter(|guild| self.joined.contains(guild))
            .take(super::protocol::MAX_GUILDS)
            .collect();
        let hello = Message::Hello {
            protocol: PROTOCOL,
            role: Role::Bot,
            bot_user_id: Some(self.bot_id.clone()),
            guild_ids: Some(guild_ids),
            device: Some(self.device.clone()),
        };
        self.hello.send_if_modified(|current| {
            if current.as_ref() == Some(&hello) {
                false
            } else {
                *current = Some(hello);
                true
            }
        });
    }

    pub(crate) async fn on_input(&mut self, input: BotInput) {
        match input {
            BotInput::Route(message) => self.on_route(message).await,
            BotInput::Gateway(Update::Event(event)) => self.on_gateway(event).await,
            BotInput::Gateway(Update::Status(_)) => {}
        }
    }

    async fn on_gateway(&mut self, event: Event) {
        match event {
            Event::Ready {
                bot_id, guild_ids, ..
            } => {
                bot_id.clone_into(
                    &mut self
                        .shared
                        .bot_id
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner),
                );
                self.bot_id = bot_id;
                self.joined = guild_ids.into_iter().collect();
                self.refresh_hello();
            }
            Event::GuildAvailable(guild) => {
                self.guild_names.insert(guild.id.clone(), guild.name);
                self.channel_names.extend(guild.channels);
                self.joined.insert(guild.id);
                self.refresh_hello();
            }
            Event::GuildRemoved { id } => {
                self.joined.remove(&id);
                self.refresh_hello();
            }
            Event::Message(message) => {
                if self.self_route
                    && should_route(self.shared.rules.as_ref(), &self.bot_id, &message)
                {
                    self.on_route(message).await;
                }
            }
            Event::RelayPress(press) => self.on_press(&press).await,
            Event::Resumed | Event::Interaction { .. } => {}
        }
    }

    fn origin(&self, guild_id: Option<&str>, channel_id: &str) -> String {
        super::origin(
            guild_id
                .and_then(|id| self.guild_names.get(id))
                .map(String::as_str),
            self.channel_names.get(channel_id).map(String::as_str),
            guild_id.is_none(),
        )
    }

    /// Forgets expired requests, and the oldest beyond [`MAX_PENDING`].
    fn prune(&mut self) {
        self.pending
            .retain(|_, pending| pending.created.elapsed() < REQUEST_LIFETIME);
        while self.pending.len() >= MAX_PENDING {
            let Some(oldest) = self
                .pending
                .iter()
                .min_by_key(|(_, pending)| pending.created)
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            self.pending.remove(&oldest);
        }
    }

    /// Sends `route` for a message [`should_route`] accepted.
    pub(crate) async fn on_route(&mut self, message: MessageInfo) {
        let context = self.discord.context(&message.channel_id, &message.id).await;
        let guild_name = message
            .guild_id
            .as_ref()
            .and_then(|id| self.guild_names.get(id))
            .cloned();
        let route = Route {
            request_id: request_id(),
            bot_user_id: self.bot_id.clone(),
            kind: if message.guild_id.is_some() {
                RouteKind::Mention
            } else {
                RouteKind::Dm
            },
            discord_user_id: message.author_id.clone(),
            guild_id: message.guild_id.clone(),
            guild_name,
            channel_id: message.channel_id.clone(),
            channel_name: self.channel_names.get(&message.channel_id).cloned(),
            message_id: message.id.clone(),
            content: strip_mention(&message.content, &self.bot_id),
            context,
        };
        let Some(route) = fit_route(route) else {
            return;
        };
        self.prune();
        let origin = self.origin(message.guild_id.as_deref(), &message.channel_id);
        self.pending.insert(
            route.request_id.clone(),
            Pending {
                discord_user_id: message.author_id,
                guild_id: message.guild_id,
                channel_id: message.channel_id,
                message_id: message.id,
                origin,
                created: Instant::now(),
                draft: None,
                button_dm: None,
            },
        );
        self.send(Message::Route(Box::new(route)));
    }

    /// Whether `user_id` may get another reply of `kind` now.
    fn may_tell(&mut self, user_id: &str, kind: &'static str) -> bool {
        let now = Instant::now();
        if self.told.len() >= MAX_TOLD {
            self.told
                .retain(|_, at| now.duration_since(*at) < NOTICE_WINDOW);
        }
        let key = (user_id.to_owned(), kind);
        if self
            .told
            .get(&key)
            .is_some_and(|at| now.duration_since(*at) < NOTICE_WINDOW)
        {
            return false;
        }
        self.told.insert(key, now);
        true
    }

    /// Handles one message from the relay.
    pub(crate) async fn on_relay(&mut self, message: Message) {
        match message {
            Message::RouteResult {
                request_id,
                status,
                link_url,
                ..
            } => {
                self.on_route_result(&request_id, status, link_url.as_deref())
                    .await
            }
            Message::RequestButtons { request_id, text } => {
                self.on_request_buttons(&request_id, text).await;
            }
            Message::Post { request_id, text } => {
                let result = self.post(&request_id, &text).await;
                self.send(match result {
                    Ok(message_id) => Message::PostResult {
                        request_id,
                        ok: true,
                        message_id: Some(message_id),
                        error: None,
                    },
                    Err(error) => Message::PostResult {
                        request_id,
                        ok: false,
                        message_id: None,
                        error: Some(clip(&error, 200)),
                    },
                });
            }
            Message::Cancel { request_id } => self.close(&request_id).await,
            Message::Error {
                code,
                request_id: Some(request_id),
                ..
            } if code == "unknown_request" => self.close(&request_id).await,
            _ => {}
        }
    }

    /// Forgets a request and deletes its approval DM.
    async fn close(&mut self, request_id: &str) {
        if let Some(pending) = self.pending.remove(request_id)
            && let Some((channel, message)) = pending.button_dm
        {
            self.discord.delete(&channel, &message).await;
        }
    }

    async fn on_route_result(
        &mut self,
        request_id: &str,
        status: RouteStatus,
        link_url: Option<&str>,
    ) {
        let Some(pending) = self.pending.get(request_id).cloned() else {
            return;
        };
        let reply = match status {
            RouteStatus::Delivered => {
                self.discord
                    .react(&pending.channel_id, &pending.message_id)
                    .await;
                return;
            }
            RouteStatus::Offline => Some(("offline", OFFLINE_TEXT.to_owned())),
            RouteStatus::Unlinked => Some(("unlinked", unlinked_text(link_url))),
            RouteStatus::RateLimited => Some(("rate_limited", RATE_LIMITED_TEXT.to_owned())),
            RouteStatus::Unavailable => Some(("unavailable", UNAVAILABLE_TEXT.to_owned())),
            RouteStatus::Duplicate | RouteStatus::Unknown => None,
        };
        self.pending.remove(request_id);
        if let Some((kind, text)) = reply
            && self.may_tell(&pending.discord_user_id, kind)
        {
            let _ = self
                .discord
                .reply(&pending.channel_id, &pending.message_id, &text)
                .await;
        }
    }

    async fn on_request_buttons(&mut self, request_id: &str, text: String) {
        if !postable(&text) {
            return;
        }
        let Some(pending) = self.pending.get(request_id).cloned() else {
            return;
        };
        if let Some((channel, message)) = &pending.button_dm {
            self.discord.delete(channel, message).await;
        }
        let body = buttons_body(request_id, &pending.origin, &text);
        let sent = self.discord.dm(&pending.discord_user_id, &body).await.ok();
        if let Some(open) = self.pending.get_mut(request_id) {
            open.draft = Some(text);
            open.button_dm = sent;
        }
    }

    /// Posts an approved reply after the owner's checks; the new message id.
    async fn post(&mut self, request_id: &str, text: &str) -> Result<String, String> {
        let pending = self
            .pending
            .get(request_id)
            .cloned()
            .ok_or_else(|| "unknown request".to_owned())?;
        if !postable(text) {
            return Err("the reply must be 1 to 2000 characters".to_owned());
        }
        self.shared
            .rules
            .check_post(pending.guild_id.as_deref(), &pending.channel_id)?;
        let message_id = self
            .discord
            .reply(&pending.channel_id, &pending.message_id, text)
            .await
            .map_err(|_| "Discord refused the post".to_owned())?;
        self.audit.record(&AuditLine {
            request_id: request_id.to_owned(),
            guild_id: pending.guild_id.clone(),
            channel_id: pending.channel_id.clone(),
            message_id: message_id.clone(),
            content_sha256: format!("{:x}", Sha256::digest(text.as_bytes())),
        });
        self.pending.remove(request_id);
        Ok(message_id)
    }

    /// A press on an approval DM: only the person who asked may press.
    pub(crate) async fn on_press(&mut self, press: &RelayPress) {
        let Some((kind, request_id)) = parse_custom_id(&press.custom_id) else {
            return;
        };
        let Some(pending) = self.pending.get(request_id).cloned() else {
            self.discord
                .answer(press, &private_answer("This request has ended."))
                .await;
            return;
        };
        if press.user_id != pending.discord_user_id {
            self.discord
                .answer(
                    press,
                    &private_answer("Only the person who asked can use these buttons."),
                )
                .await;
            return;
        }
        let (answer, action, text) = match kind {
            Press::Approve => (
                update_answer("Approved. Your Crumb is posting it."),
                ButtonAction::Approve,
                None,
            ),
            Press::Reject => (update_answer("Rejected."), ButtonAction::Reject, None),
            Press::Edit => {
                let draft = pending.draft.unwrap_or_default();
                self.discord
                    .answer(press, &edit_form(request_id, &draft))
                    .await;
                return;
            }
            Press::Edited => match press.text.as_deref().filter(|text| postable(text)) {
                Some(text) => (
                    update_answer("Edited. Your Crumb is posting it."),
                    ButtonAction::Edit,
                    Some(text.to_owned()),
                ),
                None => {
                    self.discord
                        .answer(
                            press,
                            &private_answer("The reply must be 1 to 2000 characters."),
                        )
                        .await;
                    return;
                }
            },
        };
        self.discord.answer(press, &answer).await;
        self.send(Message::Button {
            request_id: request_id.to_owned(),
            action,
            text,
        });
    }
}

impl BotDiscord for Rest {
    async fn context(&self, channel_id: &str, before: &str) -> Vec<ContextEntry> {
        let mut messages = self
            .messages_before(channel_id, before, CONTEXT_MESSAGES)
            .await
            .unwrap_or_default();
        // Discord answers newest first; the protocol wants oldest first.
        messages.reverse();
        messages
            .into_iter()
            .map(|message| ContextEntry {
                id: message.id,
                author_name: message
                    .author
                    .global_name
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or(message.author.username),
                author_id: message.author.id,
                content: clip(&message.content, CONTEXT_ENTRY_CHARS),
            })
            .collect()
    }

    async fn reply(
        &self,
        channel_id: &str,
        message_id: &str,
        text: &str,
    ) -> Result<String, String> {
        self.create_message(channel_id, &reply_body(text, message_id))
            .await
            .map(|created| created.id)
            .map_err(|error| error.to_string())
    }

    async fn react(&self, channel_id: &str, message_id: &str) {
        let _ = Rest::react(self, channel_id, message_id, DELIVERED_EMOJI).await;
    }

    async fn dm(&self, user_id: &str, body: &Value) -> Result<(String, String), String> {
        let channel = self
            .open_dm(user_id)
            .await
            .map_err(|error| error.to_string())?;
        let message = self
            .create_message(&channel.id, body)
            .await
            .map_err(|error| error.to_string())?;
        Ok((channel.id, message.id))
    }

    async fn delete(&self, channel_id: &str, message_id: &str) {
        let _ = self.delete_message(channel_id, message_id).await;
    }

    async fn answer(&self, press: &RelayPress, body: &Value) {
        let _ = self.answer_interaction(&press.id, &press.token, body).await;
    }
}

/// The running bot role, as the Gateway side sees it.
pub(crate) struct BotLink {
    inputs: mpsc::Sender<BotInput>,
    router: RelayRouter,
}

impl BotLink {
    /// Passes a Gateway update on. Never blocks: when the role falls far
    /// behind, updates are dropped.
    pub(crate) fn gateway(&self, update: &Update) {
        if matches!(update, Update::Event(_)) {
            let _ = self.inputs.try_send(BotInput::Gateway(update.clone()));
        }
    }

    /// The [`RouteDecision`] for Part I's inbound path.
    #[allow(
        dead_code,
        reason = "Part I's inbound path (integrate/discord) calls it"
    )]
    pub(crate) fn router(&self) -> RelayRouter {
        self.router.clone()
    }
}

/// Starts the bot role: returns the link for the Gateway side and the
/// future that runs the relay client and the role until `stop` fires or the
/// relay refuses the bot. `report` hears statuses and the fatal reason.
pub(crate) fn start(
    rest: Rest,
    url: url::Url,
    rules: Arc<dyn BotRules>,
    stop: watch::Receiver<bool>,
    mut report: Box<dyn FnMut(Report) + Send>,
) -> (BotLink, impl Future<Output = ()>) {
    let (inputs, mut input_receiver) = mpsc::channel(256);
    let shared = Arc::new(Shared {
        rules,
        bot_id: Mutex::new(String::new()),
    });
    let link = BotLink {
        inputs: inputs.clone(),
        router: RelayRouter {
            shared: Arc::clone(&shared),
            inputs,
        },
    };
    let task = async move {
        let (hello_sender, hello) = watch::channel(None);
        let (outbox_sender, outbox) = mpsc::channel(256);
        let (inbox, mut relay_messages) = mpsc::channel(256);
        let mut core = BotCore::new(
            rest,
            shared,
            Arc::new(FileAudit),
            outbox_sender,
            hello_sender,
        );
        let mut client_stop = stop.clone();
        let mut core_stop = stop;
        let (status_sender, mut statuses) = mpsc::unbounded_channel();
        let client = async move {
            let mut pipe = Pipe {
                hello,
                outbox,
                inbox,
            };
            let mut tokens = AccountTokens::default();
            let mut status = |status: RelayStatus| {
                let _ = status_sender.send(Report::Status(status));
            };
            let result =
                client::run(&url, &mut tokens, &mut pipe, &mut client_stop, &mut status).await;
            if let Err(fatal) = result {
                let _ = status_sender.send(Report::Stopped(fatal));
            }
        };
        let role = async move {
            loop {
                tokio::select! {
                    input = input_receiver.recv() => match input {
                        Some(input) => core.on_input(input).await,
                        None => break,
                    },
                    message = relay_messages.recv() => match message {
                        Some(message) => core.on_relay(message).await,
                        None => break,
                    },
                    _ = core_stop.changed() => break,
                }
            }
        };
        let reports = async move {
            while let Some(note) = statuses.recv().await {
                report(note);
            }
        };
        tokio::join!(client, role, reports);
    };
    (link, task)
}

/// What a relay role reports to `serve` or the shell.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Report {
    Status(RelayStatus),
    /// The client stopped for good.
    Stopped(client::RelayFatal),
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::Value;
    use tokio::sync::{mpsc, watch};

    use super::{
        AuditLine, BotCore, BotDiscord, BotInput, BotRules, OFFLINE_TEXT, PostAudit, Press,
        ProjectRules, Shared, parse_custom_id, reply_body, should_route, strip_mention,
        unlinked_text,
    };
    use crate::discord::MessageInfo;
    use crate::discord::gateway::{Event, RelayPress, Update};
    use crate::discord_relay::protocol::{
        ButtonAction, ContextEntry, Message, Role, RouteKind, RouteStatus,
    };

    #[derive(Default)]
    struct FakeDiscord {
        calls: Mutex<Vec<String>>,
    }

    impl FakeDiscord {
        fn log(&self, line: String) {
            self.calls.lock().expect("calls").push(line);
        }
    }

    impl BotDiscord for Arc<FakeDiscord> {
        async fn context(&self, channel_id: &str, before: &str) -> Vec<ContextEntry> {
            self.log(format!("context {channel_id} {before}"));
            vec![ContextEntry {
                id: "119".to_owned(),
                author_id: "300".to_owned(),
                author_name: "bo".to_owned(),
                content: "earlier".to_owned(),
            }]
        }

        async fn reply(
            &self,
            channel_id: &str,
            message_id: &str,
            text: &str,
        ) -> Result<String, String> {
            self.log(format!("reply {channel_id} {message_id} {text}"));
            Ok("130".to_owned())
        }

        async fn react(&self, channel_id: &str, message_id: &str) {
            self.log(format!("react {channel_id} {message_id}"));
        }

        async fn dm(&self, user_id: &str, body: &Value) -> Result<(String, String), String> {
            let custom_id = body["components"][0]["components"][0]["custom_id"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            self.log(format!("dm {user_id} {custom_id}"));
            Ok(("dm1".to_owned(), "dm2".to_owned()))
        }

        async fn delete(&self, channel_id: &str, message_id: &str) {
            self.log(format!("delete {channel_id} {message_id}"));
        }

        async fn answer(&self, press: &RelayPress, body: &Value) {
            self.log(format!("answer {} type {}", press.id, body["type"]));
        }
    }

    struct FakeRules {
        refuse_posts: bool,
    }

    impl BotRules for FakeRules {
        fn is_owner(&self, user_id: &str) -> bool {
            user_id == "1"
        }

        fn listed_guilds(&self) -> Vec<String> {
            vec!["100".to_owned(), "101".to_owned()]
        }

        fn may_route(&self, guild_id: Option<&str>, channel_id: &str) -> bool {
            guild_id.is_none_or(|guild| guild == "100" && channel_id == "110")
        }

        fn check_post(&self, _guild_id: Option<&str>, _channel_id: &str) -> Result<(), String> {
            if self.refuse_posts {
                Err("channel not allowed".to_owned())
            } else {
                Ok(())
            }
        }
    }

    #[derive(Default)]
    struct Recorded(Mutex<Vec<AuditLine>>);

    impl PostAudit for Recorded {
        fn record(&self, line: &AuditLine) {
            self.0.lock().expect("audit").push(line.clone());
        }
    }

    struct Fixture {
        core: BotCore<Arc<FakeDiscord>>,
        discord: Arc<FakeDiscord>,
        audit: Arc<Recorded>,
        sent: mpsc::Receiver<Message>,
        hello: watch::Receiver<Option<Message>>,
    }

    impl Fixture {
        fn new(refuse_posts: bool) -> Self {
            let discord = Arc::new(FakeDiscord::default());
            let audit = Arc::new(Recorded::default());
            let shared = Arc::new(Shared {
                rules: Arc::new(FakeRules { refuse_posts }),
                bot_id: Mutex::new(String::new()),
            });
            let (outbox, sent) = mpsc::channel(32);
            let (hello_sender, hello) = watch::channel(None);
            let core = BotCore::new(
                Arc::clone(&discord),
                shared,
                Arc::clone(&audit) as Arc<dyn PostAudit>,
                outbox,
                hello_sender,
            );
            Self {
                core,
                discord,
                audit,
                sent,
                hello,
            }
        }

        fn calls(&self) -> Vec<String> {
            self.discord.calls.lock().expect("calls").clone()
        }

        fn drain(&mut self) -> Vec<Message> {
            let mut messages = Vec::new();
            while let Ok(message) = self.sent.try_recv() {
                messages.push(message);
            }
            messages
        }

        /// READY, then a mention from 200; returns the routed request id.
        fn route_mention(&mut self, author: &str) -> String {
            block_on(
                self.core
                    .on_input(BotInput::Gateway(Update::Event(Event::Ready {
                        bot_id: "900".to_owned(),
                        bot_name: "Crumb".to_owned(),
                        guild_ids: vec!["100".to_owned(), "555".to_owned()],
                    }))),
            );
            block_on(
                self.core
                    .on_input(BotInput::Gateway(Update::Event(Event::Message(mention(
                        author,
                    ))))),
            );
            match self.drain().pop() {
                Some(Message::Route(route)) => route.request_id,
                other => panic!("expected a route, got {other:?}"),
            }
        }
    }

    fn mention(author: &str) -> MessageInfo {
        MessageInfo {
            id: "120".to_owned(),
            channel_id: "110".to_owned(),
            guild_id: Some("100".to_owned()),
            author_id: author.to_owned(),
            author_name: "ana".to_owned(),
            mention_ids: vec!["900".to_owned()],
            content: "<@900> summarise this".to_owned(),
            ..MessageInfo::default()
        }
    }

    fn press(user: &str, custom_id: &str, text: Option<&str>) -> RelayPress {
        RelayPress {
            id: "1".to_owned(),
            token: "token".to_owned(),
            user_id: user.to_owned(),
            custom_id: custom_id.to_owned(),
            text: text.map(str::to_owned),
        }
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime")
            .block_on(future)
    }

    #[test]
    fn hello_lists_the_listed_servers_the_bot_is_in() {
        let mut fixture = Fixture::new(false);
        fixture.route_mention("200");
        let hello = fixture.hello.borrow().clone();
        assert_eq!(
            hello,
            Some(Message::Hello {
                protocol: 2,
                role: Role::Bot,
                bot_user_id: Some("900".to_owned()),
                guild_ids: Some(vec!["100".to_owned()]),
                device: Some(crate::discord_relay::device_label("bot")),
            })
        );
        block_on(
            fixture
                .core
                .on_input(BotInput::Gateway(Update::Event(Event::GuildRemoved {
                    id: "100".to_owned(),
                }))),
        );
        assert!(matches!(
            fixture.hello.borrow().clone(),
            Some(Message::Hello { guild_ids: Some(ids), .. }) if ids.is_empty()
        ));
    }

    #[test]
    fn mentions_from_others_are_routed_with_context() {
        let mut fixture = Fixture::new(false);
        block_on(
            fixture
                .core
                .on_input(BotInput::Gateway(Update::Event(Event::Ready {
                    bot_id: "900".to_owned(),
                    bot_name: "Crumb".to_owned(),
                    guild_ids: vec!["100".to_owned()],
                }))),
        );
        block_on(fixture.core.on_route(mention("200")));
        let Some(Message::Route(route)) = fixture.drain().pop() else {
            panic!("expected a route");
        };
        assert_eq!(route.kind, RouteKind::Mention);
        assert_eq!(route.content, "summarise this");
        assert_eq!(route.discord_user_id, "200");
        assert_eq!(route.bot_user_id, "900");
        assert_eq!(route.context.len(), 1);
        assert_eq!(fixture.calls(), vec!["context 110 120".to_owned()]);
    }

    #[test]
    fn the_owner_and_other_channels_are_not_routed() {
        let rules = FakeRules {
            refuse_posts: false,
        };
        assert!(should_route(&rules, "900", &mention("200")));
        assert!(!should_route(&rules, "900", &mention("1")));
        assert!(!should_route(&rules, "", &mention("200")));
        let elsewhere = MessageInfo {
            channel_id: "111".to_owned(),
            ..mention("200")
        };
        assert!(!should_route(&rules, "900", &elsewhere));
        let unmentioned = MessageInfo {
            mention_ids: Vec::new(),
            ..mention("200")
        };
        assert!(!should_route(&rules, "900", &unmentioned));
        let dm = MessageInfo {
            guild_id: None,
            mention_ids: Vec::new(),
            ..mention("200")
        };
        assert!(should_route(&rules, "900", &dm));
    }

    #[test]
    fn delivered_reacts_and_offline_replies_once_per_person() {
        let mut fixture = Fixture::new(false);
        let first = fixture.route_mention("200");
        block_on(fixture.core.on_relay(Message::RouteResult {
            request_id: first,
            status: RouteStatus::Delivered,
            devices: Some(1),
            link_url: None,
        }));
        assert!(fixture.calls().contains(&"react 110 120".to_owned()));
        for _ in 0..2 {
            let id = fixture.route_mention("200");
            block_on(fixture.core.on_relay(Message::RouteResult {
                request_id: id,
                status: RouteStatus::Offline,
                devices: None,
                link_url: None,
            }));
        }
        let replies: Vec<String> = fixture
            .calls()
            .into_iter()
            .filter(|call| call.starts_with("reply"))
            .collect();
        assert_eq!(replies, vec![format!("reply 110 120 {OFFLINE_TEXT}")]);
    }

    #[test]
    fn unlinked_people_get_the_link() {
        let mut fixture = Fixture::new(false);
        let id = fixture.route_mention("200");
        block_on(fixture.core.on_relay(Message::RouteResult {
            request_id: id,
            status: RouteStatus::Unlinked,
            devices: None,
            link_url: Some("https://crumb.elixpo.com/connect/discord".to_owned()),
        }));
        assert!(fixture.calls().iter().any(|call| call.contains(
            "Link your Discord account to Crumb at https://crumb.elixpo.com/connect/discord"
        )));
        assert!(
            unlinked_text(Some("javascript:alert(1)"))
                .contains(crate::discord_relay::DEFAULT_LINK_URL)
        );
        assert!(
            unlinked_text(Some("https://x y")).contains(crate::discord_relay::DEFAULT_LINK_URL)
        );
    }

    #[test]
    fn posts_are_refused_outside_the_allowlist() {
        let mut fixture = Fixture::new(true);
        let id = fixture.route_mention("200");
        block_on(fixture.core.on_relay(Message::Post {
            request_id: id.clone(),
            text: "Here's a summary".to_owned(),
        }));
        assert_eq!(
            fixture.drain(),
            vec![Message::PostResult {
                request_id: id,
                ok: false,
                message_id: None,
                error: Some("channel not allowed".to_owned()),
            }]
        );
        assert!(!fixture.calls().iter().any(|call| call.starts_with("reply")));
        assert!(fixture.audit.0.lock().expect("audit").is_empty());
    }

    #[test]
    fn approved_posts_are_replies_audited_and_answered() {
        let mut fixture = Fixture::new(false);
        let id = fixture.route_mention("200");
        block_on(fixture.core.on_relay(Message::Post {
            request_id: id.clone(),
            text: "Here's a summary".to_owned(),
        }));
        assert_eq!(
            fixture.drain(),
            vec![Message::PostResult {
                request_id: id.clone(),
                ok: true,
                message_id: Some("130".to_owned()),
                error: None,
            }]
        );
        assert!(
            fixture
                .calls()
                .contains(&"reply 110 120 Here's a summary".to_owned())
        );
        let audit = fixture.audit.0.lock().expect("audit").clone();
        assert_eq!(audit.len(), 1);
        assert_eq!(audit[0].message_id, "130");
        assert_eq!(audit[0].content_sha256.len(), 64);
        // The request is closed: a second post is refused.
        block_on(fixture.core.on_relay(Message::Post {
            request_id: id,
            text: "again".to_owned(),
        }));
        assert!(matches!(
            fixture.drain().pop(),
            Some(Message::PostResult { ok: false, .. })
        ));
    }

    #[test]
    fn replies_ping_nobody() {
        let body = reply_body("@everyone hi", "120");
        assert_eq!(body["allowed_mentions"]["parse"], serde_json::json!([]));
        assert_eq!(body["message_reference"]["message_id"], "120");
    }

    #[test]
    fn button_dms_only_answer_the_person_who_asked() {
        let mut fixture = Fixture::new(false);
        let id = fixture.route_mention("200");
        block_on(fixture.core.on_relay(Message::RequestButtons {
            request_id: id.clone(),
            text: "Here's a summary".to_owned(),
        }));
        assert!(
            fixture
                .calls()
                .contains(&format!("dm 200 crumb-relay:approve:{id}"))
        );
        // Someone else presses: refused privately, nothing sent.
        block_on(
            fixture
                .core
                .on_press(&press("666", &format!("crumb-relay:approve:{id}"), None)),
        );
        assert!(fixture.drain().is_empty());
        assert!(fixture.calls().contains(&"answer 1 type 4".to_owned()));
        // Edit opens the form; submitting it sends `button` edit.
        block_on(
            fixture
                .core
                .on_press(&press("200", &format!("crumb-relay:edit:{id}"), None)),
        );
        assert!(fixture.calls().contains(&"answer 1 type 9".to_owned()));
        block_on(fixture.core.on_press(&press(
            "200",
            &format!("crumb-relay:edited:{id}"),
            Some("Shorter"),
        )));
        assert_eq!(
            fixture.drain(),
            vec![Message::Button {
                request_id: id.clone(),
                action: ButtonAction::Edit,
                text: Some("Shorter".to_owned()),
            }]
        );
        block_on(
            fixture
                .core
                .on_press(&press("200", &format!("crumb-relay:approve:{id}"), None)),
        );
        assert_eq!(
            fixture.drain(),
            vec![Message::Button {
                request_id: id.clone(),
                action: ButtonAction::Approve,
                text: None,
            }]
        );
        // Cancel drops the request and its DM.
        block_on(fixture.core.on_relay(Message::Cancel {
            request_id: id.clone(),
        }));
        assert!(fixture.calls().contains(&"delete dm1 dm2".to_owned()));
        block_on(
            fixture
                .core
                .on_press(&press("200", &format!("crumb-relay:approve:{id}"), None)),
        );
        assert!(fixture.drain().is_empty());
    }

    #[test]
    fn custom_ids_and_mentions_parse() {
        let id = "6f1c0a52-aaaa-4bbb";
        assert_eq!(
            parse_custom_id(&format!("crumb-relay:edited:{id}")),
            Some((Press::Edited, id))
        );
        assert_eq!(parse_custom_id("crumb-relay:launch:6f1c0a52-aaaa"), None);
        assert_eq!(parse_custom_id("other:approve:6f1c0a52-aaaa"), None);
        assert_eq!(parse_custom_id("crumb-relay:approve:bad id"), None);
        assert_eq!(strip_mention("<@900> hi <@!900>", "900"), "hi");
    }

    #[test]
    fn project_rules_read_discord_json() {
        let rules = ProjectRules::from_json(
            r#"{"owner_id":"1","servers":{"100":{"channels":["110"]},"REPLACE_WITH_SERVER_ID":{"channels":["x"]}}}"#,
        );
        assert!(rules.is_owner("1"));
        assert_eq!(rules.listed_guilds(), vec!["100".to_owned()]);
        assert!(rules.may_route(Some("100"), "110"));
        assert!(!rules.may_route(Some("100"), "111"));
        assert!(rules.may_route(None, "5"));
        assert!(rules.check_post(Some("100"), "110").is_ok());
        // Too fast after the last post.
        assert!(rules.check_post(Some("100"), "110").is_err());
        assert!(rules.check_post(Some("100"), "111").is_err());
        let empty = ProjectRules::from_json("not json");
        assert!(!empty.may_route(None, "5"));
        assert!(!empty.is_owner(""));
    }
}
