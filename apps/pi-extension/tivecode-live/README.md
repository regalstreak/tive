# tivecode-live

A pi extension that attaches a `pi` session running in a terminal to the local
TiveCode bridge, so the app can show and drive the same session instead of
starting a second `pi` on it. `scripts/install-bridge.sh` links it into
`~/.pi/agent/extensions`; pi sessions started after that attach by themselves.
`/tivecode-status` shows whether the current one is attached.

It dials `TIVECODE_LIVE_SOCK` (`~/.tivecode/live.sock`) with the token from
`TIVECODE_LIVE_TOKEN` or `~/.tivecode/live.token`, which the bridge creates.
Tests: `cargo test -p tive-bridge --test attach`.

## Wire protocol

Newline-delimited JSON over the socket. Extension is always the client that
dials; the bridge listens.

Extension → bridge:

- `{"type":"attach","token","sid","path","cwd","pid"}` — sent once on connect
- `{"type":"event","seq","event":{"type": "...", ...}}` — forwarded Pi
  extension-API events: `agent_start`, `agent_settled`, `message_start`,
  `message_update`, `message_end`, `tool_execution_start/update/end`,
  `session_info_changed`, and `terminal_user_message {text, images}` for prompts
  typed at the terminal (app-sent prompts are not echoed back)
- `{"type":"pong","id"}` — heartbeat reply
- `{"type":"ack","id","ok","handled"?,"error"?}` — result of a `prompt`/`abort` command.
  `handled` means it was a command that starts no turn

Bridge → extension:

- `{"type":"attached"}` — handshake accepted; extension starts forwarding
- `{"type":"ping","id"}` — heartbeat
- `{"type":"prompt","id","text","mode"?:"steer"|"followUp"}` — inject a user
  message via `pi.sendUserMessage()`. `mode` only matters while the agent is
  busy; it's ignored when idle.
  Text starting with `/` runs commands of extensions, skills and templates, and
  `/reload`, `/compact` and `/name`, which pi only knows in its own editor. Its
  other commands are refused with an explanation.
- `{"type":"compact","customInstructions"?}` — call `ctx.compact()`
- `{"type":"abort","id"}` — call `ctx.abort()`

A bad or missing token gets the connection closed with no `attached` reply.

Not forwarded yet: dialogs (`ctx.ui.select/confirm/input`).
