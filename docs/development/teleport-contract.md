# Teleport contract with chat.elixpo

**Draft, for chat.elixpo to confirm.** Nothing here is built on the website
yet. Crumb builds only the parts that need no sign-in (see "What Crumb has
now"). Tracking issue: #651; the channel with chat.elixpo is
elixpo/chat.elixpo#71.

## Goal

`crumb --teleport <chat session id>` run in a terminal fetches a session the
person started on chat.elixpo, imports it under a new id, offers to check out
its git branch, and continues it. Later, the reverse: a terminal session
opens on the website.

## What Crumb has now

- `crumb --teleport <file | - | https://…>` imports a
  [session file](../reference/session-file.md) and continues it. It sends no
  credentials. `teleport_auth()` in `crates/crumb-cli/src/session_teleport.rs`
  is the one place a token will come from, and returns nothing until sign-in
  exists.
- The session file format, version 1, is itself a draft in
  `docs/reference/session-file.md`.
- Crumb reads the optional `session.workspace.git_remote`. It keeps the value
  only if it is an `https://` URL with no user name or password and at most
  512 characters; otherwise it drops it and says so. When this folder's
  `origin` names another repository (compared as `host/owner/repo`, so the
  HTTPS and SSH spellings of one repository match), teleport warns: "This
  session came from <remote>, but this folder's origin is <origin>." It does
  nothing else about it. `crumb session export` writes `git_remote` when the
  local `origin` is an HTTPS URL, without any user name, password or query;
  SSH remotes are never exported.

## Web to terminal: fetching a session

```http
GET /api/crumb/v1/sessions/{id}/export
Authorization: Bearer <device token>
Accept: application/json
```

- **`{id}`**: the chat session id the website shows next to "Continue in
  terminal". 1-64 ASCII letters, digits, `-` or `_`, the same rule as a Crumb
  session id, so Crumb can tell an id from a file path.
- **Auth**: the access token from the device sign-in in section 5 of the
  handoff (a device code flow like `crumb auth login`, against chat.elixpo).
  Proposed scope: `sessions:read`. Crumb will store the token with its other
  sign-ins, never in a session, a log or a file the agent can read, and send
  it only to the chat.elixpo origin. Redirects to another host never carry it.
- **Response 200**: `Content-Type: application/json`, the body is one
  session file, version 1. Crumb treats it as untrusted data, as it treats any
  imported file: new id, mode ignored, no settings or permissions applied.
- **Branch and commit**: `session.workspace.git_branch` and
  `session.workspace.git_commit` (full 40- or 64-character hex SHA) name what
  the website's sandbox was on at export time. If the sandbox pushed the
  branch, add `session.workspace.git_remote` with the HTTPS clone URL
  (optional; no credentials in it; Crumb reads it, see above). Crumb compares these
  with the local checkout and only fetches or switches after the person says
  yes. `workspace.name` is the repository's name, not a path.
- **Size**: the body must be at most 32 MiB; the conversation inside it at
  most 4 MiB (what Crumb resumes). Please send `Content-Length`. Crumb stops
  reading past 32 MiB.
- **Redaction**: the website redacts keys and tokens before export, as
  `crumb session export` does, and writes no absolute sandbox paths.

| Status | Meaning | Crumb shows |
|---|---|---|
| 401 | Token missing, expired or revoked | "Sign in to chat.elixpo again" (command to be named) |
| 403 | Signed in, but not the owner of this session | "This session belongs to another account" |
| 404 | No such session (or deleted) | "No chat session with that id" |
| 409 | The session is running a turn right now | "Wait for the turn to finish, then try again" |
| 413 | The export would exceed 32 MiB | "This session is too large to move" |
| 429 | Rate limited; `Retry-After` in seconds | Waits once if under 10 s, else reports |

Error bodies: `{"error": {"code": "not_found", "message": "…"}}`. Crumb
prints `message` only after stripping control characters, and never more than
300 characters of it.

Questions for chat.elixpo: should the export also mark the web session as
"continued in terminal", and is a session export rate-limited separately from
chat?

## Terminal to web (later)

After the website can import a session file:

```http
POST /api/crumb/v1/sessions/import
Authorization: Bearer <device token>     (scope sessions:write)
Content-Type: application/json
<body: one session file, version 1, at most 32 MiB>
```

`201` returns `{"id": "<chat session id>", "url": "https://chat.elixpo.com/c/<id>"}`
and Crumb prints or opens the URL. The website gives the session a new id,
treats the file as untrusted, and starts it in its own sandbox mode. Crumb
would offer this as `crumb session push <id>`; the same errors apply, plus
`422` for a file the website cannot read.
