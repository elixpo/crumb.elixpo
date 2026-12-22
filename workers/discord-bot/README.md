# crumb-discord

The hosted Crumb bot for Discord (elixpo/crumb.elixpo#572, milestone 1). It routes Discord messages
to the user's own Crumb over a WebSocket relay. It does not think: nothing here calls a model, and
every turn runs on the user's Crumb with its own permissions and connectors.

```
Discord ⇄ lumi-discord (Gateway Durable Object, agent.elixpo) ─service binding→ crumb-discord ⇄ CrumbRelay ⇄ the user's Crumb
```

## What it does (milestone 1)

- `POST /interactions`: Discord's interactions endpoint, Ed25519-checked.
  `/crumb status`, `/crumb link` and `/crumb help`, all private (ephemeral).
- `GET /install`: redirects to Discord's "add to server" page with the bot's permissions.
- `GET /relay`: the WebSocket for the user's Crumb. See [PROTOCOL.md](PROTOCOL.md).
- `GatewayEvents` (RPC entrypoint, no public URL): Lumi's Worker hands it `MESSAGE_CREATE`,
  `GUILD_CREATE`, `GUILD_DELETE` and `READY` for the Crumb bot.
  - `GUILD_CREATE` / `GUILD_DELETE` keep `discord_guilds` up to date.
  - A mention or DM from a linked user, in an installed server and an allowed channel, goes to
    that user's `CrumbRelay` as an `event`. With no device connected, the bot says so once
    (at most every 10 minutes per account).
  - Unlinked users, bots and webhooks are ignored.
- `CrumbRelay`: one SQLite-backed Durable Object per crumb.elixpo account, using WebSocket
  hibernation, so idle connections cost no duration.

Safety: every post has `allowed_mentions: {parse: []}`; per-user rate limiting (5 a minute);
message content is never stored in D1 or written to logs (logs carry ids only).

## Files

```
src/index.ts         entry: default fetch, GatewayEvents, CrumbRelay export (the only cloudflare:workers import)
src/app.ts           HTTP routes
src/interactions.ts  slash commands
src/routing.ts       Gateway events: install tracking and message routing
src/relay.ts         CrumbRelay Durable Object and protocol 1
src/auth.ts          Crumb CLI token check (same rules as crumb.elixpo/lib/accounts-device.ts)
src/discord.ts       REST helpers, Ed25519 check, install permissions
scripts/register-commands.mjs   registers /crumb globally
test/*.test.ts       node --test, no keys and no network
```

## Setup

### 1. The Discord application

1. In the [Developer Portal](https://discord.com/developers/applications), create an application
   named **Crumb**. This is its own application, separate from Lumi.
2. **Bot**: reset and copy the token. Turn on **Message Content Intent** (privileged); Server Members
   and Presence are not needed. Make the bot public, so anyone can add it.
3. **General Information**: copy the Application ID and Public Key.
4. **Installation**: guild install only, scopes `bot` and `applications.commands`, permissions
   `309237730304` (or leave the install link off there and use `GET /install`).
5. After the first deploy, set **Interactions Endpoint URL** to
   `https://crumb-discord.<account>.workers.dev/interactions`. Discord sends a PING to check it.

The permission integer is View Channels (1<<10) + Send Messages (1<<11) + Embed Links (1<<14)
+ Read Message History (1<<16) + Create Public Threads (1<<35) + Send Messages in Threads (1<<38)
= `309237730304`. See `INSTALL_PERMISSIONS` in `src/discord.ts`.

### 2. Config

Set the application id in `wrangler.jsonc` (`vars.DISCORD_APPLICATION_ID`). Then the secrets
(names only; values never go in the repo):

```sh
cd workers/discord-bot
npx wrangler secret put DISCORD_PUBLIC_KEY       # the Crumb application's public key
npx wrangler secret put DISCORD_BOT_TOKEN        # the Crumb bot's token
npx wrangler secret put ACCOUNTS_CLI_CLIENT_ID   # same value as the site's NEXT_PUBLIC_ELIXPO_CLIENT_ID_CLI
```

Without `ACCOUNTS_CLI_CLIENT_ID` every relay connection is refused.

The Worker uses the site's D1 database (`crumb-elixpo`). It adds no migrations: the site's migration
creates `discord_links` and `discord_guilds`, and must be applied before this Worker routes anything.

### 3. Deploy order

1. **The site migration** (`discord_links`, `discord_guilds`) on the `crumb-elixpo` database,
   through the site's normal deploy.
2. **This Worker**, so the `GatewayEvents` entrypoint exists:
   ```sh
   cd workers/discord-bot
   npm ci
   npm test
   npx wrangler deploy
   DISCORD_BOT_TOKEN=… DISCORD_APPLICATION_ID=… npm run register
   ```
3. **Lumi's Worker** (`lumi-discord` in agent.elixpo), with the Crumb bot as a second Gateway
   instance and a service binding to this Worker's entrypoint:
   ```jsonc
   "services": [{ "binding": "CRUMB_BOT", "service": "crumb-discord", "entrypoint": "GatewayEvents" }]
   ```
   It calls `env.CRUMB_BOT.dispatch({ bot: "crumb", t, d, me })` for each event. Deploying Lumi first
   fails, because the binding's target doesn't exist yet.
4. Set the Interactions Endpoint URL (step 1.5) and add the bot to a test server through `/install`.

## Development

```sh
npm test         # node --test, Node 22.18+ (runs TypeScript directly)
npm run typecheck
npx wrangler dev
```

Tests fake D1, the relay namespace and `fetch`, and generate a throwaway Ed25519 key, so they need
no Discord application, no Cloudflare account and no network.
