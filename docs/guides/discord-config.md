# Configuring the Discord bot: `.crumb/discord.json`

Crumb ships a Discord bot. You create your own Discord application, store
its token with `crumb discord login`, invite it to your server and run it
with `crumb discord serve`. This file decides where the bot may act and
what it does there.

Start from the template:

```sh
crumb discord init                       # writes .crumb/discord.json with placeholders
crumb discord init --owner 111111111111111111 \
  --server 222222222222222222 --channel 333333333333333333
crumb discord init --force               # replace the file; the old one becomes discord.json.bak
```

The template is [`docs/examples/discord.json`](../examples/discord.json).
It starts safe: replies are drafts, nothing posts on its own, nobody else
can trigger the bot, and no connectors are available.

```json
{
  "owner_id": "REPLACE_WITH_YOUR_USER_ID",
  "connectors": [],
  "servers": {
    "REPLACE_WITH_SERVER_ID": {
      "channels": ["REPLACE_WITH_CHANNEL_ID"],
      "allowed_users": [],
      "auto_post": {
        "REPLACE_WITH_CHANNEL_ID": false
      },
      "rules": [
        {
          "name": "draft-on-mention",
          "trigger": "mention",
          "action": "draft_reply"
        },
        {
          "name": "daily-digest",
          "trigger": { "schedule": { "daily": "09:00", "tz": "UTC" } },
          "action": {
            "digest": {
              "channels": ["REPLACE_WITH_CHANNEL_ID"],
              "to": "owner_dm",
              "since": "24h"
            }
          }
        }
      ]
    }
  }
}
```

Every `REPLACE_WITH_…` value must be replaced with a real id before the bot
uses the file. JSON has no comments, so the explanations live here.

## Safety first

- **Only you edit this file.** The model cannot change it: the workspace
  write tool refuses paths under `.crumb`, and turns started from Discord
  get no write tools at all. Nothing in a Discord message can change rules,
  permissions or connectors.
- **Drafts are the default.** A reply goes to you as a draft with Approve,
  Edit and Reject buttons that only you can press. You can also approve it in
  the terminal or in VS Code.
- **Auto-posting is per channel, and capped.** You switch it on yourself,
  one channel at a time, and each channel has a daily cap and a minimum gap
  between posts.
- **No mass pings.** Posts are sent with no allowed mentions, so the bot
  never pings `@everyone`, `@here` or roles.
- **The bot token is never in this file.** `crumb discord login` keeps it in
  your keyring (or a private file). Don't paste it here.
- The file is written with mode 0600 on Unix. It holds ids, not secrets, but
  it describes what your bot does, so keep it private.

## Finding ids

Discord ids are 17 to 20 digit numbers. Always write them as strings, in
quotes: `"222222222222222222"`.

1. In Discord, open **User Settings → Advanced** and turn on **Developer
   Mode**.
2. **Your user id:** right-click your own name (in a member list or on a
   message) and choose **Copy User ID**.
3. **Server id:** right-click the server icon and choose **Copy Server ID**.
4. **Channel id:** right-click the channel and choose **Copy Channel ID**.
   For a thread, right-click the thread.

## Top-level keys

### `owner_id`

- **Type:** string (a Discord user id). **Default:** the owner of the Discord
  application, read from Discord when the bot starts.
- The owner is the only person who can approve drafts, and the only person
  who can trigger the bot unless you allow others below. Every turn runs with
  the owner's Crumb: its permissions, memory and connectors.
- Set it when the application belongs to a team, or when you want to be
  explicit.

### `draft_ttl_hours`

- **Type:** whole number. **Default:** `24`. Kept between 1 and 168 (a week).
- How long a draft waits for your decision before it expires. Not in the
  template; add it if you need it.

### `connectors`

- **Type:** list of connector ids, such as `["github"]`. **Default:** `[]`,
  meaning none.
- The connectors that turns started from Discord may use. Use the ids that
  `crumb mcp` lists, plus `github` for the built-in GitHub connector. A
  connector must also be signed in. Only its read-only tools are offered,
  because nobody is at the terminal to approve a write.

### `servers`

- **Type:** object whose keys are server ids. **Default:** `{}`.
- The bot only reads and posts in servers listed here. A server that isn't
  listed is refused. The settings below go inside one server's entry.

## Per-server keys

### `channels`

- **Type:** list of channel ids. **Default:** `[]`.
- The channels the bot's tools may read and post in. An empty list allows
  every channel in the server. A thread is allowed when the thread itself or
  its parent channel is listed.

### `allowed_users`

- **Type:** list of user ids. **Default:** `[]`, meaning only the owner.
- Members who may trigger the bot in this server by mentioning it, and by
  direct message. Their messages still run as the owner's Crumb, and replies
  are still drafts for the owner unless the channel auto-posts.

