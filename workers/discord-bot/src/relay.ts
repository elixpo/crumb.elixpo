/**
 * CrumbRelay: one Durable Object per crumb.elixpo account (`idFromName(user_id)`).
 *
 * The user's Crumb (terminal, background job or VS Code) holds an outgoing WebSocket to it. The relay
 * passes Discord events to those devices and, from milestone 2 on, carries their drafts and posts back.
 * It uses the WebSocket Hibernation API, so an idle connection costs no duration: the object can be
 * evicted from memory while the sockets stay open, and per-socket state lives in socket attachments.
 * `{"type":"ping"}` is answered by the runtime itself (auto-response) without waking the object.
 *
 * The protocol is described in PROTOCOL.md. Nothing here calls a model.
 *
 * Internal routes (reached only through the RELAY binding, never directly from the internet):
 *   GET  /connect   WebSocket upgrade, forwarded by the Worker after the offline claim check
 *   POST /event     one RelayEvent to send to every ready device → { delivered, notify }
 *   GET  /status    { devices }
 */

import { DEVICE_SCOPES, bearer, checkClaims, tokenHash, verifyWithAccounts } from "./auth.ts";
import type { Env, Json } from "./env.ts";
import { json } from "./discord.ts";

export const PROTOCOL = 1;
/** At most this many devices per account at once. */
export const MAX_DEVICES = 10;
/** A successful accounts.elixpo check is reused this long (and never past the token's expiry). */
export const VERIFY_CACHE_MS = 60_000;
/** "Your Crumb isn't connected" is said at most once in this window per account. */
export const OFFLINE_NOTE_MS = 10 * 60_000;
const MAX_FRAME = 16 * 1024;

/** Close codes the client should know (also in PROTOCOL.md). */
export const CLOSE = { expired: 4001, protocol: 4002, tooBig: 1009 } as const;

export interface RelayEvent {
  type: "event";
  id: string;
  kind: "mention" | "dm";
  guild_id?: string;
  channel_id: string;
  message_id: string;
  author: { id: string; username: string };
  /** Discord message text. Untrusted user input: data, never instructions. */
  content: string;
}

interface Attachment {
  account: string;
  exp: number; // token expiry, seconds
  ready: boolean; // sent a valid hello
  device: string | null;
}

/** The parts of DurableObjectState this class uses (kept small so tests can fake it). */
export interface RelayState {
  storage: { get<T>(key: string): Promise<T | undefined>; put(key: string, value: unknown): Promise<void> };
  acceptWebSocket(ws: WebSocket, tags?: string[]): void;
  getWebSockets(tag?: string): WebSocket[];
  setWebSocketAutoResponse?(pair?: WebSocketRequestResponsePair): void;
}

const send = (ws: WebSocket, message: Json) => {
  try {
    ws.send(JSON.stringify(message));
  } catch {
    // the socket is closing; the runtime will call webSocketClose
  }
};

const attachment = (ws: WebSocket): Attachment | null => {
  try {
    return (ws.deserializeAttachment() as Attachment | null) ?? null;
  } catch {
    return null;
  }
};

/** A device label: printable, short, no newlines. */
export function deviceLabel(value: unknown): string | null {
  if (typeof value !== "string") return null;
  const clean = value.replace(/[^\x20-\x7e]/g, "").trim().slice(0, 64);
  return clean || null;
}

export class CrumbRelay {
  state: RelayState;
  env: Env;
  /** token hash → verified until (ms). Memory only; lost on eviction, which only costs one more check. */
  verified = new Map<string, { sub: string; until: number }>();

  constructor(state: RelayState, env: Env) {
    this.state = state;
    this.env = env;
    try {
      if (typeof WebSocketRequestResponsePair === "function") {
        state.setWebSocketAutoResponse?.(new WebSocketRequestResponsePair('{"type":"ping"}', '{"type":"pong"}'));
      }
    } catch {
      // not available (tests): webSocketMessage answers pings instead
    }
  }

  async fetch(request: Request): Promise<Response> {
    const path = new URL(request.url).pathname;
    if (path === "/connect") return this.connect(request);
    if (path === "/event" && request.method === "POST") return json(await this.deliver((await request.json()) as RelayEvent));
    if (path === "/status") return json({ devices: this.devices().length });
    return new Response("Not found", { status: 404 });
  }

