//! `crumb discord login|logout|status|setup|serve`.

use std::io::{self, BufRead, IsTerminal, Write};

use anyhow::{Context, Result, anyhow, bail};
use crumb_agent::CredentialReference;
use tokio::sync::{mpsc, watch};
use zeroize::Zeroizing;

use super::gateway::{self, ChannelObserver, Status, Update};
use super::rest::{Application, Rest, RestError};
use super::store::{self, Saved};
use super::{BotToken, DEVELOPER_PORTAL_URL, invite_permission_names, invite_url};

pub(crate) const USAGE: &str =
    "usage: crumb discord login|logout|status|setup|serve [--background]";

/// A parsed `crumb discord` command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DiscordCommand {
    Login,
    Logout,
    Status,
    Setup,
    /// Run the Gateway client in the foreground.
    Serve,
    /// Let the interactive shell start the client by itself.
    ServeBackground,
}

/// Parses the words after `crumb discord`; `None` for other commands.
///
/// # Errors
///
/// Fails on an unknown `discord` action.
pub(crate) fn parse(arguments: &[std::ffi::OsString]) -> Result<Option<DiscordCommand>> {
    let Some((group, rest)) = arguments.split_first() else {
        return Ok(None);
    };
    if group != "discord" {
        return Ok(None);
    }
    let words = rest
        .iter()
        .map(|word| {
            word.to_str()
                .context("discord arguments must be valid UTF-8")
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Some(match words.as_slice() {
        ["login"] => DiscordCommand::Login,
        ["logout"] => DiscordCommand::Logout,
        ["status"] => DiscordCommand::Status,
        ["setup"] => DiscordCommand::Setup,
        ["serve"] => DiscordCommand::Serve,
        ["serve", "--background"] => DiscordCommand::ServeBackground,
        _ => bail!("{USAGE}"),
    }))
}

/// Runs a `crumb discord` command.
///
/// # Errors
///
/// Fails when the command fails; `serve` fails on a fatal close code, so the
/// process exits non-zero.
pub(crate) fn run(command: DiscordCommand, writer: &mut dyn Write) -> Result<()> {
    match command {
        DiscordCommand::Login => login(writer),
        DiscordCommand::Logout => {
            if store::delete_token()? {
                writeln!(writer, "✓ Removed the Discord bot token from this computer")?;
            } else {
                writeln!(writer, "No Discord bot token was stored.")?;
            }
            Ok(())
        }
        DiscordCommand::Status => status(writer, None),
        DiscordCommand::Setup => setup(writer),
        DiscordCommand::Serve => serve(writer),
        DiscordCommand::ServeBackground => {
            store::set_autostart(true)?;
            writeln!(
                writer,
                "✓ The interactive shell will now hold the Discord connection as a background job.\n  Start `crumb` to bring the bot online; `/discord off` stops it. For an always-on bot, run `crumb discord serve` under systemd."
            )?;
            Ok(())
        }
    }
}

/// A single-threaded runtime for one command.
pub(crate) fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("could not start the async runtime")
}

/// Reads the token without echoing it: raw keys from a terminal, or one
/// line from standard input (`crumb discord login < token-file`).
fn read_token(writer: &mut dyn Write) -> Result<Zeroizing<String>> {
    let stdin = io::stdin();
    if !stdin.is_terminal() {
        let mut line = Zeroizing::new(String::new());
        stdin.lock().read_line(&mut line)?;
        return Ok(line);
    }
    write!(writer, "Paste the bot token (it is not shown): ")?;
    writer.flush()?;
    crossterm::terminal::enable_raw_mode()?;
    let typed = read_hidden_line();
    let _ = crossterm::terminal::disable_raw_mode();
    writeln!(writer)?;
    typed
}

