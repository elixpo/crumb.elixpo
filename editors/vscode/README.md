# Crumb for VS Code

Chat with Crumb's coding agent from the VS Code sidebar. The extension runs
the `crumb` CLI that is already on your machine (`crumb acp`), so the agent
keeps Crumb's own permissions, tools, memory and sessions. The extension adds
no telemetry and makes no network requests of its own.

## Requirements

- Crumb installed and on your `PATH`, or the `crumb.path` setting pointing
  at the executable.
- A crumb.elixpo account for Pollinations models. Run **Crumb: Sign In**
  from the Command Palette, or `crumb auth login` in a terminal.
- A trusted workspace. Crumb's agent reads, edits and runs code, so the
  extension stays off in Restricted Mode.

## Use

Open the Crumb view in the activity bar and type a message. Press Enter to
send it and Shift+Enter for a new line.

- The reply streams in as Markdown. Crumb's reasoning and each tool call
  appear as collapsible blocks.
- **Stop**, or Esc in the message box, stops the current turn.
- **New Session** (the `+` in the view title) starts a fresh conversation.
- **Resume Session** (the history button in the view title, or
  **Crumb: Resume Session**) lists this workspace's sessions, newest first,
  and continues the one you pick. Its earlier messages are shown again when
  Crumb supports `session/load`; Crumb 1.9 continues the session without
  showing them. A session started in the terminal can be resumed here, and a
  session from the editor continues in the terminal with
  `crumb --resume <session-id>` or the `/sessions` picker.
- **Continue in Terminal** (the terminal button in the view title, or
  **Crumb: Continue in Terminal**) closes the session here and opens an
  integrated terminal in the session's folder running
  `crumb --resume <session-id>`.
- In the terminal, `crumb session open --vscode <session-id>` or
  `/session vscode` opens a session here through a link such as
  `vscode://elixpo.crumb-vscode/session?id=<session-id>&cwd=<folder>`. The
  extension checks that the id is a Crumb session id and that the folder holds
  that session. If the folder is not open in this window, it asks before it
  opens it, here or in a new window, and then continues the session there.
- When a turn ends while the Crumb view is hidden, a notification says so;
  **Show** opens the chat.
- Crumb asks before it edits files or runs commands. For now the question
  opens as a dialog; approval cards in the chat come next.
- **Crumb: Show Log** shows what `crumb acp` wrote to stderr.

## Settings

| Setting | Default | Meaning |
| --- | --- | --- |
| `crumb.path` | empty | Path to the `crumb` executable. Empty uses `crumb` from `PATH`. |

## Build from source

```sh
cd editors/vscode
npm ci
npm run compile
npx vsce package
```

Install the `.vsix` with **Extensions: Install from VSIX…**. To try changes,
open `editors/vscode` in VS Code and press F5.
