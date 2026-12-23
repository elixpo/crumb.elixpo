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
- Once a session starts, the composer footer shows the pickers Crumb offers:
  the permission mode (default, accept edits, plan), the model or model pack,
  and the reasoning effort when the model has levels. Model and effort are
  saved to the workspace's Crumb config, so the terminal uses them too.
  Shift+Tab in the message box, or **Crumb: Cycle Mode**, moves to the next
  mode. These need a Crumb with session modes in `crumb acp` (after 1.9);
  older versions offer none and the footer stays empty.
- **Resume Session** (the history button in the view title, or
  **Crumb: Resume Session**) lists this workspace's sessions, newest first,
  and continues the one you pick. Its earlier messages are shown again when
  Crumb supports `session/load`; Crumb 1.9 continues the session without
  showing them. A session started in the terminal can be resumed here, and a
  session from the editor continues in the terminal with
  `crumb --resume <session-id>` or the `/sessions` picker.
- When a turn ends while the Crumb view is hidden, a notification says so;
  **Show** opens the chat.
- **Crumb: Show Log** shows what `crumb acp` wrote to stderr.
- When Crumb works from a plan, its tasks show above the message box with
  a mark for each one (to do, in progress, done) and an "N of M done"
  count. Click the header to fold the list. **Crumb: Show Tasks** opens it.
  A new session clears it.
- When Crumb offers slash commands, typing `/` at the start of a message
  opens a list of them. ↑ and ↓ move, Enter or Tab fills in the command,
  and Esc closes the list. If a command takes input, a hint shows what to
  type next. Without commands from Crumb, `/` is plain text.
- **Checkpoints** lists each turn where Crumb edited files in the current
  session, newest first. **Rewind to Here** opens a diff of what would
  change, then asks before putting those files back as they were before
  that turn. If you changed one of them since, Crumb says so and only
  replaces your change after a second confirmation, keeping a copy in the
  session folder. The conversation is not changed. The view appears when
  your `crumb` supports rewind (it advertises `com.elixpo.crumb/rewind`).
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

## Approvals

Crumb asks before it edits files or runs commands. Each request appears as
a card in the chat with the tool's name, its kind, and the command it runs
or the files it changes. The buttons use the terminal's wording:

- **Allow once** (`y`) runs this call only.
- **Always allow** (`a`) runs it and saves the permission for this project
  in Crumb's own settings. Crumb offers it only for tools it can remember.
- **Deny** (`n` or Esc) rejects the call.

The card never takes keyboard focus by itself, so typing in the message
box cannot answer it. Click a button, or click the card (or Tab to it) to
use the keys. Once answered, it shows the outcome, for example "Tool
allowed once". Stopping the turn, starting a new session or closing the
view expires any card that is still waiting ("Request expired"), and Crumb
treats that as a denial.
If the chat is hidden when a request arrives, a notification with a
**Show** button opens it.

### Reviewing edits

For a file edit, the card has **Review diff** next to each file. It opens
VS Code's diff editor with the current file on the left and Crumb's
proposed text on the right. Both sides are read-only and kept in memory;
nothing is written to disk until you approve. The diff editor's title bar
has **Accept Edit** (allow once) and **Reject Edit** (deny), which answer
the same request as the card. The diff editors close when the request is
answered.

Crumb applies the edit itself after you approve it; the extension never
writes files. After an edit runs, its tool block in the chat has a
**View diff** link that shows the file before and after the change.

Crumb leaves the diff out for binary, very large or sensitive files. The
card then lists the file without **Review diff**.

## Running

When Crumb supports it (`crumb acp` advertises `com.elixpo.crumb/running`),
a **Running** view under the chat lists what the agent has running: helper
agents, background commands and local agent jobs, with each one's status,
current step, time and tokens. It updates as they change.

- Click an item, or its output button, to open its transcript or output as
  a read-only document.
- The stop button stops it after you confirm.
- An item waiting for your approval has a bell button that brings the chat
  forward, where the approval is.
- The status bar counts what is running. When the Crumb views are hidden,
  a notification says when something needs approval or finishes.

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
