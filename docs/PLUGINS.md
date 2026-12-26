# Plugins: design

What a plugin author reads is `crates/tive-bridge/src/plugins/GUIDE.md` (`tive plugin guide`).
This is why it is as it is. The bar was Rex's "non-terminal blocks" (December 2026): blocks that
are registered at runtime, open files for each other, take part in drag and drop, and have
methods agents can call. There they are drawn like a terminal, and only on a Mac.

## Decisions

- **A plugin is a program that says what to show**, in parts (`list`, `table`, `form`, ...), and
  each app draws those with its own controls: GPUI, Compose, SwiftUI. So one plugin is native on
  a Mac, Windows, Linux, Android and iPhone without knowing of any of them. No web pages.
- **JSON-RPC 2.0, one message a line, over stdin and stdout**, as MCP does it: every agent knows
  how to write that, in any language. Kits for TypeScript/JavaScript and Python make it a few lines.
- **Nothing of ours has another way in.** Files and Viewer are programs of their own that speak
  the same protocol (`tive-bridge plugin files`); switched off, nothing else breaks.
- **The bridge owns the views**, as it does terminals: they go on when an app closes, are the same
  on every device, and come back after a restart with what the plugin asked to keep.
- **Changing a plugin changes what is on screen**: its folder is watched, it starts again, and its
  views are opened again with what was kept. That is how an agent builds one while you look.
- **Files are opened by whoever says they can** (`opens`), and the user decides between several.
- **Agents use a plugin by its methods** (`tive plugin call board add '{..}'`), with data in and
  data out; never by looking at a picture of it.
- **Rows of long lists are asked for when they come into sight**, so 150,000 are as quick as ten.
- **Trust.** A plugin can do what its user can. One that was not there before says who made it and
  what runs, and waits until the user allows it. Those of a project (`.tive/plugins`) can only be
  allowed in a trusted folder, and agents with limits have to ask before they change one (`RUNS`).

## Pieces

| Where | What |
|---|---|
| `crates/tive-bridge/src/plugins/` | `host.rs` runs them and owns views, `manifest.rs` reads `plugin.json`, `files.rs` and `viewer.rs` are our own, `kit/` has the kits, `GUIDE.md` |
| `crates/tive-core/src/parts.rs` | What a view is made of, for the desktop; patches |
| `crates/tive-desktop/src/parts.rs`, `Parts.kt`, `Parts.swift` | Draw it |
| `plugins/` | Others of ours, written with the kits: board, pull requests, database |

## Between bridge and apps

| Frame | |
|---|---|
| `plugins {plugins[], openers}` | All there are and how they stand; on every change |
| `plugin_set {plugin, allowed?, on?}`, `plugin_get {plugin}`, `plugin_remove {plugin}` | Settings |
| `opener_set {ext, plugin}` | Who opens such files |
| `views {views[]}` | What is open: plugin, title, icon, state, note, folder, chat |
| `view_open {plugin, view?, params?, sid}` → `view_opened {view}` | |
| `view_look {view, wide, dark}` / `view_leave {view}` | Starts and ends `view_shown` |
| `view_shown {view, seq, tree}`, `view_changed {view, seq, ops}` | All of it, then what changed: `[path, value]`. After a gap in `seq`, look again |
| `view_event {view, action, value?}` | Someone did something. `action` is what the part said, untouched |
| `view_rows {view, list, from, count, version}` → the same with `rows` | |
| `view_close {view}` | |
| `open_file {path, sid, with?}` → `file_opened {path, with, view?, choices}` | `with` is `tive` if the app shows it itself |
| `plugin_call {plugin, method, params, view?}` → `plugin_answer {result \| error}` | |

## Files on other devices (`media.rs` in the bridge, `gate.rs` in the core)

The bridge serves files over HTTP (`GET /file?path=`, with ranges, `thumb`, `entry` for one in an
archive, and `PUT` to save one): to apps on the same computer at its own port with the token, to
others over a stream of their encrypted connection that starts with `{"http": true}`. `gate.rs`
opens a port on the device that leads there, with a secret in its addresses. So players,
picture views and downloads of the system simply get an address.
