/** Plain Discord REST and the Ed25519 interaction check. No Discord library. */

import type { Env, Json } from "./env.ts";

export const API = "https://discord.com/api/v10";
export const UA = "crumb-discord (+https://github.com/elixpo/crumb.elixpo)";
/** Sent on every message the bot posts: nobody is pinged, not even the person it answers. */
export const NO_PINGS = { parse: [] as string[], replied_user: false };
export const EPHEMERAL = 64;

/**
 * The bot's install permissions, as one integer:
 *   VIEW_CHANNEL              1 << 10 =          1024
 *   SEND_MESSAGES             1 << 11 =          2048
 *   EMBED_LINKS               1 << 14 =         16384
 *   READ_MESSAGE_HISTORY      1 << 16 =         65536
 *   CREATE_PUBLIC_THREADS     1 << 35 =   34359738368
 *   SEND_MESSAGES_IN_THREADS  1 << 38 =  274877906944
 *   sum                               =  309237730304
 * Bits above 31 don't fit a JavaScript bitwise OR, so this is a string, checked in the tests with BigInt.
 */
export const INSTALL_PERMISSIONS = "309237730304";

export function installUrl(appId: string): string {
  const url = new URL("https://discord.com/oauth2/authorize");
  url.search = new URLSearchParams({
    client_id: appId,
    scope: "bot applications.commands",
    permissions: INSTALL_PERMISSIONS,
    integration_type: "0",
  }).toString();
  return url.toString();
}

export function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
}

function hexToBytes(hex: string): Uint8Array<ArrayBuffer> {
  if (!/^(?:[0-9a-f]{2})+$/i.test(hex)) return new Uint8Array(new ArrayBuffer(0));
  const out = new Uint8Array(new ArrayBuffer(hex.length / 2));
  for (let i = 0; i < out.length; i++) out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  return out;
}

/** Discord signs timestamp + body with the application's Ed25519 key. */
export async function verify(request: Request, body: string, publicKey: string): Promise<boolean> {
  const signature = request.headers.get("x-signature-ed25519");
  const timestamp = request.headers.get("x-signature-timestamp");
  if (!signature || !timestamp || !publicKey) return false;
  try {
    const key = await crypto.subtle.importKey("raw", hexToBytes(publicKey), { name: "Ed25519" }, false, ["verify"]);
    return await crypto.subtle.verify("Ed25519", key, hexToBytes(signature), new TextEncoder().encode(timestamp + body));
  } catch {
    return false;
  }
}

/** A Discord API call as the Crumb bot. */
export async function bot(env: Env, method: string, path: string, body?: unknown): Promise<Json> {
  if (!env.DISCORD_BOT_TOKEN) throw new Error("DISCORD_BOT_TOKEN is not set");
  const res = await fetch(`${API}${path}`, {
    method,
    headers: { authorization: `Bot ${env.DISCORD_BOT_TOKEN}`, "content-type": "application/json", "user-agent": UA },
    body: body ? JSON.stringify(body) : undefined,
  });
  if (!res.ok) throw new Error(`Discord answered ${res.status}`);
  return res.status === 204 ? {} : res.json();
}

/** Posts a message in a channel, replying to `replyTo` when given. Mentions are always off. */
export function post(env: Env, channelId: string, content: string, replyTo?: string): Promise<Json> {
  return bot(env, "POST", `/channels/${channelId}/messages`, {
    content,
    allowed_mentions: NO_PINGS,
    ...(replyTo ? { message_reference: { message_id: replyTo, fail_if_not_exists: false } } : {}),
  });
}

/** Per-user limit. No binding (or a failing one) means no limit, so a missing binding never blocks anyone. */
export async function tooFast(env: Env, key: string): Promise<boolean> {
  if (!env.LIMITER) return false;
  try {
    return !(await env.LIMITER.limit({ key })).success;
  } catch {
    return false;
  }
}
