# Discord rules and digests

> This page covers rules and digests for the self-hosted Discord bot
> (`crumb discord serve`). It will merge into the main Discord guide when
> that lands.

Rules tell your bot what to do when something happens in a channel: a
mention, a keyword, a new thread. Digests summarise channels on a schedule.
Both are written by you in the project's `.crumb/discord.json`. The model
can never create or change a rule.

Rules and digests only run while `crumb discord serve` (or the `/jobs`
background job) is running.

## Where rules live

Rules sit next to the other per-server and per-channel settings:

```json
{
  "servers": {
    "111111111111111111": {
      "rules": [
        { "trigger": "new_thread", "action": "notify_only" }
      ],
      "channels": {
        "222222222222222222": {
          "auto_post": false,
          "rules": [
            {
              "name": "deploy-help",
              "trigger": { "keyword": ["deploy", "build failed"] },
              "action": "draft_reply"
            }
          ]
        }
      }
    }
  }
}
```

- `servers.<id>.channels.<id>.rules` apply to one channel and to threads in it.
- `servers.<id>.rules` apply to every channel in the server.
- Ids are Discord ids written as strings.

## How rules are evaluated

1. The channel's rules come first, in file order, then the server-wide rules.
2. The first rule that matches wins. Add `"continue": true` to a rule to keep
   evaluating the rules after it.
3. A rule that matches but is held back by its cooldown or daily cap still
   counts as the match, so a later catch-all rule does not fire in its place.
4. If a mention matches no rule, the bot's normal mention handling applies: a
   draft reply for you.
5. Direct messages are never matched against rules.

## A rule

```json
{
  "name": "deploy-help",
  "trigger": { "keyword": ["deploy"] },
  "action": "reply",
  "from": "allowed",
  "cooldown": "5m",
  "daily_cap": 20,
  "continue": false
}
```

| Key         | Required | Meaning                                                                          |
| ----------- | -------- | -------------------------------------------------------------------------------- |
| `trigger`   | yes      | What makes the rule fire (below).                                                |
| `action`    | yes      | What it does (below).                                                            |
| `name`      | no       | Shown in status and the audit log. Required for schedule rules. Must be unique.  |
| `from`      | no       | `"allowed"` (default): you and the server's `allowed_users`. `"anyone"`: any human member. |
| `cooldown`  | no       | Minimum time between firings in one channel. Default `5m`. `30s`, `5m`, `2h`, `1d`; at most `30d`. |
| `daily_cap` | no       | Most firings per UTC day, 1 to 500. Default `20`.                               |
| `continue`  | no       | `true` to keep evaluating later rules after this one fires. Default `false`.    |

Any other key is an error.

### Triggers

| Trigger                                   | Fires when                                                       |
| ----------------------------------------- | ---------------------------------------------------------------- |
| `"mention"`                               | The bot is mentioned.                                            |
| `{"mention": {"from": ["<user id>"]}}`    | The bot is mentioned by one of these users.                      |
| `{"keyword": ["deploy", "build failed"]}` | A message contains one of these, as whole words, ignoring case.  |
| `"new_thread"`                            | A thread is created in the channel.                              |
| `{"schedule": {...}}`                     | A digest is due (see [Digests](#digests)).                       |

Keywords match whole words: `deploy` matches "Deploy now!" but not
"redeployed" or "deployment". A phrase like `build failed` matches those two
words next to each other. Keywords may contain only letters, digits, `_` and
spaces.

### Actions

| Action                                  | What it does                                                                       |
| --------------------------------------- | ---------------------------------------------------------------------------------- |
| `"draft_reply"`                         | Runs a read-only turn and sends you the reply as a draft to approve, edit or reject. |
| `"reply"`                               | The same, but posts directly if the channel has `"auto_post": true`; otherwise a draft. |
| `{"summarize_to": {"channel": "<id>"}}` | Summarises the thread, or the recent messages, for another channel. Posted if that channel has `auto_post`, otherwise a draft. |
| `"notify_only"`                         | Tells you in the terminal and by direct message, with a link. No turn runs.       |
| `{"digest": {...}}`                     | Only with a schedule trigger (see below).                                          |

Turns started by rules are read-only: they can read Discord but cannot post,
edit files or run commands. Only the action decides what is posted, and only
under the rules above.

## Digests

A digest summarises one or more channels on a schedule.

```json
{
  "name": "morning",
  "trigger": { "schedule": { "daily": "09:00", "tz": "+05:30" } },
  "action": {
    "digest": {
      "channels": ["222222222222222222", "333333333333333333"],
      "to": "owner_dm",
      "since": "24h"
    }
  }
}
```

Schedule options:

| Key      | Example          | Meaning                                       |
| -------- | ---------------- | --------------------------------------------- |
| `daily`  | `"09:00"`        | Every day at this 24-hour time.               |
| `weekly` | `"mon 09:00"`    | Once a week, on this day, at this time.       |
| `tz`     | `"+05:30"`, `"UTC"` | A fixed UTC offset. Default `UTC`.         |

Give exactly one of `daily` or `weekly`. Cron expressions are not supported.

**Time zones:** Crumb ships no time zone database, so `tz` is `UTC` or a fixed
offset like `+05:30` or `-04:00`. Names like `Asia/Kolkata` are rejected.
Fixed offsets do not follow daylight saving time; if your zone changes its
clocks, pick the offset you want and update it when the clocks change.

Digest options:

| Key        | Required | Meaning                                                                    |
| ---------- | -------- | -------------------------------------------------------------------------- |
| `channels` | yes      | Channel ids to summarise.                                                  |
| `to`       | yes      | A channel id, or `"owner_dm"` to send it to your direct messages.          |
| `since`    | no       | The longest look-back. Default `24h`.                                      |

- A digest to `owner_dm` is sent straight to you. A digest to a channel is
  posted only if that channel has `"auto_post": true`; otherwise it comes to
  you as a draft.
- A digest covers the time since the last digest, but never more than `since`.
- A schedule rule needs a `name`; it is how Crumb remembers the last run. It
  does not take `from`, `cooldown`, `daily_cap` or `continue`.
- A new digest rule waits for its next scheduled time; it does not run as
  soon as it is added.
- If the bot was offline at one or more scheduled times, the digest runs once
  when the bot comes back, not once per missed time.
- The last run of each digest is kept in `.crumb/discord/digests.json` in the
  project.

## Safety

- **You write the rules.** Rules are read only from `.crumb/discord.json`.
  Nothing in a Discord message, and nothing the model says, can add or change
  a rule.
- **Strict checking.** A rule with an unknown key, trigger or action, or a bad
  value, is skipped, never guessed. `crumb discord status` and
  `/discord status` list every skipped rule and why.
- **No loops.** Messages and threads from the bot itself, other bots and
  webhooks never fire a rule.
- **Limits.** Each rule has a cooldown per channel (default 5 minutes) and a
  daily cap (default 20). Auto-posting also has the channel's own rate limit
  and daily cap. Cooldowns and daily counts are kept in memory and reset when
  the bot restarts.
- **Drafts by default.** Nothing is posted unless the action is `reply`,
  `summarize_to` or a channel digest, and that channel has `"auto_post": true`.
- **Untrusted input.** Turns read messages through the Discord tools, which
  mark them as untrusted. Be careful with `"from": "anyone"` on an auto-posting
  channel: anyone in the server can then cause a public reply.
