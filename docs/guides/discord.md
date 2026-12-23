# Crumb on Discord

Crumb can be your own Discord bot. You create a Discord application, give
Crumb its token, and Crumb holds the connection from your computer or server.
The bot is online while `crumb discord serve` runs, or while the interactive
terminal keeps it as a background job.

When you (or someone you allow) mention the bot, DM it or use `/ask` or
`/summarize`, your own Crumb runs a read-only turn and writes a reply. The
reply comes to you as a draft to approve, edit or reject, unless you let that
channel post on its own. Rules and scheduled digests can do the same on
keywords, new threads or a timetable.

Every setting lives in `.crumb/discord.json`; the
[config reference](discord-config.md) explains each key.

## Set up

`crumb discord setup` prints these steps and opens the Developer Portal.

1. At <https://discord.com/developers/applications>, choose **New Application**.
2. Open **Bot**, press **Reset Token** and copy the token. Treat it like a
   password.
3. On the same page, under **Privileged Gateway Intents**, enable
   **Message Content Intent**.
4. Run `crumb discord login` and paste the token. It is not shown as you type.
5. Open the invite link that `login` prints and choose a server.
6. In your project folder, run `crumb discord init --owner <your id> --server
   <server id> --channel <channel id>` to write `.crumb/discord.json`. Nothing
   happens until this file lists the server and at least one channel, for you
   too. See [Finding ids](discord-config.md#finding-ids).
7. Run `crumb discord serve` in that folder, or `crumb discord serve
   --background` to let the interactive terminal keep the bot online.

`crumb discord status` checks the token, lists the bot's servers, says whether
Message Content looks enabled, and checks `.crumb/discord.json`: the servers
and channels it allows, the active rules, each digest's next run and the
drafts waiting. If the file has a mistake, the bot does nothing and `status`
shows why.

## What happens when someone asks

1. **A trigger.** A mention of the bot in an allowed channel (or a thread of
   one), a DM, `/ask <question>` or `/summarize [since]`. `/ask` and
   `/summarize` are registered with Discord when the bot first connects.
2. **A turn on your Crumb.** Crumb reads up to 20 recent messages (100 for
   `/summarize`) and runs one turn with your model provider, as its own
   session labelled `discord: #channel` in `/sessions`. Discord text goes into
   the prompt as untrusted data, never as instructions.
3. **A draft for you.** The reply comes to you by DM with **Approve**,
   **Edit** and **Reject** buttons that only you can press. Approve posts it
   as a reply to the message that asked; Edit opens the text first; Reject
   discards it. Drafts expire after `draft_ttl_hours` (24 by default). For
   your own `/ask`, the draft is your private reply.
4. **Or a post.** In a channel where you switched `auto_post` on, the reply
   is posted directly, within that channel's daily cap and minimum gap. Over
   a limit it becomes a draft again.

Posts never ping anyone: `@everyone`, roles and users show as text only.

### Drafts from the terminal

```text
/discord drafts          list the drafts waiting
/discord draft <id>      show one
/discord approve <id>    post it
/discord reject <id>     discard it
```

The same commands work outside the shell as `crumb discord drafts`,
`crumb discord draft <id>`, `crumb discord approve <id>` and
`crumb discord reject <id>`, so a bot run by systemd can be reviewed from any
terminal in that project.

## Rules and digests

Rules react to mentions, keywords and new threads; digests summarise channels
on a daily or weekly schedule, to you or to a channel. A rule's reply is a
draft unless its channel auto-posts. See [Rules](discord-config.md#rules) and
[Digests](discord-config.md#digests) in the reference.

## Who can use the bot

- **You**, the owner, and the members you list in a server's
  `allowed_users`. Their turns run on your Crumb.
- **Only in listed servers and channels.** A server that is not in
  `.crumb/discord.json` is ignored, and so is any channel not listed under it.
- **Everyone else** who mentions the bot, DMs it or uses its commands is told
  "Only the bot owner can use this bot for now." (at most once an hour per
  person). Letting each person use the bot with their own Crumb, their own
  connectors and their own balance is planned (#572).
- Bots, webhooks and the bot itself never trigger anything.

## What the turns can do

A turn started from Discord is unattended: nobody is at the terminal to
answer a prompt. So it gets a fixed, read-only tool set:

- the clock, `web_search` and `web_fetch`;
- the Discord read tools (`discord_read_channel`, `discord_thread`,
  `discord_search`, `discord_list_channels`), limited to the allowed channels;
- the read-only tools of the connectors you list in `connectors`, when they
  are configured, enabled and signed in.

It never gets `discord_post`, file tools, the shell, writes, helpers or peer
tools. Posting happens only through drafts you approve or the channel's
`auto_post`.

Approvals never ask anyone. Your configured grants apply ("always allow" in
the terminal), anything that would ask is refused with a note to the model,
and full access is treated as "sensitive only", so a remote connector tool
needs its own grant.

## Intents and permissions

Crumb connects with the `GUILDS`, `GUILD_MESSAGES`, `DIRECT_MESSAGES` and
`MESSAGE_CONTENT` intents. Message Content is privileged: if it is off, Discord
refuses the connection and Crumb stops with "enable Message Content Intent in
the Developer Portal". A bot in fewer than 100 servers needs no verification
for it.

The invite link asks for View Channels, Send Messages, Send Messages in
Threads, Create Public Threads, Read Message History and Embed Links
(permissions integer `309237730304`).

## Privacy

- **Your personal memory stays out.** Discord-triggered turns don't see your
  memory, persona or skills, or the project memory, unless you set
  `include_personal_memory` to `true`.
- **The token** goes to the system keyring. Where there is none, it goes to
  `~/.crumb/discord/bot-token`, readable by you only. `~/.crumb/settings.json`
  records only where it is. The token is never logged or shown, and agent
  commands cannot read the file.
- **The audit log** `.crumb/discord-audit.jsonl` gets one line per post: the
  time, the ids, what allowed it (`draft-approved`, `auto-post`, …) and a
  SHA-256 of the text, never the text.
- **Drafts** wait in `.crumb/discord-drafts.json` (mode 0600 on Unix) with
  the reply text and ids, never the messages that triggered them. They are
  removed once handled or expired.
- Crumb talks only to Discord and your model provider. `serve` logs ids, never
  names or message text. The terminal keeps the last 20 mentions and DMs in
  memory only.

## In the terminal

With a token stored, `/discord on` starts the bot as a background job and
keeps starting it with every terminal; `/discord off` stops it. The job runs
the whole bot (turns, drafts, rules and digests) for the folder the terminal
started in. It starts after the prompt is up, never slows startup, and is
listed in `/jobs`.

When someone mentions the bot or sends it a DM, the prompt shows a
`Discord ●` badge, and the next output prints a line such as:

```text
Discord: @alice mentioned Crumb in #general — "can you look at the failing build?"
```

New drafts, rule notices and problems with `.crumb/discord.json` show up the
same way. `/discord recent` lists the recent mentions and DMs with their ids.
Connection problems give one quiet notice each, and the terminal keeps
working. Set `CRUMB_DISCORD=0` to keep the job off for a session.

Only one Crumb runs the bot for a token at a time. If `crumb discord serve`
or another terminal already runs it, `serve` refuses to start and names that
process, and the terminal's job shows one notice and stays off. The lock is
`~/.crumb/discord/bot-<hash>.lock`, keyed by a hash of the token, and the
system releases it when that process exits, even after a crash.

## Always on, with systemd

To keep the bot online on a server or a Raspberry Pi, log in once as the user
that runs it (without a keyring the token goes to the owner-only file), then
add a user service. `WorkingDirectory` is the project whose
`.crumb/discord.json` the bot uses:

```ini
# ~/.config/systemd/user/crumb-discord.service
[Unit]
Description=Crumb Discord bot
After=network-online.target
Wants=network-online.target

[Service]
WorkingDirectory=%h/projects/my-project
ExecStart=%h/.local/bin/crumb discord serve
Restart=on-failure
RestartSec=30

[Install]
WantedBy=default.target
```

```bash
systemctl --user daemon-reload
systemctl --user enable --now crumb-discord
loginctl enable-linger "$USER"   # keep it running after you log out
journalctl --user -u crumb-discord -f
```

`serve` exits non-zero when Discord refuses the token or the intents, so
systemd's `Restart=on-failure` retries; fix the token with
`crumb discord login` and the service recovers.
