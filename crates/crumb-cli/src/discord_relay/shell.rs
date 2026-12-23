//! Wiring the relay roles into the shell, `crumb discord serve` and
//! `crumb acp`.
//!
//! - The user role starts on its own thread once the first prompt is up
//!   (`discord.receive`), or with `crumb acp`, where nobody can answer a
//!   consent question, so unknown bots are refused. VS Code approvals come
//!   later (see [`start_user_role`]).
//! - The bot role runs next to the Gateway client wherever it runs
//!   (`discord.relay`), see [`bot_role`].
//! - Consent questions and new drafts are asked between commands
//!   ([`prompt_pending`]); `/discord bots` and `/discord drafts` manage
//!   them at any time.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Once, PoisonError};

use anyhow::Result;
use tokio::sync::watch;

use super::RelaySettings;
use super::bot::{self, BotLink, ProjectRules, Report};
use super::client::RelayStatus;
use super::consent::{AllowList, AllowedBot, consent_answer};
use super::turns::IsolatedTurns;
use super::user::{
    self, ConsentRequest, Decision, DraftView, UserCore, UserInput, UserLink, UserSink,
};
use crate::discord::BotToken;
use crate::discord::rest::Rest;

#[derive(Default)]
struct State {
    link: Option<UserLink>,
    stop: Option<watch::Sender<bool>>,
    interactive: bool,
    status: String,
    consent: VecDeque<ConsentRequest>,
    drafts: BTreeMap<String, DraftView>,
    /// Drafts already offered at a prompt.
    offered: BTreeSet<String>,
    failures_shown: BTreeSet<&'static str>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));
static USER_ROLE: Once = Once::new();

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One notice per failure kind for the life of the process.
fn notice_once(kind: &'static str, text: String) {
    if state().failures_shown.insert(kind) {
        crate::discord::shell::push_notice(text);
    }
}

/// A status or fatal report, as one quiet notice per kind.
fn report_notice(role: &'static str, report: &Report) -> Option<(&'static str, String)> {
    match report {
        Report::Status(RelayStatus::Retrying { reason, .. }) => Some((
            if role == "bot" {
                "bot-retry"
            } else {
                "user-retry"
            },
            format!(
                "Discord relay: {}; reconnecting in the background",
                super::shown(reason, 80)
            ),
        )),
        Report::Stopped(fatal) if !fatal.is_quiet() => Some((
            if role == "bot" {
                "bot-fatal"
            } else {
                "user-fatal"
            },
            format!("Discord relay stopped: {fatal}"),
        )),
        _ => None,
    }
}

/// Where the user role's output goes in the shell.
struct ShellSink;

impl UserSink for ShellSink {
    fn consent(&self, request: ConsentRequest) {
        let interactive = {
            let mut state = state();
            state.consent.push_back(request);
            state.interactive
        };
        if interactive {
            crate::discord::shell::push_notice(
                "Discord: a bot wants to send you mentions; you'll be asked after your next command (or `/discord bots`)"
                    .to_owned(),
            );
        }
    }

    fn draft(&self, view: DraftView) {
        let origin = view.origin.clone();
        state().drafts.insert(view.request_id.clone(), view);
        crate::discord::shell::push_notice(format!(
            "Discord: a reply to {origin} is waiting for your approval (`/discord drafts`)"
        ));
    }

    fn draft_closed(&self, request_id: &str) {
        let mut state = state();
        state.drafts.remove(request_id);
        state.offered.remove(request_id);
    }

    fn notice(&self, text: String) {
        crate::discord::shell::push_notice(text);
    }

    fn report(&self, report: Report) {
        match &report {
            Report::Status(RelayStatus::Connected) => "connected".clone_into(&mut state().status),
            Report::Status(RelayStatus::Connecting) => {
                "connecting".clone_into(&mut state().status);
            }
            Report::Status(RelayStatus::Retrying { delay, .. }) => {
                state().status = format!("reconnecting in {} s", delay.as_secs().max(1));
            }
            Report::Stopped(fatal) => state().status = format!("stopped: {fatal}"),
        }
        if let Some((kind, text)) = report_notice("user", &report) {
            notice_once(kind, text);
        }
    }
}

/// Starts the user role once per process when `discord.receive` is on.
/// Returns at once; settings, keyring and network are touched on the role's
/// own thread. `interactive` is false for `crumb acp`.
///
/// TODO(vscode): the editor side (#530) should get drafts and consent
/// questions through ACP extension methods; until then `crumb acp` refuses
/// unknown bots and approves only through Discord buttons.
pub(crate) fn start_user_role(place: &'static str, interactive: bool) {
    USER_ROLE.call_once(|| {
        if disabled_by_environment() {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("crumb-discord-relay".to_owned())
            .spawn(move || run_user_role(place, interactive));
        drop(spawned);
    });
}

fn disabled_by_environment() -> bool {
    std::env::var("CRUMB_DISCORD").is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        )
    })
}