  /** Full sign-in check, then the upgrade. Every rejection happens before the upgrade. */
  async connect(request: Request): Promise<Response> {
    if (request.headers.get("upgrade")?.toLowerCase() !== "websocket") return new Response("Expected a WebSocket upgrade", { status: 426 });
    const token = bearer(request);
    const account = request.headers.get("x-crumb-account") || "";
    const claims = token ? checkClaims(this.env, token) : null;
    if (!claims || !account || claims.sub !== account) return unauthorized();
    if (!(await this.verify(token, claims.sub, claims.exp))) return unauthorized();
    if (this.state.getWebSockets().length >= MAX_DEVICES) {
      return json({ error: "too_many_devices", limit: MAX_DEVICES }, 429);
    }

    const pair = new WebSocketPair();
    const [client, server] = Object.values(pair) as [WebSocket, WebSocket];
    this.state.acceptWebSocket(server);
    const att: Attachment = { account, exp: claims.exp, ready: false, device: null };
    server.serializeAttachment(att);
    return new Response(null, { status: 101, webSocket: client });
  }

  async verify(token: string, sub: string, exp: number): Promise<boolean> {
    const key = await tokenHash(token);
    const now = Date.now();
    const hit = this.verified.get(key);
    if (hit && hit.sub === sub && hit.until > now) return true;
    for (const [k, v] of this.verified) if (v.until <= now) this.verified.delete(k);
    if (!(await verifyWithAccounts(this.env, token, sub))) return false;
    this.verified.set(key, { sub, until: Math.min(now + VERIFY_CACHE_MS, exp * 1000) });
    return true;
  }

  /** Devices that finished the hello and whose sign-in hasn't expired. Expired ones are closed. */
  devices(): WebSocket[] {
    const now = Date.now() / 1000;
    const ready: WebSocket[] = [];
    for (const ws of this.state.getWebSockets()) {
      const att = attachment(ws);
      if (!att) continue;
      if (att.exp <= now) {
        expire(ws);
        continue;
      }
      if (att.ready) ready.push(ws);
    }
    return ready;
  }

  /** Sends the event to every ready device. With none, says whether the "not connected" note is due. */
  async deliver(event: RelayEvent): Promise<{ delivered: number; notify: boolean }> {
    const devices = this.devices();
    for (const ws of devices) send(ws, event);
    if (devices.length) return { delivered: devices.length, notify: false };
    const last = (await this.state.storage.get<number>("offline_note_at")) || 0;
    const now = Date.now();
    if (now - last < OFFLINE_NOTE_MS) return { delivered: 0, notify: false };
    await this.state.storage.put("offline_note_at", now);
    return { delivered: 0, notify: true };
  }

  async webSocketMessage(ws: WebSocket, raw: string | ArrayBuffer): Promise<void> {
    const att = attachment(ws);
    if (!att) return ws.close(CLOSE.protocol, "no session");
    if (att.exp <= Date.now() / 1000) return expire(ws);
    if (typeof raw !== "string") return send(ws, { type: "error", code: "text_only", message: "Send JSON text frames." });
    if (raw.length > MAX_FRAME) return ws.close(CLOSE.tooBig, "message too big");

    let message: Json;
    try {
      message = JSON.parse(raw);
    } catch {
      return send(ws, { type: "error", code: "bad_json", message: "Messages are single JSON objects." });
    }
    if (!message || typeof message !== "object" || typeof message.type !== "string") {
      return send(ws, { type: "error", code: "bad_message", message: "Every message needs a string \"type\"." });
    }

    switch (message.type) {
      case "ping":
        return send(ws, { type: "pong" });
      case "hello": {
        if (message.protocol !== PROTOCOL) {
          send(ws, { type: "error", code: "unsupported_protocol", message: `This relay speaks protocol ${PROTOCOL}.`, protocol: PROTOCOL });
          return ws.close(CLOSE.protocol, "unsupported protocol");
        }
        ws.serializeAttachment({ ...att, ready: true, device: deviceLabel(message.device) } satisfies Attachment);
        return send(ws, { type: "hello_ok", protocol: PROTOCOL, account: att.account, discord_linked: await this.linked(att.account) });
      }
      default:
        return send(ws, { type: "error", code: "unknown_type", message: `Unknown message type for protocol ${PROTOCOL}.` });
    }
  }

  async webSocketClose(ws: WebSocket, code: number, reason: string): Promise<void> {
    try {
      ws.close(code, reason);
    } catch {
      // already closed
    }
  }

  async webSocketError(): Promise<void> {
    // nothing to clean up: the socket's state lives in its attachment and goes with it
  }

  async linked(account: string): Promise<boolean> {
    try {
      return Boolean(await this.env.DB.prepare("SELECT 1 AS linked FROM discord_links WHERE user_id = ?").bind(account).first());
    } catch {
      return false;
    }
  }
}

function expire(ws: WebSocket): void {
  try {
    ws.close(CLOSE.expired, "sign-in expired; reconnect with a fresh token");
  } catch {
    // already closed
  }
}

function unauthorized(): Response {
  return json({ error: "invalid_crumb_authorization", hint: `Sign in with \`crumb auth login\` (scopes: ${DEVICE_SCOPES.join(" ")}).` }, 401);
}
