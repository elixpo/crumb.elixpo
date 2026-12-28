# Terminal input and accessibility

Crumb keeps native shell programs in their PTY and uses Reedline only for its
own top-level input. Full-screen applications therefore retain their native key
handling, alternate-screen behavior, and resize events.

Interactive Crumb sessions run inline, in the terminal's normal scrollback, so
the terminal's own scrolling, search and text selection work as usual. The
context use, pack, mode, effort and key hints show below the input. Set `CRUMB_FULLSCREEN=1` for the
full-screen view in the alternate screen, with a pinned footer. Screen-reader
mode always runs inline.

`/agents` opens the agent map as a dialog, idle or while helpers are working:
pick a helper or background job and press Enter for its details, Esc to close.

## Editing shortcuts

- `Enter` submits the current command or natural-language request.
- `Alt+Enter` or `Shift+Enter` inserts a newline.
- `Ctrl+G` opens the current buffer in `$VISUAL`, then `$EDITOR`.
- `PageUp` and `PageDown` scroll the fullscreen conversation half a screen;
  the mouse wheel scrolls three lines. `Ctrl+Home` and `Ctrl+End` jump to
  the oldest and the latest output; clicking the `↓ N new below` marker
  also returns to the latest output.
- `Ctrl+O` expands or collapses the latest tool output; clicking a tool
  output row toggles that one. Long lines wrap to the window and reflow
  when it is resized.
- `F9` hands the mouse to the terminal so text can be selected and copied
  with the terminal's own selection; `F9` again brings back the wheel and
  clicks. The footer says when selection is on.
- `Tab` opens the width-bounded `/` or `@` suggestion menu.
- `Ctrl+R` searches command history.
- `Ctrl+C` cancels the current input or active agent turn.
- During an agent turn, `Esc` clears a follow-up being typed; with nothing
  typed it cancels the turn like `Ctrl+C`. Pressing either again returns to
  the prompt at once.
- While a turn runs, the follow-up line edits like the prompt: `Left`,
  `Right`, `Home`, `End`, `Ctrl+A`, `Ctrl+E`, word moves with `Ctrl` or
  `Alt` and the arrows, `Ctrl+W`, `Ctrl+K`, `Ctrl+U`, `Up` and `Down` for
  follow-ups sent earlier, and `Shift+Enter`, `Alt+Enter` or `Ctrl+J` for a
  new line (shown as `↵`). Pasted text, new lines included, goes into the
  follow-up instead of sending it.
- `Ctrl+Enter` queues a follow-up. `Up` on an empty follow-up line edits the
  last queued one; `Enter` saves it in place and `Esc` leaves it unchanged.
- `/queue` during a running or paused turn opens the queue panel: `e` edit,
  `d` or `Delete` remove, `Alt+Up`/`Alt+Down` reorder, `s` send now, `c`
  clear all, `Esc` close. Inline mode prints a numbered list instead; use
  `/queue edit N` and `/queue drop N`.
- Pasting at the prompt inserts the text whole; a large paste becomes an
  attachment.
- `Esc` twice within half a second on an empty composer opens `/rewind`
  (see [rewind.md](rewind.md)). A single `Esc` still closes menus.

Multiline input is passed unchanged to deterministic routing. Native shell
syntax remains owned by Bash, Zsh, or PowerShell.

## Dictation

Hold `Ctrl+Space`, speak, and let go: the recording is transcribed and the text
lands at the cursor for review. It is never sent on its own. A tap keeps
listening until the next press; `Enter` also stops, and `Esc` or `Ctrl+C`
cancels. The footer shows when the microphone is open, for how long, and how
loud the sound is. Anything that goes wrong is one short notice there.

A request that takes longer than about 30 seconds, or a little more for a long
recording, ends with a notice; cancelling stops it at once.

- `"dictation_key"` in `~/.crumb/settings.json` picks another key, such as
  `"alt+k"` or `"f8"`, or turns dictation off with `"off"`. It applies from the
  next start.
