# Plan: import existing Pi sessions

**Status:** design. The local-discovery portion is mostly already present; this
plan makes it safe and understandable rather than adding a second, unsafe
session mechanism.

## The answer / solution

There are two different things users may mean by “import a Pi session”:

1. **A session created by normal `pi` on this same Mac.** This should be a
   non-destructive *discovery* operation. TiveCode already indexes Pi's normal
   session directory (`~/.pi/agent/sessions`, or `PI_SESSIONS_DIR`) and can list
   and read those JSONL sessions. No copy, upload, or new identity is needed.
2. **A session file from another machine, backup, or export.** This needs an
   explicit, local CLI import that validates and copies the file without ever
   overwriting a local session. It is a later phase, not required to make normal
   terminal-created sessions appear.

A discovered transcript and a live terminal Pi process are different things.
Without the live-session extension described in
`LIVE_PI_SESSION_ATTACH_PLAN.md`, TiveCode can safely **view** any discovered
session but cannot safely control one that is still open in Terminal. It must
not spawn a second `pi --session <file>` process until the user has explicitly
said the original terminal Pi is closed.

## Current behavior to retain

The bridge already supplies the core of same-Mac discovery:

- `sessionsDir()` selects `PI_SESSIONS_DIR` or `~/.pi/agent/sessions`.
- `diskIndex()` walks the normal Pi session files and `fileMeta()` extracts
  their name, working directory, preview, and modified time.
- `list_sessions` returns those sessions; `open {sid}` reads a snapshot from
  disk; `fs.watch` refreshes the list after a terminal Pi writes a file.
- Android already renders the returned `SessionInfo` rows in `SessionsDrawer`.

This means a previously completed terminal Pi session should already appear in
TiveCode after the phone reconnects or refreshes the drawer. The implementation
work is product semantics, safety gates, and tests—not parsing an unknown file
format or synchronising transcript copies.

## Product behavior

### 1. Discover existing sessions (v1)

In the session drawer, add a clear **Refresh Pi sessions** action and an empty
state explaining:

> Sessions started in Terminal on this Mac appear here automatically. Opening
> one shows its saved history. To continue it from TiveCode, first close the
> Terminal Pi session, or attach it using the future live-session extension.

The bridge returns an explicit source/lifecycle field in `SessionInfo`:

| Field | Values | Meaning |
|---|---|---|
| `source` | `bridge`, `discovered`, `attached` | Created by this bridge, found on disk, or owned by a future live attachment. |
| `access` | `view`, `resume`, `attached` | Transcript-only, safe to bridge-resume after confirmation, or controlled by its live attachment. |

Existing bridge drafts/processes are `bridge`/`resume`. A JSONL file found only
on disk is `discovered`/`view`; this is conservative because Pi has no reliable
session-file lock proving whether a normal terminal Pi still owns the file.

Opening a `view` session only reads and displays its snapshot. It must not call
`ensureProc()` just because the user opened it.

### 2. Explicitly continue a discovered session (v1)

Show a **Continue in TiveCode** action only for `discovered`/`view` sessions.
Before the bridge starts Pi, require a confirmation:

> Is this session closed in Terminal? Continuing here starts a new Pi process
> using its saved session. Do not continue from Terminal at the same time.

On confirmation, client sends `adopt_session {sid, confirmedClosed: true}`.
The bridge verifies that `sid` resolves to exactly one indexed file under the
configured sessions directory, loads it, marks that in-memory session as
bridge-owned, and starts Pi with `--session <canonical path>`. It returns
`adopted {sid}` or a user-readable error.

The confirmation is a deliberate safety boundary, not a fake lock. Do not use
mtime, process-name scans, or JSONL tailing to claim that a terminal session is
not live: those are heuristics and can still create two writers.

If/when the live extension is implemented, an active attached runtime is
reported as `attached` and skips this confirmation; commands route to the
extension instead of spawning Pi.

### 3. Import an off-box archive (v2, CLI only)

Do not transmit session files from the phone over the relay in v1. The Mac has
the file, so a local CLI is safer, simpler, and avoids adding large uploads to
the phone wire protocol:

```bash
tivecode sessions import /path/to/exported-session.jsonl
```

The command must:

1. Read a bounded file (default maximum 8 MiB, with an explicit `--max-size`
   escape hatch only for local trusted use).
2. Parse JSONL and validate it through the bridge's transcript/session parser.
   Reject unreadable, malformed, or non-Pi input with no output file created.
3. Require a valid Pi session header and preserve only supported session,
   session-name, message, model, and thinking entries.
4. Allocate a fresh UUID if the imported ID is absent, malformed, or already
   exists locally. **Never overwrite or merge** a local session as an import
   side effect.