### `auto_post`

- **Type:** object whose keys are channel ids. Each value is `false`, `true`,
  or limits. **Default:** `{}`, meaning drafts everywhere.
- `false` keeps drafts. `true` posts replies in that channel without a draft,
  with the default limits. Limits switch it on with your own caps:

  ```json
  "auto_post": {
    "333333333333333333": { "daily_cap": 5, "min_interval_seconds": 120 }
  }
  ```

  - `daily_cap`: posts per channel per UTC day. Default `10`, at most `200`.
    `0` keeps the channel on drafts.
  - `min_interval_seconds`: the shortest gap between two posts in the
    channel. Default `60`.
- Direct messages never auto-post.

### `rules`

- **Type:** list of rules. **Default:** `[]`.
- A rule says what the bot does when something happens in this server.
  Without any rule, a mention from an allowed user becomes a turn whose reply
  is a draft. Rules are checked in order; the first one that matches wins.
  A rule with a mistake is reported and skipped, and the others still load.

Each rule has these keys:

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `name` | string, 1 to 64 characters | `<server>/*#<index>` | A unique name. Required for `schedule` rules, so the last run is remembered. |
| `trigger` | string or object | required | What makes the rule fire. |
| `action` | string or object | required | What the bot does. |
| `from` | `"allowed"` or `"anyone"` | `"allowed"` | Whose messages fire it: the owner and `allowed_users`, or any human member. Bots never fire rules. |
| `cooldown` | duration | `"5m"` | The shortest gap between two firings of this rule in one channel. |
| `daily_cap` | whole number, 1 to 500 | `20` | Firings of this rule per UTC day. |
| `continue` | `true` or `false` | `false` | Keep checking later rules after this one fires. |

`from`, `cooldown`, `daily_cap` and `continue` don't apply to `schedule`
rules.

Durations are a whole number followed by `s`, `m`, `h` or `d`, such as
`"90s"`, `"5m"`, `"24h"` or `"7d"`. The longest is 30 days.

#### Triggers

A trigger is either a name or an object with exactly one key.

- `mention`, written `"mention"`: the bot is mentioned.
  `{"mention": {"from": ["<user id>"]}}` narrows it to those authors.
- `keyword`, written `{"keyword": ["deploy", "release notes"]}`: any of
  these words or phrases appears as whole words, ignoring case. 1 to 50
  entries, each made of letters, digits, `_` and spaces.
- `new_thread`, written `"new_thread"`: a thread is created.
- `schedule`, written `{"schedule": {...}}`: a time, for digests only.
  Use exactly one of `daily` or `weekly`, plus an optional `tz`:
  - `daily`: `"09:00"` (24-hour clock);
  - `weekly`: `"mon 09:00"`;
  - `tz`: `"UTC"` (the default) or a fixed offset such as `"+05:30"`. Fixed
    offsets don't follow daylight saving time. Cron expressions are not
    supported.

#### Actions

An action is either a name or an object with exactly one key.

- `draft_reply`: Crumb writes a reply and sends it to you as a draft. The
  safe choice.
- `reply`: Crumb writes a reply. It is posted if the channel auto-posts,
  and is a draft otherwise.
- `summarize_to`, written `{"summarize_to": {"channel": "<channel id>"}}`:
  a summary of the thread or recent messages goes to the `channel` given,
  posted or drafted like `reply`.
- `notify_only`: you get a notice in the terminal; no turn runs.
- `digest`, written `{"digest": {...}}`: a digest of several channels.
  It goes with a `schedule` trigger, and only with one:
  - `channels`: the channel ids to cover (at least one);
  - `to`: a channel id, or `"owner_dm"` to send it to you by direct message;
  - `since`: how far back to look, as a duration. Default `"24h"`.

#### Examples

Draft a reply whenever the bot is mentioned:

```json
{ "name": "draft-on-mention", "trigger": "mention", "action": "draft_reply" }
```

Tell yourself when anyone mentions an outage, at most every ten minutes:

```json
{
  "name": "outage-watch",
  "trigger": { "keyword": ["outage", "down"] },
  "action": "notify_only",
  "from": "anyone",
  "cooldown": "10m"
}
```

A weekly digest on Monday morning, India time:

```json
{
  "name": "weekly-digest",
  "trigger": { "schedule": { "weekly": "mon 09:30", "tz": "+05:30" } },
  "action": {
    "digest": { "channels": ["333333333333333333"], "to": "owner_dm", "since": "7d" }
  }
}
```

## Checking your file

The file must be plain JSON. Run it through `python3 -m json.tool
.crumb/discord.json` or `jq . .crumb/discord.json` to catch a missing comma.
Ids must be quoted strings of digits, and a file that still has a
`REPLACE_WITH_…` placeholder is refused with a message that names it.