- Speech is transcribed as English. `"dictation_language"` in the same file
  names another language by its two-letter code, such as `"hi"` or `"es"`, or
  lets the model guess with `"auto"`. It applies from the next dictation.
- VS Code's terminal uses `Ctrl+Space` for its own suggestions, so the key never
  reaches Crumb. Remove its `workbench.action.terminal.triggerSuggest` shortcut,
  or set another `dictation_key`.
- The microphone opens only on the key press. Recordings stay in memory, go
  only to the transcription model, and are dropped afterwards.
- The active pack's `transcription` model is used; `/pack set transcription`
  changes it.
- macOS and Windows record through the system's audio API. macOS asks for
  microphone access for the terminal application, and without it recordings
  are silent. Linux uses the first of `parecord`, `pw-record`, `arecord` and
  SoX that works, because an audio library linked into Crumb would keep it from
  starting where that library is missing.
- Everything sits behind the `dictation` Cargo feature, which is on by default.

## Vim editing

The composer uses Emacs-style keys by default. `/vim` toggles Vim editing
(`/vim on` and `/vim off` set it explicitly). The change applies from the next
prompt without a restart and is saved as `"editing_mode": "vi"` in
`~/.crumb/settings.json`, shared by every workspace.

In Vim editing the composer starts each session in insert mode; `Esc` enters
normal mode and `i` or `a` returns to insert mode. The composer status shows
`INSERT`, `NORMAL` or `VISUAL`. Every Crumb shortcut above (the `/`, `@` and
`?` menus, `Tab`, the new-line chords, `Ctrl+G`, `Ctrl+O`, `F9`, `PageUp` and `PageDown`)
works in insert mode. Normal mode keeps the ones that do not type text, such
as `Tab`, `Ctrl+G`, `Ctrl+O` and transcript scrolling, and leaves the rest of the keys
to Vim's own commands.

## Model reasoning

`/reasoning on` keeps each step's reasoning in the transcript, and `/reasoning
off` (the default) only shows the activity label. In full screen it is a dim
`▶ Reasoning · N lines` block that expands like tool output, by click or the
tool-output shortcut; inline and plain output print an indented section. The
reasoning is sanitized like other output and is never logged, saved or sent
back to the model. The on/off choice is saved in `~/.crumb/settings.json`.

## Themes

`/theme` lists the colour palettes with a preview and `/theme <name>` switches
at once. The choice is saved as `"theme"` in `~/.crumb/settings.json`;
`CRUMB_THEME` overrides it at startup.

| Theme | Look |
| --- | --- |
| `default` | Crumb's standard colours |
| `dim` | Softer colours without bold |
| `high-contrast` | No grey or faint text |
| `colour-blind` | Blue and orange instead of green and red |

`NO_COLOR` and `CRUMB_PLAIN` remove colour whatever the theme.

## Accessibility environment

- `NO_COLOR=1` removes ANSI color.
- `CRUMB_REDUCED_MOTION=1` disables animated activity indicators.
- `CRUMB_PLAIN=1` uses stable plain output and a single-line prompt.
- `CRUMB_SCREEN_READER=1` implies plain and reduced-motion modes, disables
  startup art, and replaces decorative agent markers with spoken labels.

## Shell completion installation

The generators write only to standard output so installation remains owned by
the user:

```bash
# Bash
crumb completions bash > ~/.local/share/bash-completion/completions/crumb

# Zsh (choose a directory already present in $fpath)
crumb completions zsh > ~/.zfunc/_crumb

# Fish
crumb completions fish > ~/.config/fish/completions/crumb.fish

# PowerShell, current session
crumb completions powershell | Out-String | Invoke-Expression
```

Restart the shell after installing a persistent script. The generated scripts
complete authentication, MCP serving, checkpoint export, and completion
generation without starting the interactive terminal.
