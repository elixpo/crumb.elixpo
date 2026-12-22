// Fakes for D1, the RELAY namespace and Discord signing, so the tests need no keys and no network.

import type { Env } from "../src/env.ts";

export interface Call {
  sql: string;
  args: unknown[];
}

export interface FakeData {
  /** discord user id → crumb.elixpo account id */
  links?: Record<string, string>;
  /** guild id → row */
  guilds?: Record<string, { removed_at: number | null; allowed_channel_ids: string }>;
  fail?: boolean;
}

/** A tiny D1 stand-in that understands the handful of queries the Worker makes. */
export function fakeDB(data: FakeData = {}) {
  const calls: Call[] = [];
  const first = (sql: string, args: unknown[]): unknown => {
    if (data.fail) throw new Error("D1 is down");
    if (/FROM discord_links WHERE discord_user_id/.test(sql)) {
      const user = data.links?.[String(args[0])];
      return user ? { user_id: user, discord_username: "someone" } : null;
    }
    if (/FROM discord_links WHERE user_id/.test(sql)) {
      return Object.values(data.links || {}).includes(String(args[0])) ? { linked: 1 } : null;
    }
    if (/FROM discord_guilds WHERE guild_id/.test(sql)) return data.guilds?.[String(args[0])] ?? null;
    return null;
  };
  const db = {
    calls,
    prepare(sql: string) {
      return {
        bind(...args: unknown[]) {
          return {
            async first() {
              calls.push({ sql, args });
              return first(sql, args);
            },
            async run() {
              calls.push({ sql, args });
              if (data.fail) throw new Error("D1 is down");
              return { success: true };
            },
          };
        },
      };
    },
  };
  return db;
}

export interface RelayCall {
  name: string;
  url: string;
  init?: RequestInit | Request;
  body?: any;
}

/** A RELAY namespace whose stubs answer with `answer(url)` and record every call. */
export function fakeRelay(answer: (url: string, name: string) => unknown = () => ({ delivered: 1, notify: false })) {
  const calls: RelayCall[] = [];
  return {
    calls,
    idFromName: (name: string) => name,
    get: (name: string) => ({
      async fetch(input: string | Request, init?: RequestInit) {
        const url = typeof input === "string" ? input : input.url;
        const body = typeof init?.body === "string" ? JSON.parse(init.body) : undefined;
        calls.push({ name, url, init: typeof input === "string" ? init : input, body });
        return new Response(JSON.stringify(answer(url, name)), { headers: { "content-type": "application/json" } });
      },
    }),
  };
}

export function makeEnv(overrides: Partial<Record<keyof Env, unknown>> & { db?: ReturnType<typeof fakeDB>; relay?: ReturnType<typeof fakeRelay> } = {}): Env {
  const { db, relay, ...rest } = overrides;
  return {
    DB: db ?? fakeDB(),
    RELAY: relay ?? fakeRelay(),
    DISCORD_PUBLIC_KEY: "",
    DISCORD_BOT_TOKEN: "bot-token",
    DISCORD_APPLICATION_ID: "1111",
    ACCOUNTS_CLI_CLIENT_ID: "crumb-cli",
    ACCOUNTS_ORIGIN: "https://accounts.test",
    ACCOUNTS_CLI_AUDIENCE: "crumb.elixpo.com",
    CRUMB_SITE: "https://crumb.test",
    ...rest,
  } as unknown as Env;
}

/** An unsigned JWT-shaped token with the given claims (only the claims are read offline). */
export function token(claims: Record<string, unknown> = {}): string {
  const b64 = (v: unknown) => Buffer.from(JSON.stringify(v)).toString("base64url");
  const payload = {
    type: "access",
    client_id: "crumb-cli",
    iss: "https://accounts.test",
    aud: "crumb.elixpo.com",
    exp: Math.floor(Date.now() / 1000) + 3600,
    sub: "acct-1",
    scopes: ["openid", "profile", "email"],
    ...claims,
  };
  return `${b64({ alg: "RS256" })}.${b64(payload)}.sig`;
}

const hex = (bytes: ArrayBuffer | Uint8Array) => Buffer.from(bytes as ArrayBuffer).toString("hex");

// A throwaway Ed25519 key pair, so no Discord application is needed.
const keys = (await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"])) as CryptoKeyPair;
export const PUBLIC_KEY = hex((await crypto.subtle.exportKey("raw", keys.publicKey)) as ArrayBuffer);

export async function signed(body: string, timestamp = "1700000000"): Promise<Request> {
  const signature = hex(await crypto.subtle.sign("Ed25519", keys.privateKey, new TextEncoder().encode(timestamp + body)));
  return new Request("https://crumb-discord.test/interactions", {
    method: "POST",
    headers: { "x-signature-ed25519": signature, "x-signature-timestamp": timestamp },
    body,
  });
}

/** Replaces global fetch for one test; returns the recorded calls. */
export function mockFetch(answer: (url: string, init?: RequestInit) => Response | Promise<Response>) {
  const calls: { url: string; init?: RequestInit }[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = (async (input: string | URL | Request, init?: RequestInit) => {
    const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
    calls.push({ url, init });
    return answer(url, init);
  }) as typeof fetch;
  return { calls, restore: () => (globalThis.fetch = original) };
}
