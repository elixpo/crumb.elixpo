# Crumb builds Crumb

How to work on this repository with Crumb as your coding agent, on your own
machine. It assumes you have a working Rust toolchain and have read
[AGENTS.md](../../AGENTS.md).

## 1. Pick the agent loop

### Native harness with Pollinations (default)

This is Crumb's own agent loop, and the one we want tested most.

```bash
crumb auth login      # connect your crumb.elixpo account; Pollinations comes with it
cd crumb.elipxo       # your checkout
crumb
```

With no `.crumb/agent.json`, Crumb uses its built-in settings: the native
harness and Pollinations models. `/pack` lists the model packs and
`/pack use <name>` switches to another one.

### Claude Code, Codex or OpenCode underneath

Crumb can run an installed coding CLI as its harness. Crumb still owns tool
permissions, workspace confinement, cancellation and output filtering; the CLI
only gets Crumb's own tools through `crumb mcp serve`. Credentials stay in
that CLI's own login, never in `agent.json`. Details:
[Coding-agent backends](../development/coding-backends.md).

Replace the `harness` and `models` blocks of `.crumb/agent.json` (see step 2
for how to create the file) with one of these. The shape matches
`HarnessConfig::CodingCli` in
[`crates/crumb-agent/src/config.rs`](../../crates/crumb-agent/src/config.rs)
and the checked-in examples
([Claude](../examples/agent-config-claude.json),
[Codex](../examples/agent-config-codex.json),
[OpenCode](../examples/agent-config-opencode.json)):

```json
{
  "harness": {
    "kind": "coding_cli",
    "backend": "claude",
    "command": "claude",
    "capabilities": [
      { "provider": "anthropic", "model": "claude-sonnet-5", "reasoning_efforts": ["medium"] }
    ]
  },
  "models": {
    "text": [
      { "provider": "anthropic", "model": "claude-sonnet-5", "effort": "medium" }
    ]
  }
}
```

- `backend` is `claude`, `codex` or `opencode`; `command` is the executable
  on your `PATH`.
- There must be exactly one `text` route, and it must match one entry in
  `capabilities` (provider, model, and effort if set). Use model names from
  the provider's current docs.
- `/doctor` shows the selected backend, whether its executable was found, and
  the model and effort, without contacting a provider.

## 2. Recommended `.crumb/agent.json` for this repository

`.crumb/` is in `.gitignore`, so this file is per machine.

A hand-written `.crumb/agent.json` replaces Crumb's built-in settings
completely, including providers and models. So let Crumb write the file first,
then edit it:

1. Run `crumb` in the repository and type `/permissions sensitive`. Crumb
   creates `.crumb/agent.json` from its built-in settings, with the approval
   mode set to `sensitive-only`.
2. Open the file and set these two blocks:

```json
{
  "permissions": {
    "mode": "sensitive-only",
    "sandbox": true
  },
  "checks": {
    "after_edit": true,
    "command": "cargo fmt --all --check",
    "timeout_secs": 120
  }
}
```

Keep the other keys Crumb wrote (`harness`, `providers`, `models`, `skills`
and the rest).

Why these values:

- **`sensitive-only`** runs ordinary reads and edits without asking and asks
  before sensitive operations. Use `always-ask` while you are learning what the
  agent does. Do not use `full-access` on your main checkout.
- **`sandbox: true`** (the default) confines agent shell commands with
  Landlock on Linux and Seatbelt on macOS. Check it with `/permissions`.
- **`cargo fmt --all --check` as the post-edit check.** Without `command`,
  Crumb picks `cargo check` for a Cargo project. On this workspace,
  `cargo check`, `cargo clippy` and `cargo test` compile every crate and can
  use several GB of memory, which runs small machines out of memory. The fmt
  check is fast and needs no compile. Run clippy yourself when you want it,
  with fewer jobs:

  ```bash
  cargo clippy -j 2 --workspace --all-targets -- -D warnings
  ```

- **AGENTS.md is loaded automatically.** Crumb reads `AGENTS.md` from the
  workspace up to the repository root and gives it to the native agent as
  guidance, so its rules (small work packages, no secrets in AI context,
  provider details out of `crumb-core`, the required checks before merging)
  apply without extra config. It is guidance, not enforcement: review what the
  agent does.

The post-edit check and hooks are attached to the native harness. Whether they
also run under a coding CLI backend has not been checked; run
`cargo fmt --all --check` yourself before pushing in that case.

## 3. Skills

The default skills are already on: `codebase-map`, `failure-autopsy`,
`test-repair`, `safe-refactor`, `security-review`, `plan-execute`,
`web-research`, `github-workflow`, `karpathy-guidelines`, `skill-authoring`,
`crumb-commands`, `crumb-support` and `polli`. For work on this repository,
also load:

```text
/skills load docs-maintainer
/skills load release-readiness
```

`docs-maintainer` helps keep `docs/` and the site in step with code changes.
`release-readiness` is for release branches. Unload anything you do not use
with `/skills unload <id>`; fewer skills means a shorter system prompt.

## 4. Memory

Crumb keeps project and user memory. `/memory` shows the status,
`/memory show` lists entries, and `/memory remember project <text>` (or
`user <text>`) adds one. Useful project entries for this repo:

```text
/memory remember project Never run cargo build, test or clippy without asking; CI compiles.
/memory remember project One work package per branch and PR; follow AGENTS.md.
```

Never put tokens, keys or `.env` contents into memory.

A design for unified memory across projects, sessions and agents is in review
in [#662](https://github.com/elixpo/crumb.elixpo/pull/662). This section will
change when it lands.

## 5. Workflow

1. **One branch per task.** Start from an up-to-date `main`:
   `git fetch origin && git switch -c fix/short-name origin/main`.
2. **Ask for one work package.** Give the issue number and its acceptance
   criteria. Ask for a plan first on anything broad (`plan-execute`), then let
   it work.
3. **Review the diff yourself.** Approvals are not a review.
4. **Run the cheap checks locally:** `cargo fmt --all --check`, and
   `cargo clippy -j 2 …` if you have the memory.
5. **Open a PR and let CI be the compiler.** On a low-memory machine, do not
   run the full `cargo test --workspace --all-targets` locally. Push and let
   CI run clippy and the tests. Read the failures in the PR checks
   (`gh pr checks`, or ask the agent with the `github-workflow` skill) and fix
   them on the same branch.
6. **Commit as yourself.** Agent-written code is still your contribution;
   follow the repository's commit and sign-off rules.
