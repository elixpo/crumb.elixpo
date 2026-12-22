/**
 * The public HTTP side of crumb-discord:
 *   POST /interactions  Discord's interactions endpoint (Ed25519-checked)
 *   GET  /install       redirect to Discord's "add the bot to a server" page
 *   GET  /relay         WebSocket for the user's Crumb (Authorization: Bearer <crumb CLI token>)
 *   GET  /              a short "running" note
 * Gateway events do NOT come in over HTTP: they arrive through the GatewayEvents RPC entrypoint.
 */

import { bearer, checkClaims } from "./auth.ts";
import { installUrl, json, verify } from "./discord.ts";
import type { Env, Json } from "./env.ts";
import { handleInteraction } from "./interactions.ts";

export async function handleFetch(request: Request, env: Env): Promise<Response> {
  const path = new URL(request.url).pathname.replace(/\/+$/, "") || "/";

  if (path === "/interactions") {
    if (request.method !== "POST") return new Response("Method not allowed", { status: 405 });
    const body = await request.text();
    if (!(await verify(request, body, env.DISCORD_PUBLIC_KEY))) return new Response("Bad signature", { status: 401 });
    let interaction: Json;
    try {
      interaction = JSON.parse(body);
    } catch {
      return new Response("Bad request", { status: 400 });
    }
    return handleInteraction(env, interaction);
  }

  if (request.method !== "GET") return new Response("Method not allowed", { status: 405 });

  if (path === "/install") {
    if (!env.DISCORD_APPLICATION_ID) return new Response("Not configured", { status: 503 });
    return Response.redirect(installUrl(env.DISCORD_APPLICATION_ID), 302);
  }

  if (path === "/relay") {
    // The offline claim check runs here, so a bad token never reaches (or creates) a Durable Object.
    // The account's CrumbRelay then asks accounts.elixpo before it upgrades.
    const token = bearer(request);
    const claims = token ? checkClaims(env, token) : null;
    if (!claims) return json({ error: "invalid_crumb_authorization" }, 401);
    if (request.headers.get("upgrade")?.toLowerCase() !== "websocket") {
      return new Response("Expected a WebSocket upgrade", { status: 426 });
    }
    const headers = new Headers(request.headers);
    headers.set("x-crumb-account", claims.sub);
    const stub = env.RELAY.get(env.RELAY.idFromName(claims.sub));
    return stub.fetch(new Request("https://relay.internal/connect", { method: "GET", headers }));
  }

  if (path === "/") return new Response("Crumb on Discord is running.", { status: 200 });
  return new Response("Not found", { status: 404 });
}