fn run_user_role(place: &'static str, interactive: bool) {
    let settings = RelaySettings::load();
    if !settings.receive {
        return;
    }
    let url = match settings.socket_url() {
        Ok(url) => url,
        Err(reason) => {
            notice_once("user-url", format!("Discord relay: {reason}"));
            return;
        }
    };
    let Ok(workspace) = std::env::current_dir() else {
        return;
    };
    let Ok(runtime) = crate::discord::command::runtime() else {
        return;
    };
    let core = UserCore::new(AllowList::load(), interactive, settings.approve_in_discord);
    let (stop_sender, stop) = watch::channel(false);
    let (link, task) = user::start(
        url,
        core,
        place,
        Arc::new(IsolatedTurns::new(workspace)),
        Arc::new(ShellSink),
        stop,
    );
    {
        let mut state = state();
        state.link = Some(link);
        state.stop = Some(stop_sender);
        state.interactive = interactive;
        "starting".clone_into(&mut state.status);
    }
    runtime.block_on(task);
    let mut state = state();
    state.link = None;
    state.stop = None;
}

/// The bot role for a Gateway client, when `discord.relay` is on: the link
/// to feed Gateway updates into, and the future to run next to the client.
/// `None` when routing is off or cannot start; the reason is reported once.
pub(crate) fn bot_role(
    token: BotToken,
    stop: watch::Receiver<bool>,
    report: Box<dyn FnMut(Report) + Send>,
) -> Option<(BotLink, impl Future<Output = ()>)> {
    let settings = RelaySettings::load();
    if !settings.relay {
        return None;
    }
    let url = match settings.socket_url() {
        Ok(url) => url,
        Err(reason) => {
            notice_once("bot-url", format!("Discord relay: {reason}"));
            return None;
        }
    };
    let workspace = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let rules = Arc::new(ProjectRules::load(&workspace));
    let rest = Rest::new(token).ok()?;
    Some(bot::start(rest, url, rules, stop, report))
}

/// The shell's report handler for the bot role: one quiet notice per kind.
pub(crate) fn shell_bot_report() -> Box<dyn FnMut(Report) + Send> {
    Box::new(|report: Report| {
        if let Some((kind, text)) = report_notice("bot", &report) {
            notice_once(kind, text);
        }
    })
}

/// A `serve` log line for a bot-role report: no names, text or tokens.
pub(crate) fn serve_log_line(report: &Report) -> String {
    let what = match report {
        Report::Status(RelayStatus::Connecting) => "relay connecting".to_owned(),
        Report::Status(RelayStatus::Connected) => "relay connected".to_owned(),
        Report::Status(RelayStatus::Retrying { delay, reason }) => format!(
            "relay: {reason}; reconnecting in {} s",
            delay.as_secs().max(1)
        ),
        Report::Stopped(fatal) => format!("relay stopped: {fatal}"),
    };
    format!("{} {what}", chrono::Local::now().format("%H:%M:%S"))
}

/// Reads one answer line from the terminal.
fn read_answer() -> Option<String> {
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).ok()?;
    Some(line)
}

/// Asks waiting consent questions, then offers new drafts, between
/// commands in an interactive shell. Nothing happens without a terminal.
///
/// # Errors
///
/// Fails when writing fails.
pub(crate) fn prompt_pending(writer: &mut dyn Write) -> Result<()> {
    if !std::io::stdin().is_terminal() {
        return Ok(());
    }
    loop {
        let Some(request) = state().consent.pop_front() else {
            break;
        };
        write!(writer, "◆ Discord: {} ", request.question)?;
        writer.flush()?;
        let allow = read_answer().is_some_and(|answer| consent_answer(&answer));
        send(UserInput::Consent {
            bot_user_id: request.bot_user_id,
            allow,
        });
        writeln!(
            writer,
            "{}",
            if allow {
                "  Allowed; `/discord bots remove <id>` takes it back."
            } else {
                "  Not allowed; its mentions were dropped."
            }
        )?;
    }
    let fresh: Vec<DraftView> = {
        let mut state = state();
        let views: Vec<DraftView> = state
            .drafts
            .values()
            .filter(|view| !view.in_discord)
            .cloned()
            .collect();
        views
            .into_iter()
            .filter(|view| state.offered.insert(view.request_id.clone()))
            .collect()
    };
    for view in fresh {
        offer_draft(&view, writer)?;
    }
    Ok(())
}

fn offer_draft(view: &DraftView, writer: &mut dyn Write) -> Result<()> {
    writeln!(
        writer,
        "◆ Discord: your Crumb drafted a reply to {}:",
        view.origin
    )?;
    for line in crate::sanitize_terminal_text(&view.text, false).lines() {
        writeln!(writer, "  │ {line}")?;
    }
    write!(writer, "  [a]pprove, [e]dit, [r]eject, or [L]ater? ")?;
    writer.flush()?;
    let answer = read_answer().unwrap_or_default();
    let decision = match answer.trim().to_ascii_lowercase().as_str() {
        "a" | "approve" => Some(Decision::Approve),
        "r" | "reject" => Some(Decision::Reject),
        "e" | "edit" => {
            write!(writer, "  New reply (one line): ")?;
            writer.flush()?;
            let text = read_answer().unwrap_or_default();
            Some(Decision::Edit(text.trim().to_owned()))
        }
        _ => None,
    };
    match decision {
        Some(decision) => {
            send(UserInput::Decision {
                request_id: view.request_id.clone(),
                decision,
            });
        }
        None => writeln!(writer, "  Later: `/discord drafts` lists it.")?,
    }
    Ok(())
}

