/** Bindings, variables and secrets of the crumb-discord Worker. See wrangler.jsonc and README.md. */

export interface Env {
  /** The crumb.elixpo D1 database (shared with the site; the site owns the migrations). */
  DB: D1Database;
  /** One CrumbRelay Durable Object per crumb.elixpo account. */
  RELAY: DurableObjectNamespace;
  /** Per-user rate limit (Workers rate limiting). Without it there is no limit. */
  LIMITER?: RateLimit;

  // Secrets
  DISCORD_PUBLIC_KEY: string;
  DISCORD_BOT_TOKEN?: string;
  /** The public accounts.elixpo client id of the Crumb CLI (the site's NEXT_PUBLIC_ELIXPO_CLIENT_ID_CLI). */
  ACCOUNTS_CLI_CLIENT_ID?: string;

  // Vars
  DISCORD_APPLICATION_ID: string;
  ACCOUNTS_ORIGIN?: string;
  ACCOUNTS_CLI_AUDIENCE?: string;
  CRUMB_SITE?: string;
}

export type Json = Record<string, any>;

/** The event Lumi's Gateway Worker hands over through the service binding. */
export interface GatewayEvent {
  bot: "crumb";
  t: "MESSAGE_CREATE" | "GUILD_CREATE" | "GUILD_DELETE" | "READY";
  d: unknown;
  /** The Crumb bot's own Discord user id. */
  me: string;
}

export const site = (env: Env) => (env.CRUMB_SITE || "https://crumb.elixpo.com").replace(/\/+$/, "");

/** Logs ids and outcomes only, never message content or tokens. */
export function log(event: string, fields: Record<string, string | number | boolean | undefined> = {}): void {
  console.log(JSON.stringify({ event, ...fields }));
}
