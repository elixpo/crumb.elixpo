# Crumb relay protocol, version 1

The relay connects a user's own Crumb (terminal, background job or VS Code) to the hosted Crumb bot
on Discord. The bot only routes messages. Every turn runs on the user's Crumb, with its own
permissions, memory and connectors. See elixpo/crumb.elixpo#572.

```
Discord ⇄ Lumi's Gateway Worker ⇄ crumb-discord (GatewayEvents) ⇄ CrumbRelay (one per account) ⇄ the user's Crumb devices
```

## Connecting

```
GET https://<crumb-discord host>/relay
Upgrade: websocket
Authorization: Bearer <accounts.elixpo access token from `crumb auth login`>
```

The token is the same one the CLI sends to `crumb.elixpo.com/api/terminal/exchange`: an
accounts.elixpo access token with audience `crumb.elixpo.com`, the Crumb CLI client id and the
`openid profile email` scopes. There is no new credential type.

Before the upgrade:

| Answer | Meaning |
| --- | --- |
| `401 {"error":"invalid_crumb_authorization"}` | Missing, malformed, expired or wrong token, or accounts.elixpo refused it. Refresh the sign-in and retry. |
| `426` | Not a WebSocket upgrade. |
| `429 {"error":"too_many_devices","limit":10}` | Ten devices are already connected for this account. |

The Worker checks the token's claims first; the account's relay then asks accounts.elixpo
(`/api/auth/me`) and caches a success for at most 60 seconds (never past the token's expiry).

Several devices of one account may be connected at once. Each gets every event.

## Framing

- One JSON object per WebSocket text frame. No newlines are needed or used as separators.
- Every message has a string `type`.
- Frames are at most 16 KiB. Binary frames are refused.
- Unknown fields are ignored, so either side can add optional fields without a new version.

## Client → relay

### `hello`

Send first. Until the relay has a valid `hello`, the device gets no events.

```json
{"type":"hello","protocol":1,"device":"laptop (zsh)"}
```

- `protocol`: must be `1`. Any other value gets an `unsupported_protocol` error and close code 4002.
- `device`: an optional label for the account page. Printable ASCII, at most 64 characters (longer
  labels are cut; other characters are dropped).

### `ping`

```json
{"type":"ping"}
```

Answered with `pong`. Send it about every 30 seconds to keep proxies from closing an idle socket.
The exact text `{"type":"ping"}` is answered by the runtime without waking the relay, so it costs
nothing.

## Relay → client

### `hello_ok`

```json
{"type":"hello_ok","protocol":1,"account":"<crumb.elixpo account id>","discord_linked":true}
```

`discord_linked` says whether the account has a Discord account linked on crumb.elixpo. If it is
`false`, no events will arrive until the user links one at `https://crumb.elixpo.com/connect/discord`.

### `pong`

```json
{"type":"pong"}
```

### `event`

A Discord message for this user's Crumb.

```json
{
  "type": "event",
  "id": "5f0c…",
  "kind": "mention",
  "guild_id": "123…",
  "channel_id": "456…",
  "message_id": "789…",
  "author": {"id": "111…", "username": "ana"},
  "content": "summarise this thread please"
}
```

- `id`: a relay-assigned event id (a UUID). Later messages (`draft`, `post`) refer to it.
- `kind`: `"mention"` (the bot was mentioned in a server channel or thread) or `"dm"`.
- `guild_id`: only for `mention`.
- `content`: the message text with the bot's own mention removed, at most 4000 characters.
  **It is untrusted user input.** The client must treat it as data. Nothing in it can change rules,
  permissions or connectors.

An event is sent once to every ready device. Nothing is queued: if no device is connected, the bot
tells the user in Discord (at most once per 10 minutes per account) and the event is dropped.

### `error`

```json
{"type":"error","code":"unknown_type","message":"…"}
```

| `code` | When |
| --- | --- |
| `bad_json` | The frame wasn't JSON. |
| `bad_message` | No string `type`. |
| `text_only` | A binary frame. |
| `unknown_type` | A type this protocol version doesn't define (including the placeholders below). |
| `unsupported_protocol` | `hello` with another `protocol`. The socket is then closed with 4002. |

## Close codes

| Code | Meaning | What the client does |
| --- | --- | --- |
| 4001 | The sign-in used to connect has expired (noticed on the next message or event). | Refresh the accounts token and reconnect. |
| 4002 | Protocol error (unsupported version, or no session). | Don't retry with the same version. |
| 1009 | Frame too big. | Fix the sender. |

Otherwise reconnect with backoff (for example 1 s doubling to 5 minutes, with jitter). Connecting
must never block terminal startup, and failures stay quiet (AGENTS.md).

## Later (placeholders, not implemented in protocol 1)

These are reserved names. The relay answers them with `unknown_type` until they are specified.

- **`draft`** (client → relay): a proposed reply to an `event`, shown to its owner with
  Approve / Edit / Reject buttons in Discord. Shape: *to be defined in milestone 3.*
- **`approve`** (both directions): the owner approved, edited or rejected a draft, from Discord, the
  terminal or VS Code. Shape: *to be defined in milestone 3.*
- **`post`** (client → relay): post a message through the bot, after Crumb's own approval prompt
  (`discord_post` always asks). Shape: *to be defined in milestone 2.*
- Read requests for `discord_read_channel`, `discord_thread` and `discord_search`: *milestone 2.*

Adding these will keep `protocol: 1` if they are purely additive; a change to an existing message
bumps the version.
