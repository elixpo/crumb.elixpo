# Command-line reference

Every `crumb` command that runs from your shell. `crumb --help` (also `-h` or
`crumb help`) prints the short form. Commands that start with `/`, such as
`/jobs`, are typed inside the interactive terminal instead.

Commands act on the current folder: project settings live in `.crumb/agent.json`,
and Crumb creates `.crumb/` when it needs it. A command that fails prints the
reason to standard error and exits with a non-zero status.

| Command | What it does |
|---|---|
| [`crumb`](#crumb) | Start the interactive terminal |
| [`crumb exec`](#crumb-exec) | Run one agent request and exit |
| [`crumb skill`](#crumb-skill) | List, search, install and run skills |
| [`crumb auth`](#crumb-auth) | Sign in, check or sign out |
| [`crumb acp`](#crumb-acp) | Serve editors over the Agent Client Protocol |
| [`crumb mcp serve`](#crumb-mcp-serve) | Serve Crumb's tools over MCP |
| [`crumb mcp add`, `login`, …](#crumb-mcp-add-login-logout-list-remove) | Add remote MCP servers and sign in to them |
| [`crumb memory migrate`](#crumb-memory-migrate) | Move old `MEMORY.md` files into the memory store |
| [`crumb memory import`](#crumb-memory-import) | Propose memories from `CLAUDE.md`, `AGENTS.md`, Cursor and Windsurf rules |
| [`crumb review export`](#crumb-review-export) | Export edit checkpoints as JSON |
| [`crumb completions`](#crumb-completions) | Print a shell completion script |
| [`crumb jobs`](#crumb-jobs) | List and start background jobs |
| [`crumb --version`](#crumb---version) | Print the version |

## `crumb`

Starts the interactive terminal. To continue a saved session:

```bash
crumb --resume <session-id>
```

`--resume=<session-id>` works too.

## `crumb exec`

Runs one request without the interactive terminal and prints the answer. It
calls a model, so it needs a provider.

```bash
crumb exec [--json | --stream-json] [--resume <session-id>] \
  [--model <provider>/<model>] \
  [--approvals always-ask|sensitive-only|full-access] [--] <request>
```

```bash
crumb exec -- "fix the failing test in crates/api"
```

`--json` prints one JSON object and `--stream-json` prints one JSON event per
line. `crumb exec --help` prints the usage line. See
[Use it from other agents](../../README.md#use-it-from-other-agents) for the
event types and for pointing a turn at another endpoint, and
[Environment variables](environment.md) for `CRUMB_EXEC_BASE_URL` and related
settings.

## `crumb skill`

With no operation, lists loaded and bundled skills:

```bash
crumb skill
```

| Operation | Arguments |
|---|---|
| `search` | `[query]` |
| `inspect` | `<publisher/name>[@version]` |
| `install` | `<publisher/name>[@version] [--scope project\|user]` |
| `enable`, `disable` | `<id>` |
| `run` | `<publisher/name>[@version] -- <task>` |
| `update` | `<publisher/name> [--scope project\|user]` |
| `rollback` | `<publisher/name> [--to <version>] [--scope project\|user]` |
| `remove` | `<publisher/name> [--scope project\|user]` |
| `doctor` | `[--scope project\|user]` |

There is no `list` or `help` operation; either one prints the usage text as an
error.

```bash
crumb skill search test
crumb skill inspect crumb/code-review
crumb skill enable performance-profile
crumb skill doctor --scope project
```

`search` prints matching skills without installing them, and `inspect` shows a
release's version, publisher, data flow and capabilities. `enable` and `disable`
take a bare skill id, as listed by `crumb skill`. `doctor` checks the recorded
installs. `run` needs an installed skill and calls a model:

```bash
crumb skill run crumb/code-review -- "review the last commit"
```

## `crumb auth`

```bash
crumb auth login
crumb auth status
crumb auth logout
```

`login` signs in to your crumb.elixpo account through the browser. `status`
reports what is connected, for example `Not signed in.` `logout` removes the
sign-in and the Pollinations connection from this computer. See
[Authentication](authentication.md).

## `crumb acp`

Runs Crumb as an [Agent Client Protocol](https://agentclientprotocol.com) agent
on standard input and output, for editors to start.

```bash
crumb acp [--approvals always-ask|sensitive-only|full-access]
```

See [In your editor](../../README.md#in-your-editor-agent-client-protocol).

## `crumb mcp serve`

Runs an MCP server on standard input and output, so another MCP client can use
Crumb's tools, including `crumb_agent`, which hands a whole task to Crumb. Tool
calls follow the approval settings of the current project.

```bash
crumb mcp serve
```

A client normally starts this itself. See
[Crumb MCP boundary](../development/mcp-boundary.md).

## `crumb mcp add`, `login`, `logout`, `list`, `remove`

Manage the project's remote MCP servers and their sign-ins.

```bash
crumb mcp add <id> [<url>] [--scope <scope>]...
crumb mcp login <id>
crumb mcp logout <id>
crumb mcp list
crumb mcp remove <id>
```

`add` records the server in `.crumb/agent.json`. These ids need no URL:
`atlassian`, `cloudflare`, `context7`, `github`, `gitlab`, `huggingface`,
`linear`, `neon`, `notion`, `sentry`, `supabase` and `vercel`. `--scope`
replaces the scopes requested at sign-in.

`login` signs in. Most servers open the browser and return to Crumb. GitHub
prints a code and opens `github.com/login/device`; enter the code there and
approve Crumb. It asks for `repo` and `read:org` unless the server was added
with `--scope`. Tokens go to the system keyring, or to owner-only files under
`~/.crumb/mcp-oauth` where there is none, never to `.crumb/agent.json`.

`logout` deletes the local token, `list` shows each server and whether it is
signed in, and `remove` deletes the server and its token. See
[MCP connectors](../development/mcp-connectors.md).

## `crumb memory migrate`

Moves the old `MEMORY.md` files (`~/.crumb/memory/MEMORY.md` and the
project's `.crumb/MEMORY.md`) into the memory store in `~/.crumb/memory/`.
Crumb also does this by itself the first time it reads memory, so you only
need this command to run it by hand or to look first.

```bash
crumb memory migrate --dry-run   # show what would move; writes nothing
crumb memory migrate
```

It prints counts for each old file: how many entries move, how many are
refused (they looked like secrets or were invalid; their text is never
shown) and how many are already in the store. The old files are kept and
never changed. Each file is moved once; running the command again reports
`already moved`.

## `crumb memory import`

Reads the instruction files other agents use in the current repository and files each rule,
fact or decision in them as a memory proposal for this project. Nothing becomes active until
you accept it with `/memory review`, and the files are never changed.

```bash
crumb memory import --dry-run                 # counts and summaries; writes nothing
crumb memory import                           # all sources
crumb memory import --from claude             # claude, agents, cursor, windsurf or all
```

Sources: `CLAUDE.md`, `.claude/CLAUDE.md` and Claude Code's auto memory (`claude`); `AGENTS.md`
(`agents`); `.cursor/rules/**/*.mdc` and `.cursorrules` (`cursor`); `.devin/rules/*.md`,
`.windsurf/rules/*.md` and `.windsurfrules` (`windsurf`). It prints counts for each file: how many
items were found, proposed, already in memory, and refused (they looked like secrets or were
over the size limits; their text is never shown). See
[Importing other agents' files](../development/marketplace-and-memory.md#importing-other-agents-files-phase-2)
for how files are split.

## `crumb review export`

Prints the current project's edit checkpoints as JSON, for automation.

```bash
crumb review export all
crumb review export <id>
```

With no checkpoints, `all` prints `[]`. An unknown id fails with
`checkpoint <id> does not exist`.

## `crumb completions`

Prints a completion script for `bash`, `zsh`, `fish` or `powershell` (`pwsh`
works too).

```bash
crumb completions bash > ~/.local/share/bash-completion/completions/crumb
```

```powershell
crumb completions powershell | Out-String | Invoke-Expression
```

See [Terminal input and accessibility](../development/terminal-input.md) for the
other shells.

## `crumb jobs`

Works with the current folder's [background jobs](../development/background-jobs.md).
Jobs are created from the interactive terminal with `/jobs create` or
`/jobs schedule`.

```bash
crumb jobs list
crumb jobs tick
crumb jobs run <id>
```

`list` prints JSON without the request text (`[]` when there are no jobs). `tick`
starts the scheduled jobs that are due and prints how many it launched, for
example `launched 0 due jobs`. `run` claims and runs one due job, which calls a
model.

## `crumb --version`

```bash
crumb --version
```

Prints the version, for example `crumb 1.6.0`. `-V` does the same.