fn read_hidden_line() -> Result<Zeroizing<String>> {
    use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, read};
    let mut typed = Zeroizing::new(String::new());
    loop {
        match read()? {
            Event::Key(key) if key.kind != KeyEventKind::Release => match key.code {
                KeyCode::Enter => return Ok(typed),
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    bail!("cancelled");
                }
                KeyCode::Backspace => {
                    typed.pop();
                }
                KeyCode::Char(character) => typed.push(character),
                _ => {}
            },
            Event::Paste(text) => typed.push_str(&text),
            _ => {}
        }
    }
}

fn login(writer: &mut dyn Write) -> Result<()> {
    let typed = read_token(writer)?;
    let token = BotToken::parse(&typed).context(
        "that does not look like a bot token; copy it from the Developer Portal (Bot → Reset Token)",
    )?;
    drop(typed);
    let rest = Rest::new(token.clone())?;
    let (user, application) = runtime()?.block_on(async {
        let user = rest.current_user().await?;
        // Bot users share their application's id, but ask to be sure.
        let application = rest.application().await.ok();
        Ok::<_, RestError>((user, application))
    })?;
    let saved = store::save_token(&token)?;
    let name = super::one_line(user.display_name(), 64);
    writeln!(writer, "✓ Logged in as {name} (bot {})", user.id)?;
    match saved {
        Saved::Keyring => writeln!(writer, "  The token is in the system keyring.")?,
        Saved::File => writeln!(
            writer,
            "  No keyring here, so the token is in ~/.crumb/discord/bot-token (readable by you only)."
        )?,
    }
    if application
        .as_ref()
        .is_some_and(|application| !application.message_content_enabled())
    {
        writeln!(
            writer,
            "  ⚠ Message Content Intent looks off: enable it in the Developer Portal (Bot → Privileged Gateway Intents)."
        )?;
    }
    let application_id = application.map_or(user.id, |application| application.id);
    writeln!(
        writer,
        "  Invite it to a server:\n  {}",
        invite_url(&application_id)
    )?;
    Ok(())
}

fn describe_reference(reference: &CredentialReference) -> String {
    match reference {
        CredentialReference::Keyring { .. } => "the system keyring".to_owned(),
        CredentialReference::File { path } => path.display().to_string(),
        CredentialReference::Environment { name } => format!("the {name} environment variable"),
    }
}

/// Prints `crumb discord status`; `shell` is the background job's line when
/// asked from inside the interactive shell.
///
/// # Errors
///
/// Fails only when writing fails.
pub(crate) fn status(writer: &mut dyn Write, shell: Option<String>) -> Result<()> {
    let Some(reference) = store::credential_reference() else {
        writeln!(
            writer,
            "No Discord bot token stored. Run `crumb discord setup` to create a bot, then `crumb discord login`."
        )?;
        return Ok(());
    };
    writeln!(
        writer,
        "Token: stored in {}",
        describe_reference(&reference)
    )?;
    let token = match store::load_token() {
        Ok(Some(token)) => token,
        Ok(None) => {
            writeln!(writer, "  ✗ the stored token could not be found")?;
            return Ok(());
        }
        Err(error) => {
            writeln!(writer, "  ✗ {error:#}")?;
            return Ok(());
        }
    };
    let report = Rest::new(token)
        .map_err(anyhow::Error::from)
        .and_then(|rest| {
            runtime()?
                .block_on(async {
                    let user = rest.current_user().await?;
                    let guilds = rest.guilds().await.unwrap_or_default();
                    let application = rest.application().await.ok();
                    Ok::<_, RestError>((user, guilds, application))
                })
                .map_err(anyhow::Error::from)
        });
    match report {
        Ok((user, guilds, application)) => {
            writeln!(
                writer,
                "Bot: ✓ {} ({})",
                super::one_line(user.display_name(), 64),
                user.id
            )?;
            writeln!(writer, "Servers: {}", guilds.len())?;
            for guild in &guilds {
                writeln!(
                    writer,
                    "  {} ({})",
                    super::one_line(&guild.name, 64),
                    guild.id
                )?;
            }
            let content = match application
                .as_ref()
                .map(Application::message_content_enabled)
            {
                Some(true) => "enabled",
                Some(false) => {
                    "off — enable it in the Developer Portal (Bot → Privileged Gateway Intents)"
                }
                None => "unknown",
            };
            writeln!(writer, "Message Content Intent: {content}")?;
        }
        Err(error) => writeln!(writer, "Bot: ✗ {error:#}")?,
    }
    match shell {
        Some(line) => writeln!(writer, "This shell: {line}")?,
        None => writeln!(
            writer,
            "Autostart in the interactive shell: {}",
            if store::autostart() { "on" } else { "off" }
        )?,
    }
    Ok(())
}

