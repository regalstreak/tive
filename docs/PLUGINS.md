# Plugins: design

Users only hear of *blocks*: the + beside their tabs (`offer.rs` on the desktop) lists all that can be one, built in, of one's own, or
still to be got, and `tive block` makes and tries them. "Plugin" is what the program behind a kind is called in the code, in its folder
and in frames; `tive plugin` still works.

What a plugin author reads is `crates/tive-bridge/src/plugins/GUIDE.md` (`tive block guide`).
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
- **Agents use a plugin by its methods** (`tive block call board add '{..}'`), with data in and
  data out; never by looking at a picture of it.
- **Rows of long lists are asked for when they come into sight**, so 150,000 are as quick as ten.
- **Trust.** A plugin says what it may do (`may`), or can do what its user can. One that was not there before says
  who made it and what it may do, and waits until the user allows it; so does one that wants more than before (`Settings::granted`).
  Tive refuses the rest of its wishes (`may::refuses`; what is not in that list needs a plugin that may do everything), and the
  system refuses its program files and network: `sandbox-exec` with `may.sb` on a Mac, `bwrap` on Linux. Where neither works,
  as on Windows, the user is told that it cannot be held. A program cannot be given more while it runs, so one that may
  reach the files of its projects starts again when it is opened in another. Those of a project (`.tive/plugins`) can only be
  allowed in a trusted folder, and agents with limits have to ask before they change one (`RUNS`).

## Blocks on the desktop

Everything on the page is a block with a place of its own: a chat (`chat:<column>`), a single terminal (`terminal:<id>`), a tool (`files`, `changes`,
`browser`, `terminal`; `plugins`, a list of what there is to open, is only there for layouts that have it), and every view of a plugin (`view:<id>`).

- `tive-core/src/layout.rs` knows only names and places: a project has one or more tabs, each a tree of splits whose
  ends are stacks (tabs of blocks), and layers that float above, each with such a tree. `target` says where a held block
  would go, `mended` repairs what was stored, and a layout stored before tabs existed loads as one tab.
- `tive-desktop/src/blocks.rs` adds how they get there (all with one spring, so that edges always meet) and what a hand
  does. `panel.rs` draws the frame: heads, edges, layers, the preview. What is in a block is drawn by whoever it is of.
- A block is laid out at the size it will have and cut off meanwhile, so nothing is laid out anew while it moves.
- Views of the system (message box, web pages, editor, players) lie above all we draw. One that a layer covers, or while
  a block is held, hides; the message box leaves a stand-in.
- The layout belongs to the bridge (`hub/layouts.rs`), one per project folder, with tabs; the app follows it and sends a
  change when a person or an agent is done, never on every frame of a drag. An older bridge has no such frames, and then
  the app keeps the layout in its settings as before; what was there is taken over once, the first time a new bridge is met.

- `tabs.rs` follows that layout, draws the tabs of the project, and has all that is done by key or by name
  (`BlockAction`): beside dragging, there is always such a way. It counts ahead what it sent, so that its own older
  changes coming back do not undo newer ones. With chats of several projects side by side, nothing is taken over.
- A terminal dragged out of its tool is a block of its own, and the tool lists only the others. Closing one, a tool or
  a tab can be undone (`Closed`).


## Pieces

| Where | What |
|---|---|
| `crates/tive-bridge/src/plugins/` | `host.rs` runs them and owns views, `manifest.rs` reads `plugin.json`, `parts.rs` knows every part (mistakes, `settle`, what a view says in words), `own/` has Files and Viewer, `kit/` the kits, `GUIDE.md` is for authors |
| `crates/tive-core/src/parts.rs`, `patch.rs` | What a client keeps of a view: its tree, changes to it, rows of long lists |
| `chart.rs`, `shaped.rs` in the core | Where everything in a chart is; trees and panes made of parts that all apps draw |
| `crates/tive-desktop/src/parts.rs` and `parts/` | Draw it with GPUI: `reading.rs`, `controls.rs`, `lists.rs`, `charts.rs`, `player.rs` (films and sounds), `beside.rs` (edges one can move). `plugins.rs` is the tool in the panel, the page in the settings, and what plugins may ask of the app |
| `Parts.kt`, `PartControls.kt`, `PartLists.kt`, `Views.kt` | The same for Android; `Parts.swift` and so on for the iPhone |
| `crates/tive-mobile/src/draw.rs` | `dressed`: trees for phones with their text parsed and coloured |
| `plugins/` | Others of ours, written with the kits: board, pull requests, database, space. They are in the program (`kit.rs`), for the user to get |

A new part goes into `parts.rs` of the bridge, both kits, `GUIDE.md`, and the three that draw. One
that an app does not know is left out there, and nothing else breaks.

## Drawing, the same everywhere

- **Height.** Lists, tables, code and pictures with `grow`, and boards and splits, fill the page and
  scroll by themselves; a page without any scrolls as a whole. In a row, `grow` is sideways. In a
  card there is nothing left to take, so the bridge drops it there (`parts::settle`).
