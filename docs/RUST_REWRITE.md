# The Rust rewrite

The old apps, the Node bridge, the relay and the CLI are gone. The Mac app and
the Android app draw what the Rust bridge says. `ARCHITECTURE.md` describes how.

## Decisions

| Part | Choice | Why |
|---|---|---|
| Bridge, relay, client core | Rust | One implementation everywhere, small and fast |
| Mac, Windows, Linux | Rust with GPUI, our own components | One desktop app, no web technology |
| iOS | Swift | Real Liquid Glass |
| Android | Compose | Native scrolling and input |
| Browser | Through the relay; UI undecided | |
| Connection | iroh, our own relay as fallback, WebSocket kept | Direct paths, end-to-end encryption |

Rules: the bridge is the only authority on chat state and clients hold a
replica; UIs receive changes, never whole chats; UIs never parse.

## Crates

- `tive-proto`: message types shared by both ends.
- `tive-bridge`: the bridge. One task (`hub.rs`) owns all state; sockets, agents,
  timers and file reads message it.
- `tive-core`: client logic. `client.rs` keeps a connection, `replica.rs` holds
  the copy and reports minimal changes, `markdown.rs` and `highlight.rs` prepare
  text for drawing.
- `tive-desktop`: the desktop app. `mac.rs` holds the AppKit parts.

Protocol additions, ignored by old clients: `open` with `limit` returns the last
messages plus `start` and `total`; `history {before, limit}` pages backwards;
`blob {blob}` fetches an attachment, which paged clients get by reference.

### Glass

Glass refracts what is below it, and GPUI paints a window as one surface. So the
composer is an AppKit view above that surface with a real `NSTextView` inside,
and the sidebar is glass below it, seen through transparent parts.

### Look

A quiet frame with the page set into it as a rounded, pure black card. The
sidebar holds search (⌘K filters it in place) and then projects, latest first.
A project lists its chats of the last week, five at most; the rest wait behind
"N more", and projects without any behind "older projects". A chat keeps its
place whatever happens to it: a mark on the right says that it works, waits or
finished unseen, and a second line says what it does or asks, from `activity`
and `blocked` in the bridge's `status`. The edge can be dragged. Whatever
belongs to the message being written opens from the composer, right above what
was clicked; only commands open over the window.

Every project has an icon (`projects.rs`): the logo found in its folder, or a
coloured tile with its initials, or what was chosen by clicking it. Choices and
colours are in `desktop.json` under `projects`; chosen pictures are copied to
`~/.tivecode/icons`. Folders that macOS guards, such as Downloads, are never
searched, since looking would make it ask for permission.

### Motion

`motion.rs`. One critically damped spring (28 rad/s, about 220 ms) for whatever
changes place, and a 150 ms fade from 8 points away for whatever appears, both
measured from a 120 fps recording of Rex. Rows in the sidebar are placed by
hand so that they can glide; only those in sight are built.

A sign of work redraws the window with every step, so it moves in few steps
(`ui::working`, ten a second) rather than with the display.

### Memory

An idle `pi` takes 150 to 200 MB, so the bridge starts one when someone types
(`warm`), not when a chat is opened, and ends it after five idle minutes.
Pictures are decoded to the size they are shown at and dropped with the chat:
GPUI keeps anything it decodes itself until told otherwise.

### Agents

pi, Claude Code, Codex, and anything that speaks the Agent Client Protocol
(OpenCode, Cursor, Gemini, Antigravity, Copilot). Tive starts the programs that are installed
and signed in; it never signs in or holds a key. A chat stays with its agent.
Choosing another one hands over: a new chat whose agent is told, with its first
prompt, what was said. The picker has a tab per agent, and settings an agent
lacks are not shown. What an agent may do (`ask`, `edits`, `full`) is decided in
our translators, not by each agent's own modes, which differ in detail.

## Working on it

    cargo test                              # everything
    scripts/install-bridge.sh               # builds and restarts the bridge service
    cargo run --release -p tive-desktop     # uses ~/.tivecode/config.json
    scripts/build-mac-app.sh                # builds and installs /Applications/Tive.app

`TIVE_URL`/`TIVE_TOKEN` point the app elsewhere, `TIVE_OPEN` picks a chat,
`TIVE_BACKGROUND=1` opens without taking focus, `TIVE_KEYS` drives the window
(see `drive.rs`), `TIVE_PREFS` uses another settings file, `TIVE_BENCH=1` measures frames.
Built with `--features pictures`, the `shot@/file.png` step saves the window as a
picture even while the screen is locked; the composer comes as a second file and
glass is not in it.

## Status

Done: the bridge except voice transcription; the client core; the Mac app:
chats, streaming, stop, approvals and typed answers, paging, selection, image
and text attachments, slash commands, model, thinking and folder choice,
schedules, settings, editable shortcuts, menus, notifications.

The app keeps its settings in `~/.tivecode/desktop.json`. The bridge has a
`compact` command, says in `meta.attached` whether a terminal runs a chat, and
ends the turn of a slash command that never starts one (pi reports it as
`handled`); waiting for that turn used to restart pi and run it twice.

Not started or incomplete:

1. Bridge: voice transcription, Windows (named pipes)
2. A relay of our own as fallback; push for iOS
3. Desktop: composer visible to VoiceOver, a composer on Windows and Linux,
   signing and updates
4. iOS on the Rust core
5. Browser
