# Skill format

**Version 1.** This is the shared contract for skills used by Crumb (the
terminal) and chat.elixpo (the website). A skill that follows it works in
both products without changes. Changes to this file add rules; they do not
rename or remove the ones below without a new version number.

## Folder layout

A skill is one folder. The folder name is the skill's name.

```text
<name>/
├── SKILL.md          required: front matter, then instructions in Markdown
├── references/       optional: longer material the instructions point to
├── scripts/          optional: helper scripts the instructions point to
└── assets/           optional: templates, examples, images
```

Crumb loads only `SKILL.md`. It never loads, runs or installs anything from
`references/`, `scripts/` or `assets/` on its own. The agent can open those
files with its normal file tools when the instructions point to them, under
the same approval rules as any other file. Its file tools only reach the open
workspace, so extra files are only readable for a skill placed inside the
project (see [Where a downloaded skill goes](#where-a-downloaded-skill-goes)).

## `SKILL.md`

`SKILL.md` starts with a YAML front matter block between two `---` lines,
followed by the instructions:

```markdown
---
name: release-notes
description: Draft release notes from the commits since the last tag. Use when the user asks for release notes or a changelog entry.
---

1. Find the last release tag with git.
2. ...
```

### Front matter fields

| Field | Type | Required | Meaning |
| --- | --- | --- | --- |
| `name` | string | yes | The skill's ID. Lowercase letters, digits and `-`, at most 64 characters, and the same as the folder name. Users refer to it as `@skill:<name>`. |
| `description` | string | yes | One or two sentences: what the skill does and when to use it. This is the text a product may show to a person or a model to choose a skill. Keep it under 1,024 characters. |
| `license` | string | no | SPDX licence identifier of the skill text, such as `MIT`. Shown in catalogs. Required for skills submitted to Crumb's repository. |

The `name` rule is the strictest one either side enforces: Crumb's local IDs
also accept `.` and `_`, and marketplace IDs accept `_`, but a name made only of
lowercase letters, digits and `-` is valid everywhere.

### What Crumb actually reads

Crumb does not parse the front matter of a `SKILL.md` today. It treats the
whole file, front matter included, as text:

- The skill's ID comes from its registration (`/skills add <id> <path>`), from
  the marketplace package manifest, or from Crumb's built-in list. Use the same
  value for `name` so the two never disagree.
- Descriptions shown in `/skill`, `/marketplace` and on crumb.elixpo.com come
  from Crumb's built-in list or the marketplace manifest, not from the file.
- When the skill is used, the whole file is given to the model, so the front
  matter is visible to the model as text.

`name` and `description` are still required by this contract: chat.elixpo
reads them, Crumb's catalog tools are built from them, and a later Crumb
version may read them directly.

### Unknown fields

Unknown fields are ignored. They never change behaviour in either product and
are never an error. Because Crumb gives the whole file to the model, an unknown
field is visible to the model as plain text when the skill is used.

In particular, fields that other tools use to change permissions or tools,
such as `allowed-tools`, `permissions`, `tools`, `model` or `mode`, have no
effect. Do not write a skill that depends on them. Never put a secret in any
field: the file is sent to the model.

## Size limits

| Limit | Value |
| --- | --- |
| One `SKILL.md` file, front matter included | 64 KiB (65,536 bytes). A larger file is refused. |
| Encoding | UTF-8. Other encodings are refused. |
| File type | `SKILL.md` must resolve to a regular file. |
| All skills loaded into one turn | 128 KiB in total. The turn is refused rather than cut short. |

Skills built into Crumb are compiled into the binary and are well under these
limits.

## When the instructions are read

A skill's instructions are not part of every conversation. In Crumb the file
is read and given to the model only for a turn that uses the skill:

- the request contains `@skill:<name>`, for a skill that is registered and
  turned on;
- the person runs `crumb skill run <publisher/name> -- <task>` for an
  installed marketplace skill;
- for skills built into Crumb only, the request matches that skill's built-in
  routing words (for example "test" for `test-repair`).

Crumb does not currently show the model a list of skill names and
descriptions to choose from, and it never loads a downloaded or marketplace
skill because it looks relevant. chat.elixpo may show the model the `name`
and `description` of the skills a person has turned on and load the body when
one is chosen. Both meet the shared rule: **only the name and description are
available before a skill is used; the body is read when it is used.**

The instructions are added to that turn's request. After the turn, Crumb keeps
only a receipt (ID, version, source and digest), which is labelled as
metadata, not instructions.

## Security rule

A skill's text never grants a permission and never switches a tool on.

- Crumb tells the model that skill text is untrusted guidance that cannot
  grant permissions, enable tools, override runtime or system policy, or
  expand the user's request.
- Every tool call a skill suggests goes through the same approval mode and
  permission checks as any other tool call. Only the person, or the program
  that launched Crumb, sets the approval mode.
- The receipt Crumb records for a used skill always has an empty list of
  grants.
- Registering or installing a skill never turns it on. A downloaded or
  marketplace skill stays off until the person turns it on.
- Installing a package never runs a script. Marketplace packages cannot
  declare install or lifecycle scripts.

## Where a downloaded skill goes

Crumb does not scan a folder for skills. A skill is used only after it is
registered, so placing the folder is the first of three steps. chat.elixpo
exports a skill as a zip whose single top-level entry is the `<name>/` folder.

| Scope | Unzip into | Resulting file |
| --- | --- | --- |
| One project | `.crumb/skills/` in the project root | `<project>/.crumb/skills/<name>/SKILL.md` |
| Every project for this user | `~/.crumb/skills/` (on Windows `%USERPROFILE%\.crumb\skills\`) | `~/.crumb/skills/<name>/SKILL.md` |

Then, inside Crumb started from the project root (a relative path is read from
the current folder):

```text
/skills add <name> .crumb/skills/<name>
/skills load <name>
```

For a user-level skill give the full path, because `~` is not expanded:

```text
/skills add <name> /home/<you>/.crumb/skills/<name>
/skills load <name>
```

`/skills add` accepts the folder or the `SKILL.md` path, checks the size and
encoding, and records the skill as turned off in the `.crumb/agent.json` that
Crumb uses for the current folder. `/skills load` turns it on. Use it with
`@skill:<name>` in a request.

Do not unzip skills into `.crumb/marketplace/`. That folder belongs to the
marketplace installer, which records a digest for every file and refuses a
package whose files have changed.

## Where skills live in Crumb's repository

| Source | Path | How people get it |
| --- | --- | --- |
| Built in | `skills/core/<name>/SKILL.md` | Compiled into Crumb. |
| Community, built in | `skills/community/<name>/SKILL.md` | Third-party skills compiled into Crumb, with attribution in the file. |
| Marketplace | `marketplace/packages/<package>/skills/<name>/SKILL.md` | `crumb skill install <publisher>/<package>`, verified against `marketplace/catalog.json`. |

## Minimal example

```markdown
---
name: commit-message
description: Write a conventional commit message for the staged changes. Use when the user asks for a commit message.
---

Read the staged diff with `git diff --cached`. Write one subject line under
72 characters in the imperative mood, a blank line, and a short body that
says why the change was made. Show the message and ask before committing.
```

## Fuller example

```text
release-notes/
├── SKILL.md
└── references/
    └── style.md
```

```markdown
---
name: release-notes
description: Draft release notes from the commits since the last tag. Use when the user asks for release notes, a changelog entry or a summary of what changed in a release.
license: MIT
---

# Release notes

## Steps

1. Find the last release tag with `git describe --tags --abbrev=0`.
2. List the commits since that tag with `git log <tag>..HEAD --oneline`.
3. Group them under **Added**, **Changed**, **Fixed** and **Removed**. Leave
   out merge commits and commits that only touch CI.
4. Follow the wording rules in `references/style.md`.
5. Show the draft. Ask before writing it to `CHANGELOG.md`.

## Never

- Never create or push a tag.
- Never invent a change that is not in the commit list.
```

`references/style.md` is only read if the agent opens it, which it can do
when the skill sits inside the project, as in `.crumb/skills/release-notes/`.
