/**
 * Gateway events from Lumi's Worker (through the GatewayEvents entrypoint in index.ts).
 *
 * - GUILD_CREATE / GUILD_DELETE keep `discord_guilds` up to date.
 * - MESSAGE_CREATE that mentions the bot, or is a DM, from a linked Discord user, in an installed
 *   server and an allowed channel, goes to that user's CrumbRelay as an `event`.
 *   If none of their devices is connected, the bot says so once (rate-limited per account).
 * - Everything else is ignored. Unlinked users get nothing (unlinked_mode 'none'; 'public' is later).
 *
 * Message content is untrusted: it is forwarded as data and never stored or logged. Logs carry ids only.
 */

import { bot, post, tooFast } from "./discord.ts";
import { type Env, type GatewayEvent, type Json, log } from "./env.ts";
import type { RelayEvent } from "./relay.ts";

export const OFFLINE_NOTE =
  "-# Your Crumb isn't connected. Run `crumb discord link` on your computer, then mention me again.";
const MAX_CONTENT = 4000;

export type Decision =
  | { route: false; reason: string }
  | { route: true; kind: "mention" | "dm"; user_id: string };

/** The cheap checks that need no database: who wrote it, and is it for the bot. */
export function addressed(msg: Json, me: string): { ok: false; reason: string } | { ok: true; kind: "mention" | "dm" } {
  if (!msg || typeof msg !== "object" || !msg.id || !msg.channel_id || !msg.author?.id) return { ok: false, reason: "malformed" };
  if (msg.author.bot || msg.author.system || msg.webhook_id) return { ok: false, reason: "bot_or_webhook" };
  if (!me || msg.author.id === me) return { ok: false, reason: "self" };
  if (!msg.guild_id) return { ok: true, kind: "dm" };
  const mentioned = Array.isArray(msg.mentions) && msg.mentions.some((u: Json) => u?.id === me);
  return mentioned ? { ok: true, kind: "mention" } : { ok: false, reason: "not_addressed" };
}

function allowedChannels(raw: unknown): string[] {
  try {
    const list = JSON.parse(String(raw ?? "[]"));
    return Array.isArray(list) ? list.map(String) : [];
  } catch {
    return [];
  }
}

/** Is the channel allowed? Empty list = every channel. A thread counts as its parent channel. */
async function channelAllowed(env: Env, allowed: string[], channelId: string): Promise<boolean> {
  if (!allowed.length || allowed.includes(channelId)) return true;
  try {
    const channel = await bot(env, "GET", `/channels/${channelId}`);
    return Boolean(channel.parent_id && allowed.includes(String(channel.parent_id)));
  } catch {
    return false;
  }
}

/** Decides whether a message goes to a Crumb, and whose. */
export async function decide(env: Env, msg: Json, me: string): Promise<Decision> {
  const a = addressed(msg, me);
  if (!a.ok) return { route: false, reason: a.reason };

  const link = await env.DB.prepare("SELECT user_id FROM discord_links WHERE discord_user_id = ?")
    .bind(String(msg.author.id)).first<{ user_id: string }>();
  if (!link?.user_id) return { route: false, reason: "unlinked" };

  if (a.kind === "mention") {
    const guild = await env.DB.prepare("SELECT removed_at, allowed_channel_ids FROM discord_guilds WHERE guild_id = ?")
      .bind(String(msg.guild_id)).first<{ removed_at: number | null; allowed_channel_ids: string }>();
    if (!guild || guild.removed_at != null) return { route: false, reason: "guild_not_installed" };
    if (!(await channelAllowed(env, allowedChannels(guild.allowed_channel_ids), String(msg.channel_id)))) {
      return { route: false, reason: "channel_not_allowed" };
    }
  }
  return { route: true, kind: a.kind, user_id: link.user_id };
}

