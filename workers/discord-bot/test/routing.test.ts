import assert from "node:assert/strict";
import { afterEach, describe, test } from "node:test";

import { OFFLINE_NOTE, addressed, decide, handleGatewayEvent, onMessage, relayEvent } from "../src/routing.ts";
import { fakeDB, fakeRelay, makeEnv, mockFetch } from "./helpers.ts";

const ME = "900";
const message = (extra: Record<string, unknown> = {}) => ({
  id: "m-1",
  channel_id: "c-1",
  guild_id: "g-1",
  author: { id: "d-1", username: "ana" },
  content: `<@${ME}> summarise this thread please`,
  mentions: [{ id: ME }],
  ...extra,
});
const installed = { "g-1": { removed_at: null, allowed_channel_ids: "[]" } };
const linked = { "d-1": "acct-1" };

let restore: (() => void) | undefined;
afterEach(() => {
  restore?.();
  restore = undefined;
});

describe("addressed", () => {
  test("ignores bots, system messages and webhooks", () => {
    assert.deepEqual(addressed(message({ author: { id: "d-1", bot: true } }), ME), { ok: false, reason: "bot_or_webhook" });
    assert.deepEqual(addressed(message({ author: { id: "d-1", system: true } }), ME), { ok: false, reason: "bot_or_webhook" });
    assert.deepEqual(addressed(message({ webhook_id: "w-1" }), ME), { ok: false, reason: "bot_or_webhook" });
  });

  test("ignores its own messages and messages that don't mention it", () => {
    assert.equal(addressed(message({ author: { id: ME } }), ME).ok, false);
    assert.deepEqual(addressed(message({ mentions: [{ id: "someone-else" }] }), ME), { ok: false, reason: "not_addressed" });
  });

  test("a mention in a server, or any DM, is addressed", () => {
    assert.deepEqual(addressed(message(), ME), { ok: true, kind: "mention" });
    assert.deepEqual(addressed(message({ guild_id: undefined, mentions: [] }), ME), { ok: true, kind: "dm" });
  });
});

describe("decide", () => {
  test("a linked user in an installed server is routed to their account", async () => {
    const env = makeEnv({ db: fakeDB({ links: linked, guilds: installed }) });
    assert.deepEqual(await decide(env, message(), ME), { route: true, kind: "mention", user_id: "acct-1" });
  });

  test("an unlinked user gets nothing", async () => {
    const env = makeEnv({ db: fakeDB({ guilds: installed }) });
    assert.deepEqual(await decide(env, message(), ME), { route: false, reason: "unlinked" });
  });

  test("a bot author is ignored before any database lookup", async () => {
    const db = fakeDB({ links: linked, guilds: installed });
    const d = await decide(makeEnv({ db }), message({ author: { id: "d-1", bot: true } }), ME);
    assert.equal(d.route, false);
    assert.equal(db.calls.length, 0);
  });

  test("a server that isn't installed, or was removed, is ignored", async () => {
    assert.deepEqual(await decide(makeEnv({ db: fakeDB({ links: linked }) }), message(), ME), { route: false, reason: "guild_not_installed" });
    const removed = { "g-1": { removed_at: 1700000000, allowed_channel_ids: "[]" } };
    assert.deepEqual(await decide(makeEnv({ db: fakeDB({ links: linked, guilds: removed }) }), message(), ME), { route: false, reason: "guild_not_installed" });
  });

  test("allowed channels: listed passes, unlisted is ignored, a thread counts as its parent", async () => {
    const guilds = { "g-1": { removed_at: null, allowed_channel_ids: JSON.stringify(["c-ok"]) } };
    const env = makeEnv({ db: fakeDB({ links: linked, guilds }) });
    assert.equal((await decide(env, message({ channel_id: "c-ok" }), ME)).route, true);

    const discord = mockFetch((url) =>
      new Response(JSON.stringify(url.endsWith("/channels/t-1") ? { id: "t-1", parent_id: "c-ok" } : { id: "c-2", parent_id: null })));
    restore = discord.restore;
    assert.equal((await decide(env, message({ channel_id: "t-1" }), ME)).route, true);
    assert.deepEqual(await decide(env, message({ channel_id: "c-2" }), ME), { route: false, reason: "channel_not_allowed" });
  });

  test("a DM from a linked user needs no server", async () => {
    const env = makeEnv({ db: fakeDB({ links: linked }) });
    assert.deepEqual(await decide(env, message({ guild_id: undefined, mentions: [] }), ME), { route: true, kind: "dm", user_id: "acct-1" });
  });
});

describe("relayEvent", () => {
  test("carries ids and the text without the bot's mention", () => {
    const e = relayEvent(message(), ME, "mention");
    assert.equal(e.type, "event");
    assert.equal(e.kind, "mention");
    assert.equal(e.guild_id, "g-1");
    assert.equal(e.channel_id, "c-1");
    assert.equal(e.message_id, "m-1");
    assert.deepEqual(e.author, { id: "d-1", username: "ana" });
    assert.equal(e.content, "summarise this thread please");
    assert.ok(e.id);
  });
});

