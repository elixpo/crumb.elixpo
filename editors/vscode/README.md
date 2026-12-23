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
- **Crumb: Show Log** shows what `crumb acp` wrote to stderr.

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

## Ask about a selection

Select code in an editor and run **Crumb: Ask about Selection**
(Ctrl+Shift+Alt+K, or Cmd+Shift+Alt+K on macOS), or right-click and choose
**Crumb → Ask about Selection**. An input box opens at the top of the
window (VS Code has no stable API for an input inside the editor). Type
what you want, such as "add error handling" or "why does this loop twice?",
and press Enter.

- Crumb gets your text, the selected lines as context (a `file://…#L10-20`
  resource), and an instruction to change only that range, or to answer
  without editing if you asked a question.
- The ask runs in a **session of its own** on the same `crumb acp` process
  as the chat. It does not add to the chat's conversation, and the session
  is closed when the turn ends. Crumb runs one turn at a time, so the
  command waits for the chat to be idle, and the chat waits for the ask.
- When Crumb proposes an edit, the diff editor opens with the current file
  on the left and the proposed text on the right, whether or not the chat
  is open. **Accept Edit** in its title bar answers Crumb's approval with
  allow once; **Reject Edit** answers deny. These are the same commands
  and the same approval flow as [Reviewing edits](#reviewing-edits).
- An inline ask only edits the selected file. If Crumb proposes an edit
  to any other file, the extension denies it without opening a diff, and
  the result notification lists the files that were left untouched.
- If Crumb answers with text only, a notification shows the answer with
  **Show in Chat**, which copies it into the chat view for reading. It is
  still not part of the chat's session.
- Requests other than file edits (a command, for example) appear as a
  card in the chat, as usual.

To cancel, press Esc in the input box while Crumb works, press **Cancel**
on the progress notification, or close the diff editor. Each sends
`session/cancel`, and a waiting approval is answered as cancelled.

Nothing changes without your approval. Crumb applies an accepted edit
through its normal edit tool; the extension never writes the file. Files
that are not on disk, and secret files such as `.env` files and keys, are
not sent.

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