/** The relay event for a message: the bot's own mention removed, content as plain data. */
export function relayEvent(msg: Json, me: string, kind: "mention" | "dm"): RelayEvent {
  const id = me.replace(/\D/g, "");
  const text = String(msg.content ?? "");
  const content = (id ? text.replace(new RegExp(`<@!?${id}>`, "g"), "") : text).trim().slice(0, MAX_CONTENT);
  return {
    type: "event",
    id: crypto.randomUUID(),
    kind,
    ...(msg.guild_id ? { guild_id: String(msg.guild_id) } : {}),
    channel_id: String(msg.channel_id),
    message_id: String(msg.id),
    author: { id: String(msg.author.id), username: String(msg.author.username ?? "") },
    content,
  };
}

export async function onMessage(env: Env, msg: Json, me: string): Promise<Decision> {
  const decision = await decide(env, msg, me);
  const ids = { guild_id: msg?.guild_id, channel_id: msg?.channel_id, message_id: msg?.id };
  if (!decision.route) {
    if (decision.reason !== "not_addressed" && decision.reason !== "bot_or_webhook") log("ignored", { ...ids, reason: decision.reason });
    return decision;
  }
  if (await tooFast(env, `discord:${msg.author.id}`)) {
    log("ignored", { ...ids, reason: "rate_limited" });
    return { route: false, reason: "rate_limited" };
  }

  const stub = env.RELAY.get(env.RELAY.idFromName(decision.user_id));
  const res = await stub.fetch("https://relay.internal/event", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(relayEvent(msg, me, decision.kind)),
  });
  const result = (await res.json().catch(() => ({}))) as { delivered?: number; notify?: boolean };
  log("routed", { ...ids, kind: decision.kind, delivered: result.delivered ?? 0 });
  if (!result.delivered && result.notify && env.DISCORD_BOT_TOKEN) {
    await post(env, String(msg.channel_id), OFFLINE_NOTE, String(msg.id)).catch((err) =>
      log("offline_note_failed", { ...ids, error: (err as Error).message }));
  }
  return decision;
}

export async function onGuildCreate(env: Env, d: Json): Promise<void> {
  if (!d?.id || d.unavailable) return;
  await env.DB.prepare(`
    INSERT INTO discord_guilds (guild_id, name, installed_at) VALUES (?, ?, ?)
    ON CONFLICT(guild_id) DO UPDATE SET
      name = excluded.name,
      installed_at = CASE WHEN discord_guilds.removed_at IS NULL THEN discord_guilds.installed_at ELSE excluded.installed_at END,
      removed_at = NULL
  `).bind(String(d.id), String(d.name ?? "").slice(0, 100), Math.floor(Date.now() / 1000)).run();
  log("guild_create", { guild_id: String(d.id) });
}

/** `unavailable: true` is an outage, not a removal; only a real removal is recorded. */
export async function onGuildDelete(env: Env, d: Json): Promise<void> {
  if (!d?.id || d.unavailable) return;
  await env.DB.prepare("UPDATE discord_guilds SET removed_at = ? WHERE guild_id = ?")
    .bind(Math.floor(Date.now() / 1000), String(d.id)).run();
  log("guild_delete", { guild_id: String(d.id) });
}

/** Handles one Gateway event. Never throws. */
export async function handleGatewayEvent(env: Env, event: GatewayEvent): Promise<void> {
  try {
    if (event?.bot !== "crumb") return;
    const d = (event.d ?? {}) as Json;
    switch (event.t) {
      case "MESSAGE_CREATE":
        await onMessage(env, d, String(event.me || ""));
        return;
      case "GUILD_CREATE":
        await onGuildCreate(env, d);
        return;
      case "GUILD_DELETE":
        await onGuildDelete(env, d);
        return;
      case "READY":
        log("ready", { me: String(event.me || "") });
        return;
    }
  } catch (err) {
    log("gateway_event_failed", { t: String(event?.t), error: (err as Error).message });
  }
}