describe("onMessage", () => {
  test("forwards the event to the user's relay", async () => {
    const relay = fakeRelay(() => ({ delivered: 1, notify: false }));
    const discord = mockFetch(() => new Response("{}"));
    restore = discord.restore;
    await onMessage(makeEnv({ db: fakeDB({ links: linked, guilds: installed }), relay }), message(), ME);
    assert.equal(relay.calls.length, 1);
    assert.equal(relay.calls[0].name, "acct-1");
    assert.equal(new URL(relay.calls[0].url).pathname, "/event");
    assert.equal(relay.calls[0].body.message_id, "m-1");
    assert.equal(discord.calls.length, 0); // delivered: nothing is posted
  });

  test("with no device connected, posts the note once, without pings", async () => {
    const relay = fakeRelay(() => ({ delivered: 0, notify: true }));
    const discord = mockFetch(() => new Response("{}"));
    restore = discord.restore;
    await onMessage(makeEnv({ db: fakeDB({ links: linked, guilds: installed }), relay }), message(), ME);
    assert.equal(discord.calls.length, 1);
    assert.equal(discord.calls[0].url, "https://discord.com/api/v10/channels/c-1/messages");
    const body = JSON.parse(String(discord.calls[0].init?.body));
    assert.equal(body.content, OFFLINE_NOTE);
    assert.deepEqual(body.allowed_mentions, { parse: [], replied_user: false });
    assert.equal(body.message_reference.message_id, "m-1");
  });

  test("when the relay says the note isn't due, nothing is posted", async () => {
    const relay = fakeRelay(() => ({ delivered: 0, notify: false }));
    const discord = mockFetch(() => new Response("{}"));
    restore = discord.restore;
    await onMessage(makeEnv({ db: fakeDB({ links: linked, guilds: installed }), relay }), message(), ME);
    assert.equal(discord.calls.length, 0);
  });

  test("rate-limited users are not forwarded", async () => {
    const relay = fakeRelay();
    const env = makeEnv({ db: fakeDB({ links: linked, guilds: installed }), relay, LIMITER: { limit: async () => ({ success: false }) } });
    assert.deepEqual(await onMessage(env, message(), ME), { route: false, reason: "rate_limited" });
    assert.equal(relay.calls.length, 0);
  });

  test("an unlinked user's mention reaches no relay and posts nothing", async () => {
    const relay = fakeRelay();
    const discord = mockFetch(() => new Response("{}"));
    restore = discord.restore;
    await onMessage(makeEnv({ db: fakeDB({ guilds: installed }), relay }), message(), ME);
    assert.equal(relay.calls.length, 0);
    assert.equal(discord.calls.length, 0);
  });
});

describe("guild events", () => {
  test("GUILD_CREATE upserts and clears removed_at", async () => {
    const db = fakeDB();
    await handleGatewayEvent(makeEnv({ db }), { bot: "crumb", t: "GUILD_CREATE", d: { id: "g-1", name: "Ana's server" }, me: ME });
    assert.equal(db.calls.length, 1);
    assert.match(db.calls[0].sql, /INSERT INTO discord_guilds/);
    assert.match(db.calls[0].sql, /removed_at = NULL/);
    assert.deepEqual(db.calls[0].args.slice(0, 2), ["g-1", "Ana's server"]);
  });

  test("GUILD_DELETE sets removed_at, but an outage (unavailable) changes nothing", async () => {
    const db = fakeDB();
    await handleGatewayEvent(makeEnv({ db }), { bot: "crumb", t: "GUILD_DELETE", d: { id: "g-1", unavailable: true }, me: ME });
    assert.equal(db.calls.length, 0);
    await handleGatewayEvent(makeEnv({ db }), { bot: "crumb", t: "GUILD_DELETE", d: { id: "g-1" }, me: ME });
    assert.match(db.calls[0].sql, /UPDATE discord_guilds SET removed_at/);
    assert.equal(db.calls[0].args[1], "g-1");
  });

  test("events for another bot are ignored, and failures never throw", async () => {
    const db = fakeDB({ fail: true });
    await handleGatewayEvent(makeEnv({ db }), { bot: "lumi" as "crumb", t: "GUILD_CREATE", d: { id: "g-1" }, me: ME });
    assert.equal(db.calls.length, 0);
    await assert.doesNotReject(handleGatewayEvent(makeEnv({ db }), { bot: "crumb", t: "GUILD_CREATE", d: { id: "g-1", name: "x" }, me: ME }));
    await assert.doesNotReject(handleGatewayEvent(makeEnv({ db }), { bot: "crumb", t: "MESSAGE_CREATE", d: message(), me: ME }));
  });
});
