# Crumb for VS Code

Chat with [Crumb](https://crumb.elixpo.com)'s coding agent from the VS Code
sidebar. The extension is a thin client: it starts the `crumb` CLI that is
already installed on your machine (`crumb acp`) and talks to it over the
Agent Client Protocol. The agent keeps Crumb's own permissions, tools, memory
and sessions, so it behaves the same in VS Code as in your terminal.

<!--
Screenshot placeholder: add media/screenshot.png (the chat view with a reply,
a tool call and an approval) before the first Marketplace release, and link
it here with an absolute https://raw.githubusercontent.com/... URL. The
Marketplace does not show relative or SVG images in a README.
-->

## Requirements

- **Crumb 1.4.1 or later**, installed and on your `PATH`, or the `crumb.path`
  setting pointing at the executable. See
  [crumb.elixpo.com](https://crumb.elixpo.com) for install options. Check
  with `crumb --version`.
- **A crumb.elixpo account** for Pollinations models. Run **Crumb: Sign In**
  from the Command Palette, or `crumb auth login` in a terminal.
- **A trusted workspace.** Crumb's agent reads, edits and runs code, so the
  extension stays off in Restricted Mode.

This extension also works in VS Code forks that install from Open VSX, such
as VSCodium, Cursor and Windsurf.

## Setup

1. Install Crumb and check that `crumb --version` works in a terminal.
2. Install this extension.
3. Open the Crumb view in the activity bar.
4. If Crumb asks you to sign in, run **Crumb: Sign In**.

## Features

- **Chat in the sidebar.** Type a message and press Enter to send it;
  Shift+Enter adds a new line.
- **Streaming replies.** The answer streams in as Markdown. Crumb's
  reasoning and each tool call appear as collapsible blocks.
- **You approve changes.** Crumb asks before it edits files or runs
  commands. For now the question opens as a dialog.
- **Stop a turn.** Press **Stop**, or Esc in the message box.
- **New sessions.** The `+` in the view title starts a fresh conversation.
- **Logs.** **Crumb: Show Log** shows what `crumb acp` wrote to stderr.

## Commands

| Command | What it does |
| --- | --- |
| Crumb: New Session | Start a fresh conversation. |
| Crumb: Stop the Current Turn | Cancel the reply in progress. |
| Crumb: Sign In | Run `crumb auth login` in a terminal. |
| Crumb: Show Log | Open the extension's output channel. |

## Settings

| Setting | Default | Meaning |
| --- | --- | --- |
| `crumb.path` | empty | Path to the `crumb` executable. Empty uses `crumb` from `PATH`. |

## Privacy

- The extension collects no telemetry and makes no network requests of its
  own.
- It runs your local `crumb` binary. Whatever Crumb sends to a model
  provider follows your Crumb configuration, exactly as in the terminal.
- Credentials stay in Crumb's own store. The extension never reads or
  stores them.

## Feedback

Report bugs and ask questions at
[github.com/elixpo/crumb.elixpo/issues](https://github.com/elixpo/crumb.elixpo/issues).

## Build from source

```sh
cd editors/vscode
npm ci
npm run compile
npx vsce package
```

Install the `.vsix` with **Extensions: Install from VSIX…**. To try changes,
open `editors/vscode` in VS Code and press F5.

## License

MIT