fn send(input: UserInput) -> bool {
    let link = state().link.clone();
    link.is_some_and(|link| link.send(input))
}

/// The status line for `/discord`.
pub(crate) fn status_line() -> String {
    let settings = RelaySettings::load();
    let state = state();
    let receive = if state.link.is_some() {
        format!("receiving ({})", state.status)
    } else if settings.receive {
        "receiving is on; starts with the next shell".to_owned()
    } else {
        "receiving off (`discord.receive`)".to_owned()
    };
    format!(
        "relay: {receive} · bot routing {} · {} draft(s) waiting",
        if settings.relay { "on" } else { "off" },
        state.drafts.len()
    )
}

/// Runs `/discord bots …`, `/discord drafts`, `/discord approve|edit|reject
/// …`. `Ok(false)` when `words` is not one of them.
///
/// # Errors
///
/// Fails when writing or saving the settings fails.
pub(crate) fn handle_command(words: &[&str], writer: &mut dyn Write) -> Result<bool> {
    match words {
        ["bots"] => list_bots(writer)?,
        ["bots", "allow", id, label @ ..] => {
            let Some(bot) = AllowedBot::new(id, &label.join(" ")) else {
                writeln!(writer, "A bot id is a Discord id (digits).")?;
                return Ok(true);
            };
            let mut list = AllowList::load();
            if list.allow(bot) {
                list.save()?;
                send(UserInput::AllowList(list));
                writeln!(writer, "◆ Allowed bot {id}: its mentions reach your Crumb.")?;
            } else {
                writeln!(writer, "Bot {id} is already allowed (or the list is full).")?;
            }
        }
        ["bots", "remove", id] => {
            let mut list = AllowList::load();
            if list.remove(id) {
                list.save()?;
                send(UserInput::AllowList(list));
                writeln!(writer, "◆ Removed bot {id}.")?;
            } else {
                writeln!(writer, "Bot {id} is not on the list.")?;
            }
        }
        ["drafts"] => list_drafts(writer)?,
        ["approve", which] => decide(which, Decision::Approve, writer)?,
        ["reject", which] => decide(which, Decision::Reject, writer)?,
        ["edit", which, text @ ..] if !text.is_empty() => {
            decide(which, Decision::Edit(text.join(" ")), writer)?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn list_bots(writer: &mut dyn Write) -> Result<()> {
    let list = AllowList::load();
    if list.bots().is_empty() {
        writeln!(writer, "No bots may send you mentions yet.")?;
    }
    for bot in list.bots() {
        writeln!(
            writer,
            "  {}  {}  added {}",
            bot.bot_user_id,
            super::shown(&bot.label, 64),
            bot.added_at
        )?;
    }
    writeln!(
        writer,
        "usage: /discord bots [allow <bot id> [label] | remove <bot id>]"
    )?;
    Ok(())
}

fn list_drafts(writer: &mut dyn Write) -> Result<()> {
    let drafts: Vec<DraftView> = state().drafts.values().cloned().collect();
    if drafts.is_empty() {
        writeln!(writer, "No Discord drafts are waiting.")?;
    }
    for (index, view) in drafts.iter().enumerate() {
        writeln!(
            writer,
            "{}. reply to {}{}",
            index + 1,
            view.origin,
            if view.in_discord {
                " (buttons sent in Discord)"
            } else {
                ""
            }
        )?;
        for line in crate::sanitize_terminal_text(&view.text, false).lines() {
            writeln!(writer, "   │ {line}")?;
        }
    }
    if !drafts.is_empty() {
        writeln!(
            writer,
            "usage: /discord approve <n> | edit <n> <text> | reject <n>"
        )?;
    }
    Ok(())
}

fn decide(which: &str, decision: Decision, writer: &mut dyn Write) -> Result<()> {
    let request_id = which
        .parse::<usize>()
        .ok()
        .and_then(|number| state().drafts.keys().nth(number.checked_sub(1)?).cloned());
    let Some(request_id) = request_id else {
        writeln!(writer, "No draft {which}; `/discord drafts` lists them.")?;
        return Ok(());
    };
    if send(UserInput::Decision {
        request_id,
        decision,
    }) {
        writeln!(writer, "◆ Sent.")?;
    } else {
        writeln!(writer, "The Discord relay isn't running.")?;
    }
    Ok(())
}

/// Stops the user role, for `/discord off`.
pub(crate) fn stop_user_role() {
    if let Some(stop) = state().stop.take() {
        let _ = stop.send(true);
    }
}
