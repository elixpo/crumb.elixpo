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
- File references in replies and tool output, such as `src/main.rs`,
  `src/main.rs:42` or `src/main.rs:42:7`, are links. Click one to open the
  file at that line. Relative paths are looked up in the workspace; paths
  that do not exist do nothing. Code blocks are left as they are.

## Attach context

Attached items show as chips above the message box and go with your next
message. Click × on a chip to drop it.

- **Add Selection to Crumb** (Ctrl+Alt+K, Cmd+Alt+K on macOS, or the editor
  context menu) attaches the selected text with its file and line range.
- **Add File to Crumb** in the explorer, editor tab and editor context menus
  attaches a whole file.
- Type `@` at the start of a word in the message box to pick `@selection` or
  a workspace file. The list skips `files.exclude` and `search.exclude`
  matches and shows at most 5,000 files.

Selections and text files up to 200 KB are sent with their contents, read
when you send, so unsaved changes are included. Larger or binary files are
sent as a link, and Crumb reads them with its own tools if it needs to.
Crumb does not attach `.env*`, `*.pem`, `*.key` or `id_*` files.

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
