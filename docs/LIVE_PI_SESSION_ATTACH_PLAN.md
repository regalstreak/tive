# Plan: attach TiveCode to a live terminal Pi session

**Status:** Phases 0–2 implemented and tested (bridge `AttachmentManager` +
`apps/pi-extension/tivecode-live`). Phases 3–4 (install UX, terminal status
indicator, reconnect/version hardening) are not started. See
["Implementation status" below](#implementation-status) for exactly what
landed and what deliberately did not.

## Goal

A Pi session started normally in a Mac terminal should be usable from TiveCode
without TiveCode starting a second `pi --session …` process. The terminal and
phone should see the same live session, and the bridge must remain the single
remote/mobile entry point.

Today the bridge can discover a saved session file and resume it, but that
creates its own Pi process. Two processes writing the same live session file is
not safe.

## Chosen direction: a Pi extension, not file watching

Build an opt-in Pi extension, tentatively named `tivecode-live`. Pi extensions
can start session-scoped resources in `session_start`, clean them up in
`session_shutdown`, observe input, agent, message, tool, and session lifecycle
events, and inject a user message with `pi.sendUserMessage()`. That makes an
extension the correct place to represent the *already-running* terminal Pi
runtime.

The extension connects locally to the bridge by Unix-domain socket. It must
never expose a port to the LAN or the internet. The existing bridge-to-relay
path remains unchanged.

This cannot be assumed feasible until the spike proves that the currently
exposed Pi extension API provides all required control and event fidelity. In
particular, its documented public API exposes lifecycle/message/tool events,
`sendUserMessage()`, and `ctx.abort()`, but does not promise raw RPC stream
frames or arbitrary dialog control.

## Future multi-agent support

This design is deliberately an **agent-runtime integration**, not an LLM
provider integration. Adding Anthropic, OpenAI, or another model provider to Pi
does not make a separately started Claude Code or Codex terminal process
controllable. Live control requires that the coding-agent runtime itself expose
a bidirectional control channel for its particular running session.

Keep the bridge boundary generic so later runtimes implement the same local
attachment protocol behind an `AgentRuntimeAdapter`:

```text
Pi extension / Claude Code adapter / Codex adapter
                    │ common local attachment protocol
                    ▼
             Tive bridge + relay + phone
```

For Claude Code and Codex, first perform the equivalent Phase 0 capability
spike against their then-current supported extension, hook, plugin, or app-server
APIs. Hooks, MCP servers, session resume, and transcript files alone must not be
treated as evidence that Tive can attach to and control an arbitrary already-
running terminal session. The required capabilities are stable live-session
identity, event streaming, prompt/steer/follow-up injection, abort, cleanup,
and safe authentication to the local bridge.

The portable, reliable fallback for any runtime is an explicit managed wrapper,
for example `tivecode claude` or `tivecode codex`. The wrapper launches the
terminal-facing agent under Tive control, so there is one writer and full
protocol ownership. It is less transparent than direct attachment, but it is
safe and does not depend on an undocumented API. Do not promise direct
attachment for a runtime until its spike has passed and an adapter has its own
compatibility tests.

## Architecture

```text
normal `pi` TUI + tivecode-live extension
        │ local authenticated Unix socket
        ▼
Tive bridge attachment manager ── existing authenticated relay ── Android app
```

### Extension responsibilities

For each active Pi session, the extension:

1. Starts its socket client only in `session_start`; it does not create a
   background resource in the extension factory.
2. Derives the canonical session ID/file from `ctx.sessionManager` and sends an
   `attach` handshake with the bridge instance credential.
3. Emits normalized, ordered events: session metadata/name changes, submitted
   input, agent busy/idle state, assistant message updates/finalization, tool
   start/update/end, and terminal disconnect/shutdown.
4. Accepts bridge commands only after the handshake is authenticated:
   `prompt`, `steer`, `follow_up`, `abort`, and—only if the Pi API supports it—
   dialog response.
5. Implements prompt commands through `pi.sendUserMessage()` with the matching
   delivery semantics. A busy runtime requires `steer` or `followUp`; idle
   prompts send immediately.
6. Implements abort through `ctx.abort()` and returns a definitive acknowledgement
   only when the extension observes the corresponding terminal state.
7. Closes the socket idempotently in `session_shutdown`, including `/new`,
   `/resume`, `/fork`, reload, terminal exit, and signals.

Place the extension initially at `.pi/extensions/tivecode-live/index.ts` for
an explicitly trusted project, or in `~/.pi/agent/extensions/` for a global
installation. Do not auto-load it in arbitrary projects without user trust.

### Bridge responsibilities

Add an `AttachmentManager` separate from the current spawned-process wrapper:

- A session can have **exactly one writer**: either bridge-spawned Pi or an
  attached terminal extension, never both.
- Bind an attachment to the bridge's existing session ID and validate that the
  claimed session file resolves under the configured Pi session directory.
- Translate normalized extension events into the same bridge transcript/snapshot
  frames Android already consumes. Preserve sequence monotonicity across an
  attachment reconnect.
- Route client operations to the attachment while it owns the session. If it
  disconnects, mark the session unavailable/stale; do not silently spawn Pi or
  write the session file.
- Keep relay authentication, FCM completion forwarding, schedules, and session
  history independent of the transport used by the active Pi runtime.

Use a Unix socket directory owned by the bridge account, for example
`$TIVECODE_STATE_DIR/live.sock`, mode `0700`, with the socket mode `0600`.
Authenticate the first message with a per-bridge secret stored outside the
repository. Peer UID checks are defense in depth, not the only authorization.

## Concurrency and ownership rules

A session is not “controlled by the phone” or “controlled by the terminal.” It
has one active runtime and a serialized input queue.

- Terminal typed input and phone input both enter the extension's queue.
- The queue records source and delivery intent (`idle`, `steer`, `follow-up`).
- Only one item may call `sendUserMessage()` at a time; preserve arrival order
  within each delivery class and show queued state to both clients.
- Terminal Escape/abort and phone abort target the same active run. Repeated
  aborts are idempotent.
- The terminal remains usable if the bridge, relay, or phone disappears.
- A phone reconnect can view the session and submit input only while the local
  attachment is healthy. It never takes over the terminal process by spawning a
  replacement.

Initially, forbid `/resume` into an already-attached session from a second
terminal Pi. The bridge should display “already attached” rather than guessing
which runtime owns it.

## Implementation status

What exists today, concretely:

- **Extension:** `apps/pi-extension/tivecode-live/index.ts`. Connects on
  `session_start`, sends `attach`, forwards `agent_start`/`agent_settled`,
  `message_start`/`update`/`end`, `tool_execution_start`/`update`/`end`,
  `session_info_changed`, and `terminal_user_message` (a terminal-typed
  prompt, taken from pi's user `message_start`; phone-injected ones are skipped). Accepts `prompt` (via
  `pi.sendUserMessage()`, `deliverAs: steer` while busy) and `abort` (via
  `ctx.abort()`). Reconnects every 4s on drop. A standalone fake-bridge test
  harness (`test-harness.mjs`) and README live alongside it.
- **Bridge:** `apps/bridge/index.mjs` — `startAttachmentManager()` listens on
  a Unix socket (`TIVECODE_LIVE_SOCK`, default `$TIVECODE_STATE_DIR/live.sock`),
  authenticates the first `attach` frame against a token
  (`TIVECODE_LIVE_TOKEN`, else `$TIVECODE_STATE_DIR/live.token`, generated on
  first run, mode 0600). An attached session gets a `Session.attachment`
  instead of a `Session.proc`; `ensureProc()` refuses to spawn one for it, so
  there is exactly one writer. Forwarded events are reduced through the exact
  same `onPiEvent`/`applyPiEvent` path a bridge-spawned pi uses, so Android/CLI
  clients need no changes at all — they already understand this session. Phone
  `prompt`/`abort` route through `writeCmd`/the abort handler into the
  attachment socket. Detach (socket close) clears `live`, clears busy, and
  leaves `meta.note` explaining what happened; the terminal `pi` is untouched
  and the file is re-read on next open. A second `attach` for the same sid
  replaces a stale connection (assumed reconnect) rather than dueling; a sid
  the bridge already spawned its own pi for refuses attachment outright.
- **Tests:** `apps/bridge/test/attach.mjs` (`npm run test:attach`, part of
  `npm test`) drives the Unix socket directly as a fake extension: bad-token
  rejection, attach/open/meta.live, prompt routing + user-bubble echo, full
  event reduction to a real assistant reply, no local pi process spawned,
  attach replacement, abort routing, and detach semantics. Additionally
  verified live against the **real** extension and **real** `pi` process in
  this session (terminal `pi -e .../index.ts` streaming into a WS client
  through a real bridge process, zero session files created by the bridge).

Deliberately not implemented yet (do not assume otherwise):

- No protocol version field, heartbeat/ping frames, or bounded-frame limits on
  the wire — Phase 1 called for these; the current protocol is the minimal
  subset that made Phase 0/2 provable end-to-end.
- No dialog forwarding (`extension_ui_request`) — the extension never emits
  one; bridge-side handling of dialogs for an attachment is untested.
- `set_model` / `set_thinking` are explicitly rejected with an error for an
  attached session rather than silently no-op'd, but there is no path to
  actually change them on the terminal's live process.
- No `tivecode extension install` CLI command, no terminal status indicator,
  and no Android/Apple UI treatment for `meta.live`/`meta.note` beyond what
  those fields already render generically.
- Concurrent terminal + phone input ordering/serialization has not been
  exercised beyond "phone prompt after terminal turn ends"; the steer-while-
  busy path is implemented per Phase 0's spike but not stress-tested against
  true simultaneous input from both sides.
- No peer-UID / filesystem permission hardening beyond socket mode 0600 and
  the shared token.

## Phased execution

### Phase 0 — API feasibility spike (no product exposure)

Create a throwaway extension loaded with `pi -e` and a tiny local test server.
Verify against the actual Pi version used by TiveCode:

- `session_start` provides a stable session file/ID for new and resumed sessions.
- `input` sees terminal prompts and exposes `streamingBehavior`.
- `message_update` has enough information to reproduce useful assistant text
  streaming; `message_end`, tool events, `agent_start`, and `agent_settled`
  cover final state and busy/idle.
- a socket command can call `pi.sendUserMessage()` when idle and with `steer` /
  `followUp` while busy.
- `ctx.abort()` aborts the active turn cleanly.
- lifecycle cleanup runs for `/new`, `/resume`, `/fork`, `/reload`, Ctrl-C,
  Ctrl-D, SIGHUP, and SIGTERM.
- establish whether dialogs, model changes, cwd changes, and raw token deltas
  are observable/controllable with public APIs.

**Exit criterion:** document an exact capability matrix. If dialog control or
stream fidelity is unavailable, do not paper over it; either omit that feature
from v1 with explicit UI messaging or choose the wrapper alternative below.

### Phase 1 — local attachment protocol

Define a versioned JSON-lines protocol over the Unix socket:

- extension → bridge: `attach`, `event`, `heartbeat`, `detach`
- bridge → extension: `attached`, `command`, `error`, `ping`

Every frame includes protocol version, attachment ID, session ID, strictly
increasing per-attachment sequence number, and command/request ID where
applicable. Define bounded-frame limits, heartbeats, resume behavior, and
failure codes before implementation. Never send relay credentials or Android
FCM tokens through this socket.

### Phase 2 — bridge adapter and Android reuse

Implement `AttachmentManager`, normalize extension events through the existing
transcript reduction path, and reuse the current Android wire frames. Start with
view, idle prompt, busy state, streamed/final assistant text, abort, and done
notifications. Keep schedules excluded: a scheduled run continues to use a
bridge-spawned Pi session until attachment scheduling has a separate design.

### Phase 3 — terminal UX and install

Provide an explicit CLI command, e.g. `tivecode extension install`, that puts
the extension in a trusted location and explains its permissions. Add a terminal
status indicator/command showing attached vs disconnected. Do not make it a
hidden default in the first release.

### Phase 4 — hardening

Add reconnect, ownership, compatibility/version gating, structured diagnostics,
and a clean uninstall path. Document all new files, socket paths, environment
variables, and deployment expectations in `ARCHITECTURE.md` and `AGENTS.md`.

## Test matrix

Automated tests must cover:

- normal terminal-started session attaches and appears on phone;
- phone prompt while idle arrives once in terminal Pi;
- phone steer/follow-up follows Pi semantics while terminal is streaming;
- terminal input appears on phone;
- phone and terminal simultaneous input serializes deterministically;
- abort from either side stops the same run;
- attachment socket loss leaves terminal Pi intact and prevents bridge spawning
  a competing process;
- bridge restart / extension reconnect preserves the session identity and
  snapshot correctness;
- `/new`, `/resume`, `/fork`, terminal exit, and extension reload detach safely;
- another local user/process cannot attach to or command the session;
- relay and FCM behavior work identically for an attached completion;
- unsupported dialogs and API-version mismatches fail visibly, not silently.

Manual acceptance includes starting Pi normally before the bridge is running,
starting the bridge later, attaching, switching between phone and terminal
mid-stream, turning Wi-Fi off (relay recovery), and force-closing/reopening the
phone.

## Fallback: managed interactive wrapper

If Phase 0 proves the extension API cannot faithfully control a live runtime,
do not use file watching or concurrent `--session` processes. Build
`tivecode pi` instead: it launches the terminal-facing Pi under a bridge-owned
runtime and proxies terminal input/output. It is less transparent—users must
start Pi through the wrapper—but it retains one writer and full RPC control.