5. Write atomically into the configured Pi sessions directory with mode `0600`,
   then print the new sid, final path, and warnings (for example, reminted ID or
   reset cwd).
6. Default the imported cwd to `PI_CWD` if the recorded cwd is absent or not an
   existing allowed local directory. Never cause Pi to start in an arbitrary
   foreign path from an archive.

After the write, ordinary watcher/list discovery makes the session visible;
there is no separate “imported session” storage or alternate transcript model.

## Bridge and wire changes

Keep the protocol small and reuse existing `open` snapshots and transcript
reduction:

| Direction | Frame | Purpose |
|---|---|---|
| bridge → client | `sessions[].source`, `sessions[].access` | Lets the drawer distinguish safe viewing from a bridge-owned runtime. |
| client → bridge | `adopt_session {sid, confirmedClosed: true}` | Explicitly converts one discovered disk session to bridge-owned resume. |
| bridge → client | `adopted {sid}` or `error {cmd: "adopt_session"}` | Definitive result for the confirmation flow. |

There is no client-supplied filesystem path, session-file content, or archive
upload frame. `adopt_session` resolves sid only through the bridge's index and
requires a canonical path under `sessionsDir()`, preventing traversal and
cross-user file reads.

On bridge restart, adoption is not persisted as a separate registry. It is
safe to rediscover a session as `view`; continuing it again requires the same
explicit confirmation. A later live-attachment implementation may provide a
stronger ownership state.

## Implementation phases

### Phase 0 — confirm and document existing discovery

- Add bridge tests that place realistic fake-Pi JSONL files in the configured
  sessions directory *before* bridge startup, including sessions not created by
  TiveCode.
- Verify list, refresh, watcher update, snapshot open, name/cwd/preview, and
  Android drawer rendering.
- Add the drawer refresh action and the explanatory empty/help text.
- Update `ARCHITECTURE.md` to say a disk-discovered session is view-only until
  adoption, rather than implying every `open` warms a Pi process.

### Phase 1 — safe adoption

- Add `source` and `access` to bridge `sessions` frames and Kotlin
  `SessionInfo`; preserve forward-compatible defaults for older bridges.
- Change `open` so a discovered session is disk-only and cannot warm a process.
- Implement and authenticate `adopt_session`; require `confirmedClosed ===
  true`, resolve only indexed canonical paths, reject missing/ambiguous/active
  attachments, then use the existing `ensureProc` resume path.
- Add a confirmation UI and an unavailable/busy state while adoption starts.
- Ensure `prompt`, `abort`, model, and folder actions are disabled for `view`
  sessions; allow copy/search/read-only transcript behavior.

### Phase 2 — optional local archive CLI import

- Extract/reuse a single validated Pi-JSONL import helper from bridge transcript
  code; do not duplicate format parsing in the CLI.
- Implement the local command, atomic writer, fresh-ID collision policy, cwd
  safety policy, and printed warnings.
- Leave phone upload out of scope unless there is a concrete user need that a
  local file transfer cannot address.

### Phase 3 — live session integration

Implement `LIVE_PI_SESSION_ATTACH_PLAN.md`. Its attachment state replaces the
manual “Terminal closed” confirmation only when a verified extension owns that
specific session. It is not a prerequisite for import/view functionality.

## Acceptance and regression tests

1. A completed normal Terminal Pi session present before bridge launch appears
   in the drawer, has the right preview/name/cwd, and opens read-only.
2. A terminal Pi writing after bridge launch appears through the watcher without
   app restart.
3. Opening a discovered session never starts a child Pi process.
4. Continuing it requires the explicit confirmation and starts exactly one
   `pi --session <canonical indexed path>` process after it.
5. Invalid sid, sid outside the index, duplicate indexed files, missing file,
   and false/missing confirmation all fail without spawning Pi or modifying a
   transcript.
6. Existing Tive-created sessions retain current warm-on-open behavior.
7. An attached live session (once implemented) cannot be adopted/spawned as a
   second writer.
8. CLI import accepts a valid archive; malformed input, oversized input,
   collision, foreign cwd, and write interruption leave existing sessions
   untouched; restart discovers the resulting session.
9. Existing bridge v2 and Android `ChatStoreTest` suites pass, plus new
   source/access and adoption cases.

## Non-goals

- Taking over a running Terminal Pi without its extension.
- Concurrent Terminal and bridge writers for one JSONL session.
- Merging two Pi histories with the same UUID.
- Uploading arbitrary files from Android to the bridge/relay.
- Treating filesystem metadata or a `ps` scan as authoritative live-session
  ownership.