fn setup(writer: &mut dyn Write) -> Result<()> {
    writeln!(
        writer,
        "Crumb runs as your own Discord bot. Nothing is hosted for you: the bot is online while `crumb discord serve` (or the interactive shell) runs.

1. Create an application at {DEVELOPER_PORTAL_URL} (New Application).
2. Open Bot, press Reset Token and copy the token. Treat it like a password.
3. On the same page, under Privileged Gateway Intents, enable Message Content Intent.
4. Run `crumb discord login` and paste the token. It goes to your system keyring.
5. Open the invite link it prints and pick a server. The link asks for:
   {}.
6. Run `crumb discord serve`, or `crumb discord serve --background` to let the shell keep it online.",
        invite_permission_names()
    )?;
    if crate::device_auth::open_browser(DEVELOPER_PORTAL_URL) {
        writeln!(writer, "\nOpened the Developer Portal in your browser.")?;
    }
    Ok(())
}

fn serve(writer: &mut dyn Write) -> Result<()> {
    let token = store::load_token()?
        .ok_or_else(|| anyhow!("no Discord bot token stored; run `crumb discord login`"))?;
    let (stop_sender, stop) = watch::channel(false);
    if ctrlc::set_handler(move || {
        let _ = stop_sender.send(true);
    })
    .is_err()
    {
        writeln!(
            writer,
            "warning: Ctrl+C handling is unavailable; stop with SIGTERM"
        )?;
    }
    writeln!(writer, "Discord: starting; Ctrl+C stops.")?;
    let (sender, mut updates) = mpsc::channel(256);
    let result = runtime()?.block_on(async {
        let client = async {
            let mut observer = ChannelObserver(sender);
            gateway::run(token, stop, &mut observer).await
        };
        let log = async {
            while let Some(update) = updates.recv().await {
                let _ = writeln!(io::stdout().lock(), "{}", serve_log_line(&update));
            }
        };
        tokio::join!(client, log).0
    });
    match result {
        Ok(()) => {
            writeln!(writer, "Discord: stopped.")?;
            Ok(())
        }
        Err(fatal) => Err(anyhow!(fatal)),
    }
}

/// A `serve` log line: a time, then ids only, never names or message text.
fn serve_log_line(update: &Update) -> String {
    let what = match update {
        Update::Status(Status::Connecting) => "connecting".to_owned(),
        Update::Status(Status::Connected) => "connected".to_owned(),
        Update::Status(Status::SessionLimit(wait)) => {
            format!("session start limit reached; waiting {} s", wait.as_secs())
        }
        Update::Status(Status::Retrying { delay, reason }) => {
            format!("{reason}; reconnecting in {} s", delay.as_secs().max(1))
        }
        Update::Event(event) => event.log_line(),
    };
    format!("{} {what}", chrono::Local::now().format("%H:%M:%S"))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::{DiscordCommand, parse};

    fn words(line: &str) -> Vec<OsString> {
        line.split_whitespace().map(OsString::from).collect()
    }

    #[test]
    fn parses_discord_commands() {
        assert_eq!(
            parse(&words("discord login")).unwrap(),
            Some(DiscordCommand::Login)
        );
        assert_eq!(
            parse(&words("discord serve --background")).unwrap(),
            Some(DiscordCommand::ServeBackground)
        );
        assert_eq!(parse(&words("mcp list")).unwrap(), None);
        assert!(parse(&words("discord")).is_err());
        assert!(parse(&words("discord nope")).is_err());
    }
}
