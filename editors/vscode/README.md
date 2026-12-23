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
- Crumb asks before it edits files or runs commands. For now the question
  opens as a dialog; approval cards in the chat come next.
- **Crumb: Show Log** shows what `crumb acp` wrote to stderr.
- **Checkpoints** lists each turn where Crumb edited files in the current
  session, newest first. **Rewind to Here** opens a diff of what would
  change, then asks before putting those files back as they were before
  that turn. If you changed one of them since, Crumb says so and only
  replaces your change after a second confirmation, keeping a copy in the
  session folder. The conversation is not changed. The view appears when
  your `crumb` supports rewind (it advertises `com.elixpo.crumb/rewind`).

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
