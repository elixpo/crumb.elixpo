/**
 * Slash commands, milestone 1: `/crumb status`, `/crumb link`, `/crumb help`. All replies are ephemeral.
 * The request is already signature-checked when it gets here (see app.ts).
 */

import { EPHEMERAL, NO_PINGS, installUrl, json, tooFast } from "./discord.ts";
import { type Env, type Json, log, site } from "./env.ts";

const reply = (content: string) => json({ type: 4, data: { content, flags: EPHEMERAL, allowed_mentions: NO_PINGS } });

/** The Discord user who ran the command (in a server it's under `member`, in a DM under `user`). */
export const invoker = (interaction: Json): string => String(interaction.member?.user?.id ?? interaction.user?.id ?? "");

/** The subcommand of `/crumb`, or "help". */
export function subcommand(data: Json): string {
  const sub = (data?.options || []).find((o: Json) => o?.type === 1);
  return String(sub?.name || "help");
}

export function helpText(env: Env): string {
  return [
    "**Crumb on Discord** relays your messages to *your own* Crumb (terminal, background job or VS Code). Nothing runs here: your Crumb does the work, with your permissions and connectors.",
    "",
    "1. `/crumb link`: link your Discord account to your crumb.elixpo account.",
    "2. Run `crumb discord link` on your computer, so your Crumb is connected.",
    "3. Mention me in a server channel, or DM me.",
    "",
    "`/crumb status`: is your account linked, and is your Crumb connected?",
    ...(env.DISCORD_APPLICATION_ID ? [`Add me to a server (needs Manage Server): <${installUrl(env.DISCORD_APPLICATION_ID)}>`] : []),
  ].join("\n");
}

export function linkText(env: Env): string {
  return `Link your Discord account to Crumb here (sign in with your crumb.elixpo account, then with Discord):\n<${site(env)}/connect/discord>`;
}

export async function statusText(env: Env, discordUserId: string): Promise<string> {
  const link = await env.DB.prepare("SELECT user_id, discord_username FROM discord_links WHERE discord_user_id = ?")
    .bind(discordUserId).first<{ user_id: string; discord_username: string }>();
  if (!link?.user_id) {
    return "❌ **Not linked.** This Discord account isn't linked to a crumb.elixpo account. Use `/crumb link`.";
  }
  let devices = 0;
  try {
    const res = await env.RELAY.get(env.RELAY.idFromName(link.user_id)).fetch("https://relay.internal/status");
    devices = Number(((await res.json()) as { devices?: number }).devices) || 0;
  } catch {
    devices = 0;
  }
  return [
    "✅ **Linked** to your crumb.elixpo account.",
    devices
      ? `✅ **Crumb connected** on ${devices} device${devices === 1 ? "" : "s"}.`
      : "⚠️ **Crumb not connected.** Run `crumb discord link` on your computer.",
  ].join("\n");
}

export async function handleInteraction(env: Env, interaction: Json): Promise<Response> {
  if (interaction.type === 1) return json({ type: 1 }); // PING
  if (interaction.type !== 2) return reply("I don't handle that yet.");

  const data = interaction.data || {};
  if (data.name !== "crumb") return reply(helpText(env));
  const user = invoker(interaction);
  const sub = subcommand(data);
  log("command", { sub, guild_id: interaction.guild_id, channel_id: interaction.channel_id });

  switch (sub) {
    case "status":
      if (!user) return reply("I couldn't tell who you are.");
      if (await tooFast(env, `discord:${user}`)) return reply("You're going a little fast. Try again in a minute.");
      try {
        return reply(await statusText(env, user));
      } catch (err) {
        log("status_failed", { error: (err as Error).message });
        return reply("I couldn't check right now. Try again in a minute.");
      }
    case "link":
      return reply(linkText(env));
    default:
      return reply(helpText(env));
  }
}
