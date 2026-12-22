// Run with `npm test` (Node 22.18+ runs this TypeScript directly; no build step, no dependencies).
import assert from "node:assert/strict";
import { describe, test } from "node:test";

import { handleFetch } from "../src/app.ts";
import { INSTALL_PERMISSIONS, verify } from "../src/discord.ts";
import { PUBLIC_KEY, fakeDB, fakeRelay, makeEnv, signed } from "./helpers.ts";

const call = async (body: unknown, env = makeEnv({ DISCORD_PUBLIC_KEY: PUBLIC_KEY })) => {
  const text = JSON.stringify(body);
  return handleFetch(await signed(text), env);
};
const command = (sub: string, user = "d-1") => ({
  type: 2,
  guild_id: "g-1",
  channel_id: "c-1",
  member: { user: { id: user } },
  data: { name: "crumb", options: [{ type: 1, name: sub }] },
});

describe("signature", () => {
  const body = JSON.stringify({ type: 1 });

  test("verify accepts the matching key and rejects a tampered body", async () => {
    assert.equal(await verify(await signed(body), body, PUBLIC_KEY), true);
    assert.equal(await verify(await signed(body), JSON.stringify({ type: 2 }), PUBLIC_KEY), false);
  });

  test("the endpoint rejects a bad signature with 401", async () => {
    const good = await signed(body);
    const request = new Request("https://crumb-discord.test/interactions", {
      method: "POST",
      headers: { "x-signature-ed25519": "00".repeat(64), "x-signature-timestamp": good.headers.get("x-signature-timestamp")! },
      body,
    });
    const res = await handleFetch(request, makeEnv({ DISCORD_PUBLIC_KEY: PUBLIC_KEY }));
    assert.equal(res.status, 401);
  });

  test("the endpoint rejects missing headers and an unset public key", async () => {
    const bare = new Request("https://crumb-discord.test/interactions", { method: "POST", body });
    assert.equal((await handleFetch(bare, makeEnv({ DISCORD_PUBLIC_KEY: PUBLIC_KEY }))).status, 401);
    assert.equal((await handleFetch(await signed(body), makeEnv({ DISCORD_PUBLIC_KEY: "" }))).status, 401);
  });
});

describe("interactions", () => {
  test("PING answers PONG", async () => {
    const res = await call({ type: 1 });
    assert.equal(res.status, 200);
    assert.deepEqual(await res.json(), { type: 1 });
  });

  test("/crumb status, unlinked: says so, ephemeral, no pings", async () => {
    const res = await call(command("status"), makeEnv({ DISCORD_PUBLIC_KEY: PUBLIC_KEY, db: fakeDB() }));
    const body = (await res.json()) as any;
    assert.equal(body.type, 4);
    assert.equal(body.data.flags, 64);
    assert.deepEqual(body.data.allowed_mentions.parse, []);
    assert.match(body.data.content, /Not linked/);
  });

  test("/crumb status, linked and connected", async () => {
    const relay = fakeRelay(() => ({ devices: 2 }));
    const env = makeEnv({ DISCORD_PUBLIC_KEY: PUBLIC_KEY, db: fakeDB({ links: { "d-1": "acct-1" } }), relay });
    const body = (await (await call(command("status"), env)).json()) as any;
    assert.match(body.data.content, /Linked/);
    assert.match(body.data.content, /connected\*\* on 2 devices/);
    assert.equal(relay.calls[0].name, "acct-1");
    assert.equal(new URL(relay.calls[0].url).pathname, "/status");
  });

  test("/crumb status, linked but not connected", async () => {
    const relay = fakeRelay(() => ({ devices: 0 }));
    const env = makeEnv({ DISCORD_PUBLIC_KEY: PUBLIC_KEY, db: fakeDB({ links: { "d-1": "acct-1" } }), relay });
    const body = (await (await call(command("status"), env)).json()) as any;
    assert.match(body.data.content, /not connected/);
    assert.match(body.data.content, /crumb discord link/);
  });

  test("/crumb status in a DM reads the user from `user`", async () => {
    const env = makeEnv({ DISCORD_PUBLIC_KEY: PUBLIC_KEY, db: fakeDB({ links: { "d-9": "acct-9" } }), relay: fakeRelay(() => ({ devices: 1 })) });
    const dm = { type: 2, channel_id: "dm-1", user: { id: "d-9" }, data: { name: "crumb", options: [{ type: 1, name: "status" }] } };
    const body = (await (await call(dm, env)).json()) as any;
    assert.match(body.data.content, /on 1 device\./);
  });

  test("/crumb status when the database fails: a short apology, not a crash", async () => {
    const env = makeEnv({ DISCORD_PUBLIC_KEY: PUBLIC_KEY, db: fakeDB({ fail: true }) });
    const body = (await (await call(command("status"), env)).json()) as any;
    assert.match(body.data.content, /couldn't check/);
  });

  test("/crumb status is rate-limited per user", async () => {
    const env = makeEnv({ DISCORD_PUBLIC_KEY: PUBLIC_KEY, LIMITER: { limit: async () => ({ success: false }) } });
    const body = (await (await call(command("status"), env)).json()) as any;
    assert.match(body.data.content, /a little fast/);
  });

  test("/crumb link points at the site's link page", async () => {
    const body = (await (await call(command("link"))).json()) as any;
    assert.equal(body.data.flags, 64);
    assert.match(body.data.content, /https:\/\/crumb\.test\/connect\/discord/);
  });

  test("/crumb help is ephemeral and includes the install link", async () => {
    const body = (await (await call(command("help"))).json()) as any;
    assert.equal(body.data.flags, 64);
    assert.match(body.data.content, /crumb discord link/);
    assert.match(body.data.content, new RegExp(`permissions=${INSTALL_PERMISSIONS}`));
  });
});

describe("install", () => {
  test("the permission integer is exactly the six permissions", () => {
    const bits = [10n, 11n, 14n, 16n, 35n, 38n].reduce((sum, b) => sum | (1n << b), 0n);
    assert.equal(INSTALL_PERMISSIONS, bits.toString());
  });

  test("GET /install redirects to Discord with the bot scope and permissions", async () => {
    const res = await handleFetch(new Request("https://crumb-discord.test/install"), makeEnv());
    assert.equal(res.status, 302);
    const url = new URL(res.headers.get("location")!);
    assert.equal(url.origin + url.pathname, "https://discord.com/oauth2/authorize");
    assert.equal(url.searchParams.get("client_id"), "1111");
    assert.equal(url.searchParams.get("scope"), "bot applications.commands");
    assert.equal(url.searchParams.get("permissions"), INSTALL_PERMISSIONS);
  });

  test("GET /install without an application id is 503", async () => {
    const res = await handleFetch(new Request("https://crumb-discord.test/install"), makeEnv({ DISCORD_APPLICATION_ID: "" }));
    assert.equal(res.status, 503);
  });
});
