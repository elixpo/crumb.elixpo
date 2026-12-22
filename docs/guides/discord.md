# Crumb on Discord

Crumb can be your own Discord bot. You create a Discord application, give
Crumb its token, and Crumb holds the connection from your computer or server.
There is no hosted relay: the bot is online while `crumb discord serve` runs,
or while the interactive terminal keeps it as a background job.

In this first release the bot connects, and the terminal tells you when
someone mentions it or sends it a DM. It does not reply or post yet, and
Discord messages are never sent to a model.

## Set up

`crumb discord setup` prints these steps and opens the Developer Portal.

1. At <https://discord.com/developers/applications>, choose **New Application**.
2. Open **Bot**, press **Reset Token** and copy the token. Treat it like a
   password.
3. On the same page, under **Privileged Gateway Intents**, enable
   **Message Content Intent**.
4. Run `crumb discord login` and paste the token. It is not shown as you type.
5. Open the invite link that `login` prints and choose a server.
6. Run `crumb discord serve`, or `crumb discord serve --background` to let the
   interactive terminal keep the bot online.

`crumb discord status` checks the token, lists the servers and says whether
Message Content looks enabled.

## Intents and permissions

Crumb connects with the `GUILDS`, `GUILD_MESSAGES`, `DIRECT_MESSAGES` and
`MESSAGE_CONTENT` intents. Message Content is privileged: if it is off, Discord
refuses the connection and Crumb stops with "enable Message Content Intent in
the Developer Portal". A bot in fewer than 100 servers needs no verification
for it.

The invite link asks for View Channels, Send Messages, Send Messages in
Threads, Create Public Threads, Read Message History and Embed Links
(permissions integer `309237730304`). Later releases use them to reply in
threads.

## Privacy

- The token goes to the system keyring. Where there is none, it goes to
  `~/.crumb/discord/bot-token`, readable by you only. `~/.crumb/settings.json`
  records only where it is. The token is never logged or shown, and agent
  commands cannot read the file.
- Crumb talks only to Discord. Nothing goes to Crumb's servers or anywhere else.
- Notices keep the last 20 mentions and DMs in memory while the terminal runs,
  and nothing is written to disk. `serve` logs ids, never names or message text.

## In the terminal

With a token stored, `/discord on` starts the connection as a background job
and keeps starting it with every terminal; `/discord off` stops it. The job
starts after the prompt is up and never slows startup. It is listed in `/jobs`.

When someone mentions the bot or sends it a DM, the prompt shows a
`Discord ●` badge, and the next output prints a line such as:

```text
Discord: @alice mentioned Crumb in #general — "can you look at the failing build?"
```

`/discord recent` lists the recent ones with their ids. Connection problems
give one quiet notice each, and the terminal keeps working. Set
`CRUMB_DISCORD=0` to keep the job off for a session.

## Always on, with systemd

To keep the bot online on a server or a Raspberry Pi, log in once as the user
that runs it (without a keyring the token goes to the owner-only file), then
add a user service:

```ini
# ~/.config/systemd/user/crumb-discord.service
[Unit]
Description=Crumb Discord bot
After=network-online.target
Wants=network-online.target

[Service]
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
