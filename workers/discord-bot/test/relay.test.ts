import assert from "node:assert/strict";
import { afterEach, describe, test } from "node:test";

import { handleFetch } from "../src/app.ts";
import { CLOSE, CrumbRelay, type RelayEvent, type RelayState, deviceLabel } from "../src/relay.ts";
import { fakeDB, fakeRelay, makeEnv, mockFetch, token } from "./helpers.ts";

let restore: (() => void) | undefined;
afterEach(() => {
  restore?.();
  restore = undefined;
});

const relayRequest = (headers: Record<string, string> = {}) =>
  new Request("https://crumb-discord.test/relay", { headers: { upgrade: "websocket", ...headers } });

/** A socket stand-in that records what was sent and how it was closed. */
function fakeSocket(attachment: Record<string, unknown> | null) {
  let att = attachment;
  const sent: any[] = [];
  const closed: { code?: number; reason?: string }[] = [];
  return {
    sent,
    closed,
    send: (s: string) => sent.push(JSON.parse(s)),
    close: (code?: number, reason?: string) => closed.push({ code, reason }),
    serializeAttachment: (v: Record<string, unknown>) => (att = v),
    deserializeAttachment: () => att,
  };
}

function fakeState(sockets: ReturnType<typeof fakeSocket>[] = []) {
  const store = new Map<string, unknown>();
  const state: RelayState = {
    storage: {
      get: async <T>(k: string) => store.get(k) as T | undefined,
      put: async (k, v) => void store.set(k, v),
    },
    acceptWebSocket: () => undefined,
    getWebSockets: () => sockets as unknown as WebSocket[],
  };
  return state;
}

const future = () => Math.floor(Date.now() / 1000) + 3600;
const event: RelayEvent = {
  type: "event", id: "e-1", kind: "mention", guild_id: "g-1", channel_id: "c-1", message_id: "m-1",
  author: { id: "d-1", username: "ana" }, content: "hi",
};

describe("relay auth at the Worker (offline claims)", () => {
  test("no token, a malformed token, or a non-Bearer header is 401 and touches no Durable Object", async () => {
    for (const headers of [{}, { authorization: "Bearer nope" }, { authorization: `Basic ${token()}` }] as Record<string, string>[]) {
      const relay = fakeRelay();
      const res = await handleFetch(relayRequest(headers), makeEnv({ relay }));
      assert.equal(res.status, 401, JSON.stringify(headers));
      assert.equal(relay.calls.length, 0);
    }
  });

  test("wrong audience, client, issuer, type, scopes, or an expired token is 401", async () => {
    const bad = [
      { aud: "other.elixpo.com" },
      { client_id: "someone-else" },
      { iss: "https://evil.test" },
      { type: "refresh" },
      { scopes: ["openid"] },
      { exp: Math.floor(Date.now() / 1000) - 10 },
      { sub: "" },
    ];
    for (const claims of bad) {
      const relay = fakeRelay();
      const res = await handleFetch(relayRequest({ authorization: `Bearer ${token(claims)}` }), makeEnv({ relay }));
      assert.equal(res.status, 401, JSON.stringify(claims));
      assert.equal(relay.calls.length, 0);
    }
  });

  test("without ACCOUNTS_CLI_CLIENT_ID every token is refused (fail closed)", async () => {
    const res = await handleFetch(relayRequest({ authorization: `Bearer ${token()}` }), makeEnv({ ACCOUNTS_CLI_CLIENT_ID: "" }));
    assert.equal(res.status, 401);
  });

  test("a good token without an upgrade is 426", async () => {
    const req = new Request("https://crumb-discord.test/relay", { headers: { authorization: `Bearer ${token()}` } });
    assert.equal((await handleFetch(req, makeEnv())).status, 426);
  });

  test("a good token goes to the account's relay, with the account named", async () => {
    const relay = fakeRelay();
    await handleFetch(relayRequest({ authorization: `Bearer ${token()}` }), makeEnv({ relay }));
    assert.equal(relay.calls.length, 1);
    assert.equal(relay.calls[0].name, "acct-1");
    const forwarded = relay.calls[0].init as Request;
    assert.equal(new URL(forwarded.url).pathname, "/connect");
    assert.equal(forwarded.headers.get("x-crumb-account"), "acct-1");
  });
});

