// Registers the Crumb bot's slash commands globally (global commands can take a while to show up).
// Usage: DISCORD_BOT_TOKEN=... DISCORD_APPLICATION_ID=... node scripts/register-commands.mjs
// Reads no files and prints no secrets.

const token = process.env.DISCORD_BOT_TOKEN;
const app = process.env.DISCORD_APPLICATION_ID;
if (!token || !app) {
  console.error("Set DISCORD_BOT_TOKEN and DISCORD_APPLICATION_ID.");
  process.exit(1);
}

const commands = [
  {
    name: "crumb",
    description: "Crumb on Discord",
    integration_types: [0], // installed to a server
    contexts: [0, 1], // in servers, and in DMs with the bot
    options: [
      { type: 1, name: "status", description: "Is your account linked, and is your Crumb connected?" },
      { type: 1, name: "link", description: "Link your Discord account to your crumb.elixpo account" },
      { type: 1, name: "help", description: "What Crumb on Discord does" },
    ],
  },
];

const res = await fetch(`https://discord.com/api/v10/applications/${app}/commands`, {
  method: "PUT",
  headers: { authorization: `Bot ${token}`, "content-type": "application/json" },
  body: JSON.stringify(commands),
});
const text = await res.text();
if (!res.ok) {
  console.error(`Discord answered ${res.status}: ${text.slice(0, 400)}`);
  process.exit(1);
}
console.log(`Registered ${JSON.parse(text).length} command(s): /crumb status | link | help`);
