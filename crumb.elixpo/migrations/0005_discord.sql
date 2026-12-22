-- Links a Crumb account to one Discord account, so the Crumb Discord bot
-- knows whose Crumb a message belongs to. Only the Discord user id and
-- username are kept: no Discord tokens, emails or messages. A Discord account
-- can be linked to one Crumb account at a time. Like terminal_devices there is
-- no foreign key; the account-deletion webhook removes the row.
CREATE TABLE discord_links (
  user_id TEXT PRIMARY KEY,
  discord_user_id TEXT NOT NULL UNIQUE,
  discord_username TEXT NOT NULL,
  linked_at INTEGER NOT NULL
);

-- Servers the Crumb bot has been added to, with the settings a server admin
-- chooses. Only the server id and name are kept, never members or messages.
-- removed_at is set when the bot leaves. unlinked_mode says what members
-- without a linked account get; allowed_channel_ids is a JSON array of
-- channel ids, empty meaning every channel; auto_post is 0 or 1.
CREATE TABLE discord_guilds (
  guild_id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  installed_at INTEGER NOT NULL,
  removed_at INTEGER,
  unlinked_mode TEXT NOT NULL DEFAULT 'none',
  allowed_channel_ids TEXT NOT NULL DEFAULT '[]',
  auto_post INTEGER NOT NULL DEFAULT 0
);