describe("relay auth in the Durable Object (accounts.elixpo)", () => {
  const connect = (relay: CrumbRelay, claims = {}, account = "acct-1") =>
    relay.fetch(new Request("https://relay.internal/connect", {
      headers: { upgrade: "websocket", authorization: `Bearer ${token(claims)}`, "x-crumb-account": account },
    }));

  test("accounts.elixpo refusing the token is 401", async () => {
    const accounts = mockFetch(() => new Response("{}", { status: 401 }));
    restore = accounts.restore;
    const res = await connect(new CrumbRelay(fakeState(), makeEnv()));
    assert.equal(res.status, 401);
    assert.equal(accounts.calls[0].url, "https://accounts.test/api/auth/me");
  });

  test("accounts.elixpo naming another subject is 401", async () => {
    restore = mockFetch(() => new Response(JSON.stringify({ id: "acct-2", email: "b@test" }))).restore;
    assert.equal((await connect(new CrumbRelay(fakeState(), makeEnv()))).status, 401);
  });

  test("a token for one account can't open another account's relay", async () => {
    const accounts = mockFetch(() => new Response(JSON.stringify({ id: "acct-1", email: "a@test" })));
    restore = accounts.restore;
    assert.equal((await connect(new CrumbRelay(fakeState(), makeEnv()), {}, "acct-2")).status, 401);
    assert.equal(accounts.calls.length, 0);
  });

  test("too many devices is 429, before the upgrade", async () => {
    restore = mockFetch(() => new Response(JSON.stringify({ id: "acct-1", email: "a@test" }))).restore;
    const sockets = Array.from({ length: 10 }, () => fakeSocket({ account: "acct-1", exp: future(), ready: true, device: null }));
    assert.equal((await connect(new CrumbRelay(fakeState(sockets), makeEnv()))).status, 429);
  });

  test("a successful check is cached briefly, keyed by the token's hash", async () => {
    const accounts = mockFetch(() => new Response(JSON.stringify({ id: "acct-1", email: "a@test" })));
    restore = accounts.restore;
    const relay = new CrumbRelay(fakeState(), makeEnv());
    const t = token();
    assert.equal(await relay.verify(t, "acct-1", future()), true);
    assert.equal(await relay.verify(t, "acct-1", future()), true);
    assert.equal(accounts.calls.length, 1);
    for (const key of relay.verified.keys()) assert.ok(!key.includes(t) && key.length === 64);
  });
});

describe("relay protocol", () => {
  test("hello gets hello_ok with the account and link state; then events arrive", async () => {
    const ws = fakeSocket({ account: "acct-1", exp: future(), ready: false, device: null });
    const relay = new CrumbRelay(fakeState([ws]), makeEnv({ db: fakeDB({ links: { "d-1": "acct-1" } }) }));

    assert.deepEqual(await relay.deliver(event), { delivered: 0, notify: true }); // not ready yet
    await relay.webSocketMessage(ws as unknown as WebSocket, JSON.stringify({ type: "hello", protocol: 1, device: "laptop\n(zsh)" }));
    assert.deepEqual(ws.sent[0], { type: "hello_ok", protocol: 1, account: "acct-1", discord_linked: true });
    assert.equal((ws.deserializeAttachment() as any).device, "laptop(zsh)");

    assert.deepEqual(await relay.deliver(event), { delivered: 1, notify: false });
    assert.deepEqual(ws.sent[1], event);
  });

  test("ping gets pong; unknown types and bad JSON get errors", async () => {
    const ws = fakeSocket({ account: "acct-1", exp: future(), ready: true, device: null });
    const relay = new CrumbRelay(fakeState([ws]), makeEnv());
    await relay.webSocketMessage(ws as unknown as WebSocket, '{"type":"ping"}');
    await relay.webSocketMessage(ws as unknown as WebSocket, '{"type":"post"}');
    await relay.webSocketMessage(ws as unknown as WebSocket, "not json");
    assert.deepEqual(ws.sent.map((m) => m.type === "error" ? m.code : m.type), ["pong", "unknown_type", "bad_json"]);
  });

  test("a different protocol version is refused and closed", async () => {
    const ws = fakeSocket({ account: "acct-1", exp: future(), ready: false, device: null });
    await new CrumbRelay(fakeState([ws]), makeEnv()).webSocketMessage(ws as unknown as WebSocket, '{"type":"hello","protocol":2}');
    assert.equal(ws.sent[0].code, "unsupported_protocol");
    assert.equal(ws.closed[0].code, CLOSE.protocol);
  });

  test("an expired sign-in is closed with 4001 and gets no events", async () => {
    const ws = fakeSocket({ account: "acct-1", exp: Math.floor(Date.now() / 1000) - 1, ready: true, device: null });
    const relay = new CrumbRelay(fakeState([ws]), makeEnv());
    assert.equal((await relay.deliver(event)).delivered, 0);
    assert.equal(ws.closed[0].code, CLOSE.expired);
    assert.equal(ws.sent.length, 0);
  });

  test("the offline note is due once per window", async () => {
    const relay = new CrumbRelay(fakeState([]), makeEnv());
    assert.deepEqual(await relay.deliver(event), { delivered: 0, notify: true });
    assert.deepEqual(await relay.deliver(event), { delivered: 0, notify: false });
  });

  test("device labels are short and printable", () => {
    assert.equal(deviceLabel("a".repeat(100))?.length, 64);
    assert.equal(deviceLabel("\n\t"), null);
    assert.equal(deviceLabel(42), null);
  });
});
