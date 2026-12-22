/**
 * crumb-discord: the hosted Crumb bot for Discord (elixpo/crumb.elixpo#572).
 *
 * It routes; it does not think. A turn always runs on the user's own Crumb, which connects to its
 * CrumbRelay over a WebSocket. Nothing in this Worker calls a model.
 *
 * - HTTP (app.ts): the interactions endpoint, the install redirect and the relay WebSocket.
 * - GatewayEvents: an RPC entrypoint that Lumi's Worker (lumi-discord, which holds the Gateway
 *   connection for both bots) calls through a service binding. It has no public URL.
 * - CrumbRelay (relay.ts): one Durable Object per crumb.elixpo account.
 *
 * This file is the only one that imports `cloudflare:workers`, so the rest can be tested with plain Node.
 */

import { WorkerEntrypoint } from "cloudflare:workers";

import { handleFetch } from "./app.ts";
import { type Env, type GatewayEvent, log } from "./env.ts";
import { handleGatewayEvent } from "./routing.ts";

export { CrumbRelay } from "./relay.ts";

export class GatewayEvents extends WorkerEntrypoint<Env> {
  /** Returns at once; the work continues in waitUntil. Never throws back to the caller. */
  async dispatch(event: GatewayEvent): Promise<void> {
    try {
      this.ctx.waitUntil(handleGatewayEvent(this.env, event));
    } catch (err) {
      log("dispatch_failed", { error: (err as Error).message });
    }
  }
}

export default {
  fetch(request: Request, env: Env): Promise<Response> {
    return handleFetch(request, env);
  },
} satisfies ExportedHandler<Env>;