- **Width.** `wide` is false if any screen that shows the view is narrow: a phone, or a panel under
  600 points. Columns of tables are as wide as what is in them and only grow; what is left over
  goes to the first with words.
- **Rows on demand.** A list with a `count` and no rows is asked for in pieces of 100. A new `version`
  asks again, and the old rows stay until the new ones are there. The kits wait with an answer
  until the view is open, as it may be woken by the question.
- **Typing.** A field that tells with every letter does not take over what comes back meanwhile. Only
  a form keeps what is in it, until it is sent.
- **Phones** move cards by a menu where one drags on a desktop, and send files of their own where one
  drops them there (`PUT /file?dropped=name`, kept for a day).

## Between bridge and apps

| Frame | |
|---|---|
| `plugins {plugins[], openers}` | All there are and how they stand; on every change |
| `plugin_set {plugin, allowed?, on?}`, `plugin_get {plugin, asks?}` (with `asks`, as from an agent, the user has yet to allow it), `plugin_remove {plugin}` | Settings |
| `opener_set {ext, plugin}` | Who opens such files |
| `views {views[]}` | What is open: plugin, title, icon, state, note, folder, chat |
| `view_open {plugin, view?, params?, sid}` → `view_opened {view, waits?}` | `waits` says that the user has yet to allow it |
| `view_look {view, wide}` / `view_leave {view}` | Starts and ends `view_shown` |
| `view_shown {view, seq, tree}`, `view_changed {view, seq, changes}` | All of it, then what changed: `[path, value]`. After a gap in `seq`, look again |
| `view_event {view, action, value?}` | Someone did something. `action` is what the part said, untouched |
| `view_rows {view, list, from, count, version}` → the same with `rows` | |
| `view_says {view, do, ..}` | A toast, a text for the message, a link or something to copy, for whoever looks |
| `plugin_gallery`, `plugin_new`, `plugin_log`, `plugin_restart` | |
| `view_close {view}` | |
| `open_file {path, sid, with?}` → `file_opened {path, with, view?, choices}` | `with` is `tive` if the app shows it itself |
| `plugin_call {plugin, method, params, view?}` → `plugin_answer {result \| error}` | |

| `plugin_shared`, `plugin_share {set, live?}`, `plugin_undo {redo?}`, `view_undo {view, redo?}` | What the views of a plugin share |
| `plugin_check`, `plugin_health`, `plugin_picture` | For whoever makes one. `picture_ask {ask, view, wide, dark}` → `picture_answer {ask, data \| problem}` goes to an app that said `draws` in `browser_host` |

## Shared state (`shared.rs`)

Values by name, one shelf for each plugin and project, in `shared/` of the plugin's data. The bridge has the truth. A program
changes its own copy at once and says so; what comes from elsewhere has `heard`, how many of its own changes were counted in
it, so that something older never overwrites something newer. Steps are kept as patches both ways (100 of them), with a print of the
value on each side: what was changed since in another way is not garbled by undoing, but refused. `live` values are neither
written down nor undone. What is about one screen only (`screen` and `when` of parts) never leaves the core of the app (`Seen::act`).

## Guardrails

`parts.rs` says what is wrong with a tree: unknown parts and colours, things to press without a name, words too small or in the
colour of what they lie on, too many shapes. `health.rs` measures how long it takes until something is drawn after a click, how large
a view is, how often it draws, and its memory; a program over 1.5 GB is ended. `tive block check` opens all views unseen and fails
if anything is wrong. What it may do is held by `may.rs`.

## Drawings, and blocks that lie in others

- `drawing.rs` in the core knows what lies where, what is hit, and where one looks from; the apps only paint. The camera belongs to
  the screen: the plugin never hears of moving and zooming. A shape with an `id` glides to where it is next.
- On the desktop, `parts/drawing.rs` paints and `held.rs` puts living blocks on the ground: `Window::with_zoom` of our copy of gpui
  (`vendor/gpui/TIVE.md`) draws them larger or smaller, sharp, with the mouse and the keys in the right place. What is open beside it, or
  would lie in itself, gets a stand-in.
- `held_live.rs` has chats and files that are held: a chat has a connection, a transcript and a message box of its own (12 at most), a file
  is read and written over the bridge as the Files tool does. A page of the browser is a view of the system, above all that we draw:
  it is itself where all of it is in sight with nothing above it (`HeldBlocks::whole_pages`), and else its picture.
- `poses.rs` makes the pictures for agents: the bridge opens a view that is in no list (`pose-..`), and so is whatever it opens; the
  app draws it in a window that nobody sees, once nothing changes any more. Terminals are left out there, as they would take that size.

## Files on other devices (`media.rs` in the bridge, `gate.rs` in the core)

The bridge serves files over HTTP (`GET /file?path=`, with ranges, `thumb`, `entry` for one in an
archive, and `PUT` to save one): to apps on the same computer at its own port with the token, to
others over a stream of their encrypted connection that starts with `{"http": true}`. `gate.rs`
opens a port on the device that leads there, with a secret in its addresses. So players,
picture views and downloads of the system simply get an address.
