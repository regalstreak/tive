# TiveCode architecture

Living document. Last verified: 2026-12-24. Change it in the same commit as
anything it describes. `RUST_REWRITE.md` holds the decisions and the roadmap.

## 1. What it is

An app for Mac, Windows and Linux, and apps for Android and iPhone, for coding agents (`pi`, Claude Code, Codex and
others). A background **bridge** on the computer runs the agents and owns every chat;
the apps hold a copy and draw it.

```
Tive.app (tive-desktop) ── ws://127.0.0.1:8787 ──► tive-bridge ── stdin/stdout ──► pi --mode rpc, one per recent chat
Tive on a phone (tive-mobile) ──── iroh, encrypted ─────┘
                                                       ▲
pi in a terminal (tivecode-live) ── ~/.tivecode/live.sock
                                                       └── reads ~/.pi/agent/sessions/*/*.jsonl
```

No server of ours sees a chat. See §5a for how a phone gets through.

## 2. Repository map

| Path | Role |
|---|---|
| `crates/tive-bridge/` | The bridge. `hub.rs` owns all state in one task; `transcript.rs` is the only code that knows pi's message shapes. |
| `crates/tive-bridge/src/translate/` | Agents other than pi, one file per protocol, turned into what `hub.rs` knows from pi. No I/O; tested against recordings of the real programs. |
| `crates/tive-core/` | Client logic: connection, replica, markdown, highlighting. |
| `crates/tive-proto/` | Message types shared by both ends. |
| `crates/tive-desktop/` | The app for computers (GPUI). On a Mac the composer, the editor and the browser are views of the system (`mac.rs`, `panes.rs`); elsewhere `portable.rs` and `portable_panes.rs` take their place under the same names. See §3a. |
| `crates/tive-push/` | Wakes phones through Google. The only part that runs on a server. |
| `crates/tive-mobile/` | The core for phones: `tive-core` behind two functions, JSON in and out. `android.rs` and `apple.rs` are the doors to Kotlin and Swift, `tools.rs` terminals and tunnels. |
| `apps/android/` | The Android app, Kotlin and Compose. Draws what the core tells and holds no logic about chats. |
| `apps/ios/` | The iPhone and iPad app, SwiftUI, for iOS 18 and later. The same as the Android app, file by file. `project.yml` makes the Xcode project; `Drive/` plays taps from a file, for testing. |
| `plugins/` | Plugins of our own that one can get, written with the kits. See §5o. |
| `apps/pi-extension/tivecode-live/` | pi extension that attaches a terminal session to the bridge. See §4. |
| `scripts/` | `install-bridge.sh` (launchd service), `build-mac-app.sh` (`/Applications/Tive.app`), `build-linux.sh` (`.deb` and `.tar.gz`), `look-windows.ps1` and `try-windows.ps1` (use the app on a Windows machine and take pictures), `build-android.sh` (core and APK), `build-ios.sh` (core and app), `share-icons.py` (the Mac app's icons for the phones). |
| `crates/tive-bridge/tests/` | Drive a real bridge over its socket against `support/fakepi.rs`, a stand-in for pi. |
| `docs/LIVE_PI_SESSION_ATTACH_PLAN.md`, `docs/PI_SESSION_IMPORT_PLAN.md` | Older design notes. They mention the removed Node bridge and phone app. |

## 3. The bridge

Service: `~/Library/LaunchAgents/com.tivecode.bridge.plist`, binary
`~/.tivecode/bin/tive-bridge`, log `~/.tivecode/bridge.log`. It listens on
127.0.0.1 only. The app reads the token and port from `~/.tivecode/config.json`.

Env: `PORT`, `PI_TOKEN` (comma-separated allowlist), `PI_CWD`, `PI_BIN`,
`PI_SESSIONS_DIR`, `PI_MAX_PROCS` (4), `PI_IDLE_MINUTES` (5),
`TIVECODE_STATE_DIR`, `TIVECODE_SCHEDULES`,
`TIVECODE_LIVE_SOCK`, `TIVECODE_LIVE_TOKEN`, `TIVECODE_OWNER` (a label).

- **Identity.** A chat is its pi session uuid, chosen by the bridge before pi
  starts (`--session-id`), so ids never change.
- **Processes.** pi gets one `get_state` ping at boot and commands wait for the
  answer, because pi accepts a prompt while starting and then never runs it. The
  least recently used idle process is stopped at the limit.
- **Shared processes** (`shared.rs`). One OpenCode serves all its chats, as nearly all of
  its memory is not for a chat. Each chat keeps a translator that thinks it is alone; calls
  are numbered anew and what comes back goes to the chat whose session it names. It counts
  as one towards the limit, runs in the home folder, and ends with its last chat; if it
  dies, all its chats start over with their next message. `/reload` gives new chats a new
  one. Codex takes too little for this to pay off; Claude Code and pi hold one chat each.
- **Going on.** Claude Code and Codex keep a chat only from its first prompt on. One whose
  process was stopped before that is started again under its name instead of resumed.
- **Ops and `seq`.** Every op carries the chat's own rising `seq`. A client that
  sees a gap opens the chat again; there is no replay buffer.
- **Turn watchdog.** A prompt with no `agent_start` in 30 s restarts pi and is
  retried once. A slash command pi reports as `handled` ends its turn instead.
- **Steering.** A prompt sent during a turn is written as a steer. ACP has no such thing: `acp.rs`
  cancels the turn and goes on with all that was said meanwhile, as one prompt.
- **Steer or wait.** `settings {steers}` (`hub/settings.rs`, changed by `settings_set`) is the same for all devices, and on
  unless the user turns it off. Apps then send with `whenDone: false`; `/steer` and `/queue` before a message, or holding
  the send button on a phone, choose the other way for one. An agent hears it after the step it is on.
- **Branching.** pi's file is copied up to the prompt. Others get a `Fork`: the chat they go on
  from, and the first prompt left out. Claude resumes it with `--fork-session`
  (`--resume-session-at`), Codex cuts it after a turn (`thread/fork`), ACP copies it whole
  (`session/fork`). The first prompt also has what was said as text (`carried`), and the
  translator adds that only if its agent could not take on the memory.
- **Questions.** An agent may ask several at once; they are shown one by one (`Asked`).
- **Agents that use others.** `tive agent` (`agent_run` for agents that speak ACP) starts a chat that belongs to
  the one it is called from (`marks.json`, `Child`). The guide an agent gets names the others here and
  what they can do (`Kind::can`); one that was started by another is told to do its task itself and
  cannot pass it on. Its limits are never wider than its parent's. Whoever waits (`--wait`) polls
  `blocks {for}`; after 100 s it gives up, and once the child is done the parent is told by a prompt that
  starts with `NOTICE`. Pictures of the parent's last prompt go along; those a child makes are put in
  `made/`. Apps show a child in the message that started it: the tool's result has its id
  (`Replica::started_by`), and `Block::say` words it the same everywhere. Lists only show its parent.
- **Where the user is.** Every prompt says what the app runs on (`from`). When that changes, the agent is told
  below what was typed, after `NOTICE`; `tive_proto::typed` takes it off wherever a chat is read back.
  `tive show FILE` (`file_show`) puts a file into the chat: its output lists it, and apps draw a card
  from that (`ChatMessage::shows`). Phones are notified if nobody looks at the chat.
- **Read, quiet, later** (`hub/kept.rs`). `mark {sid, unread | muted | later}` beside `pinned` and `archived`; all
  are in `marks.json` and in the rows of `sessions`, so that devices agree. A chat that is done or needs the user
  while nobody has it open is unread until someone opens it; then its notification goes from other phones. A muted
  one wakes nobody. `later: {until}` (or `{}`: until it is done) takes a chat out of the lists until then.
- **Comments on changed lines** (`hub/comments.rs`). `comment_set {sid, comment: {path, line, removed, code, text}}` keeps
  one per line (without `text` it goes), `comments_drop {sid}` all of them, and `comments_send {sid, text?, whenDone?}` tells
  the agent all at once as one prompt. `comments {sid, comments[]}` goes to all devices, and to whoever opens the chat.
- **Watching a pull request** (`hub/watching.rs`). `pull_watch {sid, on}`, seen as `meta.watchesPull`. Once a minute the bridge
  looks at it while the agent rests, and tells the agent, once each, of checks that failed (all together, when none runs any
  more), of a conflict, and of comments by people who may change the project (`authorAssociation`). Never of what others
  or the user's own account wrote: anyone can comment on a public one, and an agent must not answer itself. It ends when
  the request is merged or closed, or after five rounds of failing checks, with a notice to the user.
- **Issues** (`pulls::issues`). `issues {sid}` answers with the open ones of the repository, each with a `task`: the words an
  app puts into the message box. They are never sent by themselves, as anyone can write an issue.
- **The same task to several agents** (`hub/compare.rs`). `compare {sid, text, attachments?, agents: [{agent, model?, wants?}]}`
  starts each like `start_beside` in a copy of its own, as one `group`; their rows carry `group` and `changes`. One that gets no
  copy does not start, as it would work in the project itself.
  `compare_keep {sid, block}` commits what is left in all copies, merges that one, and removes the copies. What the others
  did stays on their branches, named in `compare_kept`.
- **Usage** (`hub/usage.rs`, `usage.json`). `usage` tells what each agent last said about its plan, and what all chats cost by
  day, to all devices and to `tive usage`; `--left N` fails once less than that is left. `Limit::pace` says whether it lasts.
- **Updating agents** (`hub/updates.rs`). `agents_update {agents?}` runs the update command of each, side by side, and compares
  its `--version` before and after; `agents_update {updates[]}` tells all devices how it goes. Running chats keep their version.
- **MCP servers and skills** (`kit.rs`, `hub/kit.rs`). `kit` lists those of all agents, `kit_set {name, at?, agents[]}` gives a server
  to exactly these. Claude Code and Codex are changed by their own commands, the others in their JSON, with what it was before in
  `*.before-tive` beside it; a file with comments is left alone. Keys and headers go from agent to agent, never to an app.
- **Chats without a project** (`hub/scratch.rs`). The folder `scratch:` in `new` and `set_cwd` makes an empty one of its own under
  `~/.tivecode/scratch`. `move_chat {sid, cwd}` goes on in a project: a new chat that is told what was said, and the old one is
  put away. Only these chats can move, as an agent is bound to the folder it began in.
- **A report** (`hub/report.rs`): versions, what runs and the end of the log, as text to send to someone, for `tive report` and
  the settings of all apps. Keys, the name of the user and what projects are called are taken out.
- **Addresses**: `docs/NETWORK.md` has all that Tive talks to. `tests/network.rs` fails if one in the code is not there.
- **Notices**: `settings` says for all devices whether to tell that an agent needs the user (`tellsNeeds`) and that one is done
  (`tellsDone`), on which devices (`needsOn`, `doneOn`: all, computers, phones or none), and the `quiet` in minutes after midnight. The bridge wakes phones by it (`tell_phones`), the desktop shows its
  own by it, and counts the chats that wait on its icon in the Dock.
- **Keys in a file** (`key_file.rs` on the desktop): `~/.tivecode/keys.conf`, a line for each, several keys in a row, `in terminal`, or
  `none`. Read again when it changes; mistakes are told with their line under Shortcuts. After the first of several keys, what
  can follow is shown. It goes before what is set in the app.
- **Outside of its windows** (`outside.rs`). Links that begin with `tive://` bring the window, a chat (`chat/ID`), a new chat with text
  that is not sent (`new?text=`) or the link of another computer (`pair?`), and nothing else, as any page can have one. Shortcuts, and
  Siri by way of it, use those or run `tive action`. On a Mac there is also a mark in the menu bar with what waits, the start at login
  (`SMAppService`) and the titles of chats in Spotlight, each off until the user wants it.
- **Go to anything on all computers** (`everywhere.rs`): when it opens, each other computer is asked once for its chats, over a connection
  that ends with the answer. By ssh nobody is asked for a password (`connect_quietly`): one that wants one is only offered to switch to.
- **Actions by name** (`actions.rs`; `hub/apps.rs` passes them on). What a key or a menu does has a name, and some take a word more
  (`tab 2`, `run npm test`, `set text-size 15`). The list of commands, `keys.conf` and `tive action NAME` go by the same ones.
  A window says `app_host` when it comes to the front; `action {action?}` reaches the last one as `app_ask`, and `app_answer` comes
  back. An agent asks the user first, as for a terminal, and gets only those in `FOR_AGENTS`: nothing that speaks for the user,
  listens, starts a program or changes what an agent may do.
- **Modes** of `keys.conf`: `[resize]` begins one, `mode resize` turns it on, and until escape every key belongs to it. On a Mac,
  `mac::keys_first` lets keys that begin something in the file past the message box, which is a view of the system.
- **Settings in a file** (`setup.rs`): `~/.tivecode/settings.conf` goes before what is chosen in the app, which stays as it was in
  `desktop.json`. The same table (`SETTINGS`) writes and reads a whole setup to take along, and takes over what fits of a config of
  Ghostty or tmux. What a setup of someone else would run or open up is shown before it is taken.
- **The quick window** (`quick.rs` on the Mac): a small window over any app, by a key that the system listens for
  (`RegisterEventHotKey`), so no permission is needed. Off until a key is chosen under Shortcuts.
- **Saved prompts** (`hub/prompts.rs`). `prompts` tells all devices those there are, `prompt_save {prompt: {id?,
  name, text}}` and `prompt_remove {prompt}` change them. The apps ask for what is `{{like this}}`.
- **Free commands.** `tive help`, `show`, `list` and those about agents are never asked about (`is_ours`).
- **Going back** (`hub/back.rs`). `go_back {message, chat?, files?, then?}` takes a chat back to before a prompt,
  in place; `then` is a prompt to send at once, for one that is said in another way. What it was stays as
  a version (`versions/<sid>/`), and `meta.versions` says which prompts have others (`version {message,
  to}`). Files go back by the trees kept for every turn (`refs/tive/<sid>/`, with the number of its
  prompt), latest first, but for those that changed since. `going_back` says beforehand what would
  happen, `bring_back` takes the last step back back until something is said again (`meta.undone`).
- **Added agents** (`added.rs`, `agents.json`). By a command, or from the registry of the Agent Client Protocol
  (`agent_registry`, `agent_add {entry | command, name}`, `agent_remove`). They speak ACP. Tive downloads
  nothing: `npx` and `uvx` get their packages, pinned to the version that was listed; others have to be installed.
  Their sign-in is their own, so what they say about it is shown. `cannot` lists what one says it does not do.
- **Another agent in the same chat.** `set_model` with another `agent` makes the chat one that Tive keeps itself
  (`Head::moved`, also with pi, whose file is then not the truth: `is_pi` is about the file, `speaks_pi`
  about the protocol). The new one is told what was said (`Place::Taken`); each message keeps whose it is.
- **Pictures for the blind.** A model that says it takes no pictures is marked `blind`. Then another agent looks
  first (`look_first`), and what it says goes along with the prompt.
- **Pull requests** (`pulls.rs`). `pull` tells of the one of the branch, by way of `gh`; `pull_merge` merges it, and
  `pull_task {about, pull}` hands failing checks, comments or conflicts to the agent of the chat.
- **What is left behind.** Agents list all their chats. Those a chat of ours left, by going back or to another
  agent, are in `marks.left` and not shown.
- **Plans.** `meta.limits [{name, used, resetsAt}]` says how much of the plan of a chat's agent is
  used (0 to 1). Claude (`get_usage`) and Codex (`account/rateLimits/read`) are asked in the chat
  after each turn, Antigravity by a command (`Kind::limits`) that all its chats share for a minute.
- **Limits of pi.** pi asks nobody, so each gets an extension (`translate/pi-asks.ts`) that says
  what it is about to do. The bridge answers what the user allowed and shows the rest. Without a
  choice pi has no limits; one is kept in `marks.json`. A pi with limits that did not load the
  extension is stopped before its first prompt. What an agent starts never gets more than it has.
- **Pictures** go by reference; an app asks with `blob` once it shows one. A tool's
  result keeps its pictures (`attachments` of the tool message), shown when the step is
  opened, or in the chat itself if the tool made them (`ChatMessage::is_picture`). A
  reply may name one of this computer (`Block::Picture`), asked for as
  `picture/<message>/<path>`: any picture file, as agents keep theirs in `/tmp`. Those of
  the web stay links, since asking for one tells its server what the address says. The
  bridge holds the newest 6 of a pi chat and finds others in its file; other agents'
  chats keep their newest 40.
- **Sounds** of this computer that a reply names (`Block::Sound`: as a picture, or a line that is only a link to one) are played where
  they stand, from the same address as other files (`Gate`). One at a time; it goes on while the message scrolls away and ends with
  the chat. On Windows and Linux the program of the system opens.
- **One bridge per state directory**, not per port: `bridge.lock` holds a
  heartbeat. A second bridge stands by, answers `/health` with 409, and takes
  over when the owner dies.

## 3a. Windows and Linux

- **Builds** come from `.github/workflows/desktop.yml`, started by hand or by a tag `v…`.
  `packaging/tive.iss` describes the Windows installer, which needs no administrator.
- **The service** (`service.rs` in the core) is a user unit of systemd on Linux. On Windows
  it is a script in the Startup folder, as only those start a program without a window.
- **Keys** are written as on a Mac; `keys::here` makes Ctrl of ⌘. In a terminal, Ctrl and a
  letter belong to the program there, and copying takes Shift as well.
- **The window** has Mica behind it on Windows 11 and a blur on KDE (`sidebar_glass` in `portable.rs`), and its own color
  elsewhere. Where the system draws no buttons (Windows, GNOME),
  `frame.rs` does. Linux gets our font, as none is always there.
- **Agents** that npm installs on Windows are scripts that cannot be given text of several
  lines, so `agent.rs` starts what they would start.
- **The browser** in the panel is that of the bridge (§5m): `portable_panes.rs` draws its
  pictures and sends back what mouse and keyboard do.
- **To look at it on a Mac**, build with `--features elsewhere`: `cfg(mac)`, which `build.rs`
  sets, is then off, and with it all that is a view of the system. Check that it compiles
  after every change to `mac.rs` or `panes.rs`, whose names both sides share.
- **Chats of a `pi` in a terminal** (§4) come by a port of 127.0.0.1 on Windows, which `live.sock` names, with the same token.
- **Dictation** is the same as on a Mac but for that of the system.

## 4. Terminal sessions (`attach.rs`, `apps/pi-extension/tivecode-live/`)

A `pi` started in a terminal with the extension loaded shows up in the app and
can be driven from it, without a second pi writing to the same session file.

- **Transport.** The extension dials the Unix socket `~/.tivecode/live.sock`,
  newline-delimited JSON. Its first frame is `attach {token, sid, path, cwd,
  pid}`; the token is in `live.token` (0600). Frames are in the extension's README.
- **One writer per chat.** The bridge will not start pi for an attached chat, and
  refuses to attach one it already runs, unless that agent was only started
  ahead of time and never told anything. A new attach for the same chat replaces
  the old one.
- **Events** are pi's own, so they go through the same reduction as a process the
  bridge started. `meta.attached` says a terminal runs the chat.
- **Limits.** Model and thinking changes are refused with an error.
- **Commands.** Prompts go with `expandPromptTemplates`, so commands of extensions,
  skills and templates run. `/reload`, `/compact` and `/name` belong to pi's editor;
  the extension does them another way (reloading from a command of its own, once the
  agent is idle) and refuses the others. Its `ack` says `handled` when no turn follows.
  In a chat without a terminal, `/reload` ends the agent, which starts anew.
- **Detach** never touches the terminal's pi.
- pi processes started by the bridge get `TIVECODE_LIVE_DISABLE=1`, so a globally
  installed extension does not attach them back.

## 5. Wire protocol (client ↔ bridge)

Transport: WS text frames, one JSON object each. Auth via `?token=`.
`sid` is the pi session uuid and identifies a chat everywhere.

**Client → bridge**

| Command | Meaning |
|---|---|
| `open {sid, limit?}` | View this chat: replies with a `session` snapshot. Also the recovery path. With `limit`, only the last messages plus `start` and `total`. |
| `warm {sid}` | Someone is typing in this chat: start its agent, so the reply comes sooner. Nothing else starts one before a prompt. |
| `history {before, limit}` / `blob {blob, most?}` | Earlier messages; a picture, which paged clients get by reference. `most` asks for a copy with sides of at most so many pixels, for phones. The answer has no `data` if the picture is gone. |
| `compact {sid}` | Compact the context. |
| `new {localId, cwd?, agent?, model?, thinking?, access?}` | Create a chat; replies `created {localId, sid}`. `agent` is an id from `agents`, `pi` if left out. |
| `hand_over {sid, agent, model?}` | Go on in a new chat with another agent, which is told what was said with its first prompt. Replies `created`. |
| `set_access {sid, access}` | `ask`, `edits` (files freely, asks before commands; the default) or `full`. Not for pi, which never asks. |
| `prompt {sid, text, attachments?, localId, whenDone?}` | Send a message; steering is decided by the bridge. With `whenDone` it waits until the agent is done, if it is busy. |
| `unqueue {sid, message}` / `send_queued {sid, message}` | Drop a waiting message, or send it now. They are in `meta.queue`, survive a restart, and are held after a stop. |
| `branch {sid, message?, edit?}` | A new chat with everything up to the end of that message's turn, or with `edit` up to just before it. Without `message` all of the chat, but for a turn that still goes on. Replies `created`. |
| `files {sid, query}` | Files of the project that fit, best first. |
| `list_files {sid, path}` / `read_file {sid, path}` / `write_file {sid, path, text, modified}` | Files of the project, and nothing outside of it. Answered with `folder`, `file` and `file_saved`, with a `problem` if it did not work. Saving needs the `modified` that reading gave, so that no other change is lost. |
| `servers {sid}` | What listens on a port of this machine, that of the project first (`servers.rs`). |
| `terminals`, `terminal_new {sid, columns?, lines?, run?, key?}`, `terminal_view`, `terminal_resize {terminal, columns, lines}`, `terminal_input {terminal, data}`, `terminal_got`, `terminal_leave`, `terminal_close {terminal, undo?}` | See §5b. |
| `status`, `logs {lines}`, `rename {block, name}`, `undo`, `events_follow {what}` | The bridge itself, and what happens; see §5p. |
| `blocks`, `block_text`, `block_tell`, `block_close`, `start_beside` | Blocks; see §5l. |
| `changes {sid, scope?}` / `diff {sid, path, scope?}` | What is not committed, or with `scope: "turn"` what the last turn changed. |
| `discard {sid, path}` / `undo_turn {sid, path?}` | Take a file, or a turn, back. Files changed since the turn are left alone. |
| `commit {sid, message, paths?, branch?, push?}` / `push {sid}` / `pull_request {sid, title, body}` | Answered with `changes` and a `note`, or the address of the pull request. |
| `abort {sid, id}` | Stop the current turn; replies `aborted {id, sid, busy}`. |
| `set_model {sid, provider, modelId, label}` / `set_thinking {sid, level}` | Applied live, or at next spawn if no pi is running. An agent settles for the nearest level its model has, so it is asked afterwards: `meta.thinkingLevel` is the one in use (null if it has none), `meta.thinkingLevels` those of the chat's model (null until the agent has said). |
| `set_cwd {sid, cwd}` | Move a chat with no messages to another folder. Refused once it has messages: pi binds cwd at session creation. |
| `ui_response {sid, id, value\|confirmed\|cancelled}` | Answer an extension dialog. |
| `list_sessions`, `models`, `list_dir {sid?, path?}` | Sidebar, catalog, folder picker. |
| `set_session_name {sid, name}` | Rename a chat; forwarded to Pi when a process is live. |
| `delete_session {sid}` | Hide from Tive’s list (tombstone in `~/.tivecode/hidden-sessions.json`). Refused while busy. Does not unlink Pi’s jsonl. |
| `list_schedules` / `save_schedule {schedule}` / `delete_schedule {scheduleId}` / `run_schedule {scheduleId}` | Schedules. `save_schedule` answers `schedule_saved` or an `error` carrying a message meant for the user. |
| `speech` / `speech_set {model?, tidy?, key?, told?}` / `speech_download`, `speech_stop`, `speech_remove {model}` / `speech_warm` | What writes down what is said. Answered with `speech`; see §5n. |
| `transcribe {id, sid?, mime, data}` | A recording, WAV or M4A in base64. Answered with `transcribed {id, text \| problem}`. |
| `list_dir {path}` / `make_dir {path, name}` | The folders in a folder, for an app on another computer or a phone: `dir_listing`, with a `problem` if it cannot be read. `make_dir` makes one in it and answers with the listing of the new one. |
| `models {refresh?}` | The catalog again; with `refresh`, looks for installed agents and asks each what it offers. |
| `ping` | Heartbeat; replies `pong`. |

**Bridge → client**

| Frame | Meaning |
|---|---|
| `hello {instanceId, defaultCwd, protocol, paging, models, thinkingLevels, commands, defaultModel}` | On connect. |
| `sessions {sessions[]}` | Sidebar list (pushed on change). |
| `session {sid, seq, meta, messages}` | Full snapshot; resets the client's cursor. |
| `m {sid, seq, msg}` / `a {sid, seq, id, text?, thinking?}` / `d {sid, seq, id}` | Message upsert / streamed append / delete. |
| `meta {sid, seq, meta}` | Session meta changed (busy, model, name, dialog). |
| `rows {rows[], gone[]}` | In place of a further `sessions`, for apps that `introduce` themselves with `rows` in `can`: only the chats that changed since, and the ids of those that are gone (`hub/rows.rs`). The list is sorted by `mtime`. |
| `status {sid, busy, blocked, activity, done?, name?, snippet?}` | Broadcast to every client for every chat; drives the sidebar and notifications. `blocked` means it waits for an answer; `activity` says in a few words what it is doing or asking. Rows in `sessions` carry both too. |
| `schedules {schedules[]}` | The schedule list, pushed on every change. |
| `created`, `ack`, `aborted`, `toast`, `error`, `dir_listing`, `schedule_saved`, `schedule_deleted`, `schedule_ran` | Command results. An `error` carries `code` (`not_found`, `not_allowed`, `bad_request`, `away`, `timeout`, `conflict`, `failed`), `message` and, where known, `next`. |
| `event {event, at, block}` | From `events_follow`; see §5p. |

`ChatMessage`: `{id, role: "user"|"assistant"|"tool", text, thinking,
attachments[], toolName, toolPath, toolCommand, toolDiff, toolResult,
isStreaming}` — the same shape the UI draws.

Multiple clients are supported: each `open`s whatever it is viewing, `status`
goes to everyone, and content ops go to that session's viewers.

## 5a. Phones (`remote.rs` in the bridge and in the core, `link.rs`)

- **Connection.** iroh: QUIC between two public keys, straight through when the
  networks allow it and otherwise by a relay, which sees only encrypted bytes: ours
  or a public one of n0, whichever is nearest to the bridge. iroh left out ours when it
  measured that, which `vendor/iroh` changes (`TIVE.md` there). `tests/speed.rs` measures. `TIVE_RELAYS` names
  others to add, or with `only ` before them to use alone. The bridge does not listen
  for phones until one is paired.
- **Our relay** is `iroh-relay`, unchanged, on our server: `tive-relay.service` with
  `/etc/tive-relay.toml` behind the nginx of `tive-push`. `scripts/deploy-server.sh HOST`
  puts all of `deploy/` there. It is open to anyone, with a limit of 2 MB/s for each.
  `curl 127.0.0.1:9012/metrics` there says how much it is used. UDP 7842, for finding direct
  ways, is closed by the host of the server; those of n0 do that.
- **How many it can take**, measured on that server (two ARM cores) on 2026-12-26: 12,000
  connections at 34 KB each, and some 6,000 messages of 900 bytes a second without loss;
  40,000 a second were too many. nginx had been the limit, at 720. If it is ever full or
  gone, bridges and phones use the relays of n0 by themselves, and direct connections do not
  need any.
- **Watching it:** `uptime.yml` asks from outside every 15 minutes, and GitHub mails if
  nobody answers or the certificate is about to end.
- **Pairing.** `pair`, only from the Mac itself, answers with a link that is shown
  as a QR code: `tive://pair?bridge=<key>&code=<secret>&name=&relay=`. The code
  works once and for 5 minutes. After that the phone's own key is what lets it
  in (`~/.tivecode/devices.json`) until it is removed in the settings.
  The phone shows the name and the start of the key before it connects, and the Mac
  shows the same start under the code.
- **Another computer** gets in the same way, with the link pasted instead of scanned, and says
  `kind: "computer"` when it does (`computers.rs` in the desktop app). `computers.json`, mode
  600, has its key and the bridges it knows. A window looks at one computer, and leaving it
  lets go of all that belongs to it. Each chat side by side has a connection of its own, all
  over one endpoint (`remote::Shared`): two with the same key would push each other off the
  relay. What needs files or programs of this computer asks `Workspace::is_here` first: the
  editor, the Finder, logos, the folder dialog (`dir_listing` stands in for it), and the
  bridge's own buttons.
- **Chats of several computers side by side** (Shift and Return in go to anything, `open_there` in `beside.rs`). Each chat has its computer
  (`Column::computer`). The window is about the computer of the chat looked at: its list, its tools and terminals. Looking at a chat of
  another one crosses over (`cross_over`), and what was arranged around the chats before comes back with them. Files and Changes can be
  kept in sight (`aside.rs`, `Block::There`): their state is laid aside with the chat, hears what its connection tells, and takes the
  place of the window's own while it is drawn (`as_there`). A click or the keyboard looks at that chat first, so that nothing is done
  on the wrong computer; a list that draws its rows later has to say whose they are (`as_drawn`).
- **By ssh** (`ssh.rs` in the core, `reach.rs` in the bridge). A computer in the list can also be `ssh://user@host`. Then the
  `ssh` of this computer runs, with the user's keys, agent and settings, and starts `tive reach` there, which joins its pipes with
  the bridge at `/reach`, and starts one that ends with nobody if none runs. No port or token of that computer leaves it. `mux.rs`
  (yamux) makes many streams of the pipes; each says first what it is for, as those over iroh do: `{hello, name, kind}`, `{port}`,
  `{http}`, `{listen}`. So `Tunnels` and all above it are the same for both ways (`Line`). What ssh asks comes to the app by
  `SSH_ASKPASS`, which is the app's own program (`TIVE_ASKS`), and is shown by `ssh_asks.rs`. A refusal is not tried again by itself.
  `TIVE_SSH` is another `ssh`, as in the tests, which run an `sshd` of their own (`tests/support/sshd.rs`).
- **`tive` for other computers** (`cli/far.rs`, `cli/computer.rs`). `--on NAME[:FOLDER]` makes any command one about that computer.
  The list is the app's (`computers.json`, `computers.rs` in the core). `tive copy` sends one `tar` with a mark at its end (`copy.rs`,
  `/copy`), so that half of it is never taken for all; `tive forward` makes ports of there ports of here, and with `--back` the other way
  round (`lends.rs`), also for the ssh agent. An agent is asked about first, once for each chat and computer (`hub/far.rs`).
  Two connections with one key would push each other off a relay, so commands have keys of their own, made from the first
  one; the app names them (`also`) to the computers it is paired with, and they go when it is removed there.
- **A chat moves** with `tive move` (`cli/moving.rs`, `hub/moving.rs`, `git/moving.rs`): `chat_give` packs what was said and the project as
  a git bundle, with what is not committed as one commit more; `chat_take` unpacks it. A project that is there already is not
  touched: the chat gets a copy of it. The agent begins anew and is told what was said.
  The bundle also has the files byte for byte (`refs/tive/moving-exact`), written there last, as git changes the ends of lines and more by
  its settings and attributes. How lines end on the first computer comes along, and is set for what came only, so that git does not take
  every file for changed; in a copy of a project that is there already, by `extensions.worktreeConfig`.
- **Dragging** to and from another computer: what is dropped on a terminal, a view or Files of it is sent there first and its path of there
  typed (`send_files`). A file dragged from its Files or Changes sets out as a copy when the drag begins (`DraggedFile::taken`), for the
  app it is let go over.
- **`tive pair`** (`cli/device.rs`) shows the code in a terminal, for a computer without a screen; `tive device` lists and removes
  who may connect. Never for an agent. `packaging/docker/Dockerfile` is such a computer.
- **Updates** (`update.rs` in the core, `updates.rs` in the app, `tive update` for a computer without one). A build that was given an
  address and keys reads a signed list there, checks what it gets by its sum, and puts it in place while the app is not looked at and
  no agent works, or when it is quit. The one before is kept (`updates/before`). Any of the keys built in will do, so that one can be
  replaced: `crates/tive-core/examples/versions.rs` makes keys and lists. Linux from a `.deb` and Windows only tell.
- **Terminals of another computer** can be blocks here: `tive terminal attach ID --on NAME` (`cli/attach.rs`) shows one in the terminal
  it is typed in, and leaves out what programs ask a terminal, as the bridge there has answered. The app offers it with the list
  of computers.
- **Packages**: `scripts/build-server.sh` for Linux without a screen (`docs/SERVER.md`), `scripts/make-manifests.sh` for Homebrew,
  winget and the AUR. Neither publishes anything.
- **Links of another computer** open in the browser of this one (`follow_there`): its own ports are made ports here first, and so
  is the port that a sign-in is told to come back to (`links::returns_to`).
- **Without a service** the bridge is started by whoever needs it, `tive reach` or any `tive` of a person, and ends when nobody has needed
  it for half an hour (`State::is_done`, owner `reach`). A service that does not run was stopped by somebody and is left alone.
- **`tive computer setup user@host`** (`cli/setup.rs`) puts the bridge there with one ssh and a small shell script, and makes it a service
  where it can (`tive service`, `service.rs` in the core). For another kind of computer it needs a bridge built for that.
- **Pages of another computer** load through tunnels on a Mac, whose browser is the app's. Only
  ports someone goes to, and those of the project itself, become ports here. If one is taken
  here, another stands in for it and the app shows the real one (`Forwards::there`). Windows
  and Linux need none of it: their pages are loaded by the bridge.
- **Messages** are those of §5, each after a header of four bytes: the length, and
  in the top bit whether it is deflated. A change to this needs a new `ALPN`.
- **Tunnels.** Every further stream of the connection starts with `{"port": n}` and
  is then joined with that port of the Mac. The phone's browser uses it: the core
  listens on the same port of the phone while the browser is open, so pages of
  `localhost` work unchanged, with whatever other ports they ask for. `guard.rs` in
  `tive-mobile` looks at every request before it gets a tunnel: only the app itself may
  ask, and in its browser only pages of the Mac and addresses the user typed. Any other
  site asks the user, for each port. A page of the Mac reaches every port there but the
  one of the bridge.
- **On an iPhone** the browser is a process of the system, so nothing tells its
  connections from those of other apps, and `localhost` goes past every proxy that a web
  view can have. So the core makes a key at each start, which the app puts at the end of
  the `User-Agent` while a page of the Mac is open, and `guard.rs` lets nobody in without
  it and passes it on to nobody. What such a page loads from elsewhere sees it too. A
  website never has it, and so cannot use the ports; to send the browser to one, it has to
  ask (`Web.swift`). Nobody tells which ports a page asks for, so all that `servers`
  knows are led through.
- **Files.** A stream that starts with `{"http": true}` is one request about a file
  (`media.rs`): `GET /file?path=` with ranges, `entry` for a file in an archive (`archive.rs`),
  `thumb=300` for a small picture of whatever can have one, and `PUT` to save one, never over
  another. On the computer itself the same is at the bridge's port, with the token. `gate.rs` in
  the core opens a port on the device that leads there, with a secret in its addresses
  (`Gate::address`), so that players, picture views and downloads of the system simply have an
  address. `Viewer.kt` and `Viewer.swift` show pictures, films, sounds and PDFs on all of the
  screen; `Saves` goes on where a lost connection left it. On a computer they are in the Files
  tool: AVKit and PDFKit on a Mac (`Viewer` in `panes.rs`), while Windows and Linux show what it
  looks like and open it with the system's program. Paths are of the project, or anywhere
  if they say so themselves (`/..`, `~/..`), as whoever asks is the user.
- **Waking.** A phone that sleeps loses connections without hearing of it. When the app
  is back on screen the core sends a `ping`; without an answer within a second and a
  half it connects anew at once, to the direct address it had before if there was one.
- **Start, and a bad connection.** When the app leaves the screen, the core writes the lists, the end
  of the open chat and what was said but not confirmed to `kept-<computer>.json`. It is shown until the
  bridge answers, and what was said is then sent. The ends of the last 40 chats are in
  `chats-<computer>/`, so each opens at once, also without a connection (`Replica::show_kept`).
- **What is open** (`blocks.rs` in `tive-mobile`). `layout` tells the app the tabs of the project with their blocks, and
  what is in none (`loose`). A phone shows one at a time: the number in the tools opens the list, holding a tool does
  too, and swiping on goes to the next. From 640 points on, the chat and a tool are side by side. Arranging is
  `layout_op`, so it changes what the computers show; the phone keeps for itself which one it looks at.
- **Several computers** (`others.rs`). The ones not looked at are followed over small connections of their own, all over
  one endpoint (`Shared`), only while the app is on screen and not when it saves power. `others` has their chats that
  need the user, work or have news. An answer on a notification goes to the computer it came from.
- **Terminals by hand** (`hand.rs` in the core, `keys.rs` in `tive-mobile`). Holding picks a word and its two ends can be
  pulled; `terminal_seek` marks what is found; `terminal_lead` says where a tap leads. The row of keys is kept by the
  phone in `keys.json`: order, own keys, signs, how fast held ones go on. Font, size, weight, spacing, lines and cursor are each phone's own.
  `terminal_clear` tells the core the background and the contrast wanted, and colors that programs chose are put right there (`Clear`).
- **From other apps.** Android takes any files (`Share.kt`), and offers the last chats in the system's share sheet unless Tive
  is locked. On an iPhone an extension (`Share/`) keeps them in the folder of the app group until Tive opens. What an
  agent cannot be shown is put on the computer, and the message names where.
- **The widget** on the home screen of both phones: how many need the user and work, on all computers, and when that was so.
  A tap opens all agents, whose list it counts. The app hands it what it knows while it is open. Closed, it asks with
  `glance`: a short connection to each computer that takes the list of chats and opens nothing, as opening a chat is reading it on
  all devices. For the same reason a connection made off screen opens the last chat only once somebody looks (`owes_open`).
  Android does that about every half hour, when the system finds it cheap (`Refresh`), and after a push. iOS does it when it likes
  (`BGAppRefreshTask`). A computer that was not reached keeps its numbers, and the widget names it.
- **What works, on the lock screen** (Android, off by default). One quiet notification for as long as something works, with Stop;
  the connection stays for that long. On an iPhone it would need a push from Apple.
- **Notifications** ("Tell me when an agent is done") reach a phone whose app is
  closed. The phone sends `register_push {token, key}` on every connection, without a
  token to stop; `remote.rs` handles it and keeps both in `devices.json`. When a chat
  is done or starts to wait for an answer, the bridge seals `{sid, title, text,
  blocked}` with that key (AES-256-GCM, `tive-proto/seal.rs`) and posts it to
  `tive-push`, which passes it to Google. Neither can read it. 410 means the phone is
  gone, and its token is forgotten. The phone shows nothing while the app is on screen.
  Without Google's services, or in a build without `TIVE_FIREBASE`, a foreground service
  keeps the connection instead.
- **Answering where it is.** What is sealed also carries `dialog` (the id of the question, its
  answers, three at most) when a chat waits. A phone shows those as actions and a reply field,
  and an answer goes back as `notice_answer {sid, dialog, value|text}` over a short connection
  of its own, so it also works when no app is open: `answered {ok, why}` says what came of it, or
  that the computer could not be reached. Words are the answer to a question that wants words,
  and the next prompt otherwise; a question that is not open any more is refused, and nothing is
  ever allowed by itself. With the app locked the actions are only taken once the phone is
  unlocked (`setAuthenticationRequired`). The iPhone app is not woken yet: it needs a key of Apple's
  in `tive-push`, and an extension that opens the seal. Until then it tells of what
  happens in the half minute that iOS leaves it.
- **`tive-push`** holds the key of the service account, so that nobody else needs one.
  It runs on our server as `tive-push.service` behind nginx at `https://tive.310898.xyz`
  (`deploy/`), keeps nothing, and allows a phone 60 notifications in ten minutes.
  `TIVE_PUSH_URL` points a bridge elsewhere.

## 5b. Terminals (`shells.rs` in the bridge, `terminal.rs` in the core)

Terminals belong to the bridge and to a folder. They go on when an app closes, end
with the bridge, and are the same on every device. The bridge keeps the last
512 KB of output and sends it to whoever looks, marked `old`.

- **Flow.** An app confirms each piece with `terminal_got` and has at most six on
  the way. One too slow for the output starts over with what is kept (`reset`).
- **Answers.** Programs ask the terminal things (fish waits ten seconds for it). The
  bridge follows along with an emulator of its own and answers, once. Apps never do.
- **Size.** There is one, that of who works in it: whoever typed or resized there within two minutes keeps it while
  others only look, and `terminal_size` tells those whose it is (`by`). Typing takes it over, as does `terminal_take`;
  when that device leaves, it goes to another one that looks.
- **Tabs and splits** belong to the bridge as well: `terminals` carries `tabs`, trees of
  `{terminal}` and `{split, column, ratio, parts}`. `terminal_new` with `beside` splits
  the room of another one, `terminal_split {split, ratio}` moves what is between them.
  Phones show them one by one. Opening and closing them moves as in Rex, measured from a
  recording at 120 Hz (`motion.rs`, and the constants in `terminal.rs`). `terminal_rename {terminal, name}` names the tab it is in.
- **Typing shows at once** (`predict.rs` in the core). On a way that takes longer than 30 ms, a letter is drawn before the program says
  it, but only once one was confirmed since the last return, so that a password never shows. A guess that does not come true
  goes away. Not in programs that take the whole screen.
- **Titles and the bell.** What a program calls itself (`title`) and that it rang (`rang`, until someone types there) are in
  `terminals`, told at most every 400 ms. Titles of a prompt that only say where it is are left out (`shells::worth`).
- **Colors** (`look.rs` in the core, `hub/looks.rs`). `looks` lists the well-known ones, those Ghostty has here and those brought with
  `look_import {name, text}` (Ghostty, iTerm or VS Code). `look_use {name | null, dark}` takes one for all devices, told in
  `settings`. `Look::made_readable` puts colors right that cannot be read on their background. Without one, each app has its own.
- **Looks on the desktop** (`looks.rs`, the page of the settings). Colours can be made: `Look::written` turns them into a file of Ghostty
  that goes through `look_import` like any other. With `looksEverywhere` all of the app has them (`Theme::with`), and glass is mixed
  with them (`Theme::gray`) instead of being ours. Colours that programs choose are kept `terminalContrast` away from what is behind
  that very letter, but for signs that draw something. A program that fills the terminal has its colour up to the edge.
  Movement and contrast follow the system as well (`mac::wants_stillness`). Room between blocks is taken from each of them in
  `Blocks::arrange`, so the layout itself knows nothing of it.
- **The panel** (`panel.rs`). One stack is the panel (`is_panel`, `Blocks::offers`): it always has the tabs Changes, Files, Browser and
  Terminal, and a second row with a tab for each terminal or page (`render_within`). Each of those is a block all the same, which can be
  dragged anywhere; other stacks only have what was put there. The chat of a helper opens in one column, again and again (`open_helper`).
- **The hand anywhere in the window** (`Workspace::listen_to_hand`): the background of the window takes the mouse from what is below it, and
  the window itself is that, so moves, pinches and swipes are listened to from a canvas, before anyone else.
- **The guide** is `GUIDE.md`, whose examples a test tries. `REFERENCE.md` and `COMMANDS.md` are made from the tables in the code:
  `TIVE_WRITE_DOCS=1 cargo test` writes them again, and without it the test fails when they are old.
- **The first page** (`first.rs`) comes once, where no `desktop.json` was. `bringing.rs` looks for the files of other terminals and turns those
  of iTerm (by `plutil`) and kitty into what Ghostty would say, which `setup.rs` reads.
- **Languages** (`lang.rs`). Words are written in English where they are said, and `tr` finds the translation by them; `{name}` stands for what
  differs. Buttons, hints, settings, fields and toasts go through it by themselves (`ui.rs`), other words need it. German is in
  `assets/languages`, others and one's own changes in `~/.tivecode/languages`. A test fails when a translated word is said no more, or
  an action has none. What the user or an agent wrote is never looked up. Large text is `ui::words` and `ui::row`, not `px`.
- **Screen readers and the keyboard.** Whatever is `reachable` (`ui.rs`) can be tabbed to and is a button to a screen reader; it needs
  `aria_label`, as GPUI does not take the words inside for its name. `hint` is what shows under the mouse and is said after the name.
  A message is one article with all of its text, a terminal has what is in sight, and both are only made while someone listens
  (`is_a11y_active`). What appears by itself is said by `mac::announce`. To see what is told, `TIVE_KEYS="read@/file.json"` asks as a
  reader does. Menus that a right click opens also open by `chat-menu` (⇧F10) and `tab-menu`, and arrows go through them.
- **Bars** (`Workspace::bar`, `mind_edges`): the tabs can be at any side, and hide until the mouse is at that edge, as the list of chats does.
  The list is also a block, `chats` in the layout; then nothing is beside the page.
- **From command to command.** Where a shell says that output begins (`OSC 133;C`, as fish does by itself), the core marks the line
  above in the grid, so the mark moves and folds with it. `go_to_command` scrolls there: ⌘↑ and ⌘↓.
- **Where a shell is** (`at` in `terminals`, from `OSC 7`), if that is not where it began. The tab is called so, and a terminal opened
  beside it begins there. A folder of another computer, over ssh, is not taken for one here.
- **Ports of a terminal** (`servers::by_terminal`). Every program in a terminal has `TIVE_TERMINAL` in its environment, by which what
  listens is told apart. It is only looked for once a terminal prints something like “localhost” or “port”, and then every
  10 s until all are gone. On Windows the environment is read out of the memory of each program (`windows.rs`). Not for programs
  of the system on a Mac, which hide theirs.
- **Notices of the desktop** carry the answers of a question as buttons. A `status` that starts a question has `asks` (its id and up to
  three answers); a button sends `notice_answer`, as on phones, which the bridge takes only while that question is open. Sounds are
  made in `sound.rs`.
- **Links** (`links.rs` in the core, `follow.rs` on the desktop). ⌘ and a click opens an address or a file that a program printed, or a
  link it made (`OSC 8`). A link that says another place than it leads to, one with letters that look like others, and one that
  opens another app are asked about first, in terminals, chats and plugins. The phones do the same in `Ask.kt` and `Ask.swift`.
- **Copy mode** (`copy_mode.rs` in the core): going through a terminal by keyboard as in vi, to select, search and copy.
  It uses the vi cursor of the engine; `copy_mode_key` takes every key while it is on, and `copy_mode_says` is the line at the foot.
- **Finding** (`find_in_terminal.rs` in the core): ⌘F in a terminal marks every place, also over lines that were broken.
- **Clear and reset.** `terminal_clear {terminal, reset?}` drops what was kept and prints the line with the cursor anew, so a shell
  goes on where it was, on every device. With `reset` a mode that a program left behind goes as well.
- **Typing in all terminals of a tab** is up to the desktop app: it sends what is typed in one to each (`type_together`).
- **How a program stands** (`says.rs`, `hub/programs.rs`): `says {stand, progress, message}` in `terminals`, from `OSC 9;4`, from
  `tive say`, or from the shell (`OSC 133`) for a command that took over ten seconds. It is at the tab, in the state of the
  block, and `tive wait` goes by it. Typing there takes away how it ended.
- **Notices of programs** (`OSC 9`, `99`, `777`, or `tive notice`) go to the desktop as `terminal_notice`. Anything that is printed
  can ask for one, so the app shows them itself until the user allows it (`programsTell` in `settings`). Phones do not get them yet.
- **Pictures** (`pictures.rs`): those of iTerm (`OSC 1337`), Kitty and Sixel are taken out of the output and kept as files in
  `terminal-pictures/`. In their place goes `OSC 5113;picture;ID;COLUMNS;ROWS`, which the core keeps in the first cell, so a picture
  moves and goes with the text. Apps ask for one with `terminal_image {terminal, picture}`. Kitty's ways to name a file are
  refused, as whatever is printed could then read files. Apps send the pixels of a cell as `cell` with the size, for `CSI 14 t`, `16 t` and the pty.
- **Keys and mouse** (`terminal_input.rs` in the core): xterm's, and Kitty's for programs that ask for them, so ⇧Return can be a new
  line. Letters come by way of the system's keyboard (`EntityInputHandler`), so accents and other scripts work. With Shift the mouse
  always selects; with Option a box.
- **New terminals** start as `terminals {program, env, follows}` of the settings says (`shells::Usual`).
- **Paths** (`quick_look.rs` on the desktop): one is put where one types, from those used before or by search, and a file is looked at
  over all else. Files of the tree can be dragged into terminals, the message and other apps. The app tells the bridge which file is
  looked at (`looking_at`), and `tive selected` says so to agents of that project.
- **Undo close.** `terminal_close` with `undo` (what the apps send) takes a terminal out of sight
  and lets it go on for a minute; the app that closed it gets `terminal_closed {terminal, name}`
  and offers `terminal_reopen`, which puts it back in its tab and its split. Without `undo`, as
  `tive close` does it, it ends at once: who stops a server wants its port. What shows an agent's
  own command always ends at once. A bridge that starts anew ends what was closed.

Tabs of the browser belong to the app and the folder, not to the bridge: each device
has its own (`browser.rs`, `Web.kt`). A page may open others only on a click; they
become tabs that still know their opener, which logins rely on. Pages are told
that they are in Safari, or Chrome on the phone: many sites send an app's web view a
page for old browsers. `Opener` in `panes.rs` answers what a page asks of a browser:
dialogs, files to upload, downloads, ⌘-click, links into other apps, failures. The phone keeps the
addresses but frees the pages when the browser is left.

## 5c. `tive`, for agents (`cli/` in the bridge, `agents.rs` and `agents.js` in the app)

A command with which agents use the terminals and the browser that the user sees. It is
the bridge's program under another name (`~/.tivecode/bin/tive`, linked at every start),
and asks the running bridge over its socket with the token of `config.json`. Being a
shell command, it falls under whatever the agent has to ask for before it runs one.

- **Who knows of it.** `GUIDE` is added to the system prompt of pi, Claude Code and Codex,
  by `tivecode-live` for a pi in a terminal. ACP has no place for it, so those agents get
  the same as tools (`mcp.rs`): `tive mcp`, passed as `mcpServers` when a chat opens. Each
  tool runs a `tive` command, so there is one way in and one permission. `TIVE_CHAT` says which chat asks (`shared` in a process
  of several, where OpenCode's `OPENCODE_SESSION_ID` says it), `TIVE_HOME` where the
  bridge keeps its state; the folder is on their `PATH`.
- **`tive agent -- TASK`**, `list`, `read`, `wait`, `tell`, `close`: see §5l.
- **`tive run -- COMMAND`** gives a command a terminal of its own (`terminal_new` with `run`).
  It stays when it has ended, with `job {command, by, again, has_ended, code}` in
  `terminals`; `--wait` ends as the command did. After a reboot only those with `--again`
  start again: anything else could do harm a second time.
- **`open` leads here too** (`opener.rs`). An agent should not have to remember Tive, so beside `tive`
  lies an `open` (`xdg-open` on Linux; nothing yet on Windows), which is the same program: web
  addresses go to the browser, files beside the chat, pages of the project to the browser as pages.
  With options (`open -a Safari`), for folders, installers and other schemes, or without a bridge, it
  is the one of the system. `BROWSER` says the same to programs that go by that. It is first on the
  `PATH` of agents and of `tive run`, whose login shell would put the system's first; terminals that
  the user types in are left as they are, but for `BROWSER` if they turn that on in the settings. A program that asks macOS directly still gets past it.
  While the user is at a phone (§5u), an address opened that way, or with `tive open`, also opens there, in the
  chat it came from (`device_asked`); pages that an agent opens for itself do not.
- **Pages of the project** (`site.rs`): the browser takes no `file://`. `page_file` gives a page an
  address on a port of its project, with a secret that becomes a cookie. Nothing outside the project
  and nothing hidden is given, except from a hidden folder that a page was opened from.
  `sites.json` remembers ports, so that tabs load after a restart.
- **A wrong command** fails and says which was meant (`meant`); `tive help browser` is only about that.
- **One table of commands** (`cli/help.rs`) is the help, the completion and the tests alike, grouped
  by what one wants to do, each with an example. `tive help`, `tive help TOOL`, `tive TOOL --help`.
- **Every failure has a code** (`failure.rs`): `not_found`, `not_allowed`, `bad_request`, `away`,
  `timeout`, `conflict` or `failed`. Error frames carry it, `tive` exits with a number for it (1 failed,
  2 asked wrong, 3 not found, 4 not allowed, 5 does not fit, 6 away, 7 took too long), and with `--json`
  it comes as `{code, message, next}` on stderr. `run --wait` and `wait` still end as what they waited for.
- **`--json`** gives one value on stdout for every command that prints something; for people the same
  is a calm table of short ids, in colour only on a terminal and never with `NO_COLOR`.
- **Ids** are the start of an id, a name or a title, without case; when several fit, it says which
  (`cli/bridge.rs`, `pick`). `tive ids` prints id and name for scripts and completion.
- **`tive api`** lists and calls every method meant for others, from one table (`cli/api.rs`) which
  `docs/API.md` is made from, kept in step by a test. A method that is not in it cannot be called;
  those that act for the user are the same frames as the commands, so the bridge asks as it always has.
- **`tive events`** follows what happens (§5p). **`status`**, **`logs`** (the ring kept by `log!`),
  **`rename`**, **`undo`** (the last terminal closed here, within its minute) and **`wait --for
  done|waiting|idle|text|port`** are the rest of it.
- **Reading a terminal** (`term_text.rs`) is text, the colours it had, or a page: `--format
  text|ansi|html`, and `--unwrap`, `--trim`, `--all`.
- **Completion** for bash, zsh, fish, PowerShell and nu (`cli/complete.rs`) comes from the same table
  and asks the bridge for ids as one types; `tive completion --install` only says where it goes.
- **Asking twice** with one `--key` makes one of a terminal, an agent or a view, and gives the first
  answer again (`hub/api.rs`, `Keys`).
- **Pictures pasted into a terminal** go as `terminal_picture`; the bridge keeps them for a week
  in `pasted/` of its state folder and pastes the path, which agents take for the picture.
- **Terminals** are the bridge's: `terminal_text` (with `format`, `unwrap`, `trim`), `terminal_type`, `project`.
- **The browser** is that of the Mac app if one is open and its settings allow it
  (`browser_host {on, allowed}`): the bridge passes `browser` on as `browser_ask`, and
  `browser_answer` back. Otherwise it is the bridge's own (§5m). A no in the settings holds
  for both. Every project has its own tabs. Passwords that were typed are never read back.

- **What it may do.** It reaches past the limits of an agent, so the bridge asks once per
  chat before the agent types into a terminal, or clicks, types or runs scripts in the
  browser. Not for pi and with full access, which never ask. An agent that hides which
  chat it is (`TIVE_CHAT`) gets around this; it is a guard against mistakes and pages that
  talk an agent into something, not a sandbox.
- **Pages** cannot change what an agent reads: scripts of ours run in a world of their own.
  Only `eval` runs in that of the page.

## 5w. Skills, and agents that Tive did not start (`kit.rs`)

`skill_set {name, agents[]}` has exactly these agents use a skill: there is one folder of it and links to that. If the
agent it lies with is to lose it, the folder moves to one that keeps it; the last one never goes. `tive setup add` gives
agents a skill `tive` in the same way, for those started outside; `status` says whether it is of this version. It is
refused to agents, as commands of `tive` are otherwise run without a question.
With `--hooks`, Claude Code and Codex in a terminal of Tive also run `tive say` when they start, wait, go on and end (`HOOKED`: in
`settings.json` and `hooks.json`, silent, never failing, nothing outside our terminals). Codex wants the user to trust them first.
Pi and OpenCode load a program instead (`LOADED`, `says/`): one file in their own folder, which says the same and is only touched if it is ours.
OpenCode does not tell its plugins that it ends, so what it said last stays at the tab until the next command. After `say none`, the end of
a long command makes no mark (`Shells::say`): the user ended it.

## 5v. Several accounts of an agent (`hub/accounts.rs`)

Claude Code and Codex keep all of theirs in one folder, which a variable names (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`). A
further account is a folder in `accounts/` with a sign-in of its own; settings, skills and the chats in it are links to
the usual one, so a chat goes on under another account. The user signs in in a terminal by the agent's own command, and
the bridge never reads what that writes. `account_use {sid, account}` is for the chat and the new ones of its project;
`meta.account` says which it has, and plans are told apart as `agent@account`. The app that asks for a sign-in is told the
terminal it runs in (`terminal_started`), so that it can show it.

## 5u. Only the device in use makes a noise (`hub/attention.rs`)

Apps say `used {phone?}` every half minute while the user does something there: a computer goes by the system (any app,
on a Mac) or by its window, a phone by what is tapped in the app. While that is a computer, phones are woken three minutes
later, and only if the question is still open or the chat still unread. While it is a phone, other apps get `status` with
`elsewhere` and say nothing. `oneDevice` in the settings turns it off.
The end of a turn that the user stopped, or of a helper that another chat waits for, is no news: `status` has `known` then,
and there is no mark, sound or notice.

## 5t. All agents at once (`roster` in the core, `roster.rs`)

`roster` sorts the chats of every project into who needs the user, works, is done and unread, or was put away. The
desktop shows it as a page (⌘⇧I) on which questions are answered in place; `tive agents` prints it, where an agent sees
its own project only. Phones have it too (`Roster.kt`, `Roster.swift`), with the other computers of the phone in the same
lists: the core tells `roster`, the ids of each list, so that all apps sort alike, and an answer there goes the way of one
in a notification, which only counts for the question it was meant for. Rows and `status` carry `since`, `dialog`, `changes` and `outcome` for every chat for this.
its own project only. Rows and `status` carry `since`, `dialog`, `changes` and `outcome` for every chat for this.
On the desktop it has those of the other computers too (`everywhere.rs`): while the page is open there is a connection to
each that can be reached without a question, and answers go over that. When it closes, so do they.
An agent that keeps a plan (`Out::plan`: ACP, Codex, Antigravity's `update_steps`, the todos of Claude Code) has how far it is
before what it does, as in “2/5 · Running tests”, in every list and notice.

## 5s. Being heard while an agent writes

Claude Code hears a message only once it has written all it wanted to, unless that has `priority: "now"`. It gets
that while it writes or thinks, but not while a tool runs or is asked for, as it would end the tool. It then ends the
turn as aborted and begins another by itself; `breaks_off` keeps the first from looking like the end.

## 5r. Git beyond a commit (`git/parts.rs`, `git/past.rs`)

Commands: `stage {path?, lines?, on}`, `git_log {skip}`, `faces {skip}`, `commit_files {commit}`, `uncommit`, `put_aside {title?}`,
`bring_out` and `drop_aside {commit}`, `take_side {path, theirs}`, `git_finish {gives_up?}`, `bring_in {branch}`,
`conflict_task`; `commit` takes `staged`, `diff` takes `commit`. All but the lists are answered with `changes`.

- **What is chosen** for a commit is git's own index and nothing of ours, so other programs see the same. A line is
  named as the diff shows it (its number, and whether it was removed); from the last commit, the index and the file it
  is worked out which are chosen, and the index gets a blob with only those. The file is never touched.
- **Nothing counts as solved** that still has the marks of a conflict in it, and nothing is committed before.
- **Whose it is:** `faces` (`faces.rs`) tells who the people of that part of the history are at GitHub, by the address in
  their commits, with a small picture each. It asks through `gh` and keeps the pictures in `faces` for a month. An app
  asks only if the commits came with an `email`, which older bridges do not tell, and shows initials until then.
- **Large:** at most 2,000 files are told (`more` says how many were left out), and 1,000 new ones read to count lines.

## 5q. Secrets (`secrets.rs`, `hub/secrets.rs`)

A key of the user that an agent may have used and never sees. The agent asks (`secret_ask {name, host,
how, why}`), the user types it on a card (`dialog.method` is `secret`), and the app sends `secret_give`, not
`ui_response`, which would go to the agent. From then on the agent names it, and the bridge makes the request.

- **No way out.** No frame has a value in it, there is no method that gives one, and `Hidden` can neither be
  printed nor serialized. It is taken out of the frame before anything else looks at that, is only in the
  memory of the bridge, wiped when dropped, and gone when the bridge stops. An app does not send it later if
  it is not connected, and a notification cannot be answered with one.
- **One host, by HTTPS**, in one header. No redirects, no proxy, not to this computer or an address: an agent
  could have a server there. Headers with which it would get the answer in pieces or packed are refused.
- **What comes back** is searched for the value, also as base64, hex, in addresses and in JSON. A server that
  makes something else of it, or gives another key in exchange, is not caught: the user decides on the host.
- **Every chat asks**, also one with full access and one of pi: once to read, and for each change until
  the user allows them for the chat. Secrets belong to a project.
- **Not for programs.** What an agent starts can tell it all it was started with, so there is no way to put one
  into the environment of a command.
- **Limits.** Agents run as the same user. The memory of the bridge is closed to others on Linux and in release
  builds on a Mac, but one that sets out to attack the computer (reads keys as they are typed, replaces the app)
  is not held off by this. It could also answer the question whether to use a secret, as with any question here.
`tive secret request --output FILE` saves an answer, so that an agent can have a picture, a voice or music made by a service. The
command writes the file, not the bridge, so what the agent may write stays what it was.

## 5p. What happens, as frames (`hub/events.rs`)

`events_follow {what: {block | cwd | all}}` answers `events_started` and then one `event {event, at,
block {id, kind, title, state}}` each: `opened`, `state`, `renamed`, `closed`, for chats, terminals,
pages and views alike. It is the same for `tive events`, an app and a plugin. Nothing is emitted until
someone follows, and what changed is what is new against the last look (every 400 ms), which keeps
every kind of block in one place. An agent hears of its own project only: the folder of its chat
decides, and `all` is for a person at this computer.

`status`, `logs`, `rename`, `undo` and the idempotency keys are in `hub/api.rs`; every error frame gets
its `code` in `State::send`, so no place has to remember.

## 5j. The holder (`holder.rs`, and `held.rs` on the bridge's side)

Terminals do not belong to the bridge's process but to a small one beside it, `tive-holder`,
so that they go on while the bridge is updated, restarted or gone. It is a copy of the
bridge's program started with `hold`, in a session of its own (services end what they
started). The bridge finds it by `holder.json` (port, token, mode 600), or starts it. It
leaves when it has nothing to hold and no bridge.

- It keeps what programs print, counted in bytes, and knows how far the bridge had worked
  through it. A new bridge gets it again and answers only what was asked after that point:
  a question answered twice would be typed into the program.
- **It outlives versions of the bridge.** Its frames may grow but not change.
- After a restart of the computer there is no holder. `terminals.json` and `terminals/`
  have the tabs, names, folders and last output, written with every heartbeat (5 s; those that say
  much once a minute). `returns.rs` decides for each what becomes of it, and `returns` tells it
  beforehand with the reason (`tive returns`, and the settings of the terminal). A plain shell starts once someone looks at it.
  A program comes back only for a reason: `run --again`, `terminal_again` (`tive again`, from the program itself),
  a command the user listed, which has to be the same word for word as output can claim anything, or an agent that
  was seen in a terminal (`by_terminal`, every 30 s) and has a way to go on with its conversation. That line is typed into
  the new shell, for all to see, and only in a trusted folder.
- **Idle ones sleep.** A terminal that nobody looked at and that said nothing for ten minutes is only on disk (`rest`
  in `shells.rs`): what it said and its screen are read again within milliseconds, by whoever wants anything of it. Its
  program goes on. What is on disk is encrypted (`resting.rs`), against backups and not against programs of the user.
- **What each block takes** (`costs.rs`): the memory of all programs that have its id in their environment. The user is
  told of one over the limit (`tive costs`), and nothing is ended.
- If the holder crashes, terminals come back the same way at once, also for whoever looks at them (`holder_lost`).
- **Agents** are in it as well (`Agent::hold`). What a chat looks like follows from what
  the agent said and was told, in that order. So the bridge writes down a *mark* after each
  command, each turn and every 4 MB: the chat, and what its translator knows at that point
  (`live/<sid>.json`). The holder keeps the output after the mark, and the commands with
  where in the output they were given (`note`), which it takes in one step with what was
  written to the agent. The next bridge works through the same again and gets to the same
  point; what the agent got already is not written twice.
- **Only what may still change is written each time.** A long chat has tens of megabytes. Its settled
  messages are in `live/<sid>.<n>.settled`, which only grows; the mark says how much of it counts, and has
  the last ones itself (`Settled` in `live.rs`). If a settled message changes after all, a new file is begun.
- A translator is written down with `serde` and must do no more than that from its state:
  no clocks, no randomness. If a new version cannot read it, the agent is ended and the
  chat says so.
- A mark is also made when the bridge is told to stop, and every 15 seconds of a reply, so
  that little of it is lost when the computer goes off. `<sid>.done` says that a turn got to
  its end before the mark of that was written.
- With no holder left, as after a reboot, a chat that was busy gets
  `meta.problem.interrupted` until it goes on (`cut_off` in `marks.json`). It is not continued by itself: a step may be half done.
- **OpenCode** has one process for all its chats (`shared.rs`). The holder has a *seat* for
  each chat, a small process that is an agent like any other to the bridge. Seats speak to
  the one that has OpenCode (`tive-bridge share`), found by `shared-opencode.json` (port,
  token, mode 600), which the first starts and which ends ten seconds after the last.

## 5i. What an agent runs in the background

Claude Code writes the output of such a command to a file as it comes, and says where
(`task_started` in `translate/claude.rs`). The bridge follows the file in a terminal with
the name of the task, so every app shows it. Closing the terminal stops the task
(`stop_task`); one that ends goes away unless someone is looking. An agent with tasks is
not stopped for being idle, as they would end with it.

Codex says what still runs once a turn is over (`thread/backgroundTerminals/list`) and goes
on telling what it prints, which the bridge writes to `tasks/` and follows in the same way.
pi has no such commands of its own; `tive run` is what it is told to use.

What an agent started with `&` and left running (`left.rs`) is looked for after each turn: programs with the mark of the
chat in their environment (`TIVE_CHAT`) that lost their parent. Each gets a terminal as well, which follows the file it
writes to, if there is one; closing it ends the program. Not on Windows, nor for OpenCode, whose one process has no mark.

## 5h. Copies of a project (`worktrees.rs`)

A copy is a git worktree on a branch of its own. On a Mac it starts with what was built
in the project (`target`, `node_modules`, `Pods`), cloned so that the disk holds it once:
for this project 3 seconds and 70 MB instead of 40 GB, and a first build that takes
seconds. Never copied for real, and nothing that only works where it was made.

## 5g. Kinds of files (`kind.rs` in `tive-core`)

One table says which icon and color a file gets, by its whole name or its ending, and what
its text is colored as. Icons are ours, in `ui.rs`; `scripts/share-icons.py` writes both to
the apps for phones, so run it after a change to either. Markdown opens as a page
(`parse_page`: lines join, tags are left out) with its source a click away, and so do SVGs
on a computer. On a computer the page is a `Transcript` with one message.

## 5f. Keys in the Mac's own text views

The system offers arrows and anything held with ⌘ to every view of a window before the
one that has the keyboard, and GPUI's view takes them although it does not have it. So
`mac::text_views_go_first` hands editing keys to the text view that has the keyboard
(the composer, the file editor) before that happens. With nothing to act on, ⌘A and ⌘C
go on to the chat. `TIVE_KEYS="!alt-left"` presses keys the way the system does and
prints the text and what is selected.

To the system, ⇧Return is Return, which sends; so `ComposerText` makes a line of it before it
becomes a command. ⌃Return puts in U+2028, and is turned into a plain line as well. The scroll
bar is only there when there is more than one line: with a mouse the system always shows it.

All of the composer but its buttons is the text view to the mouse (`ComposerBody`), as the
text itself is only as high as its lines and lies under the placeholder. The system takes the
keyboard from what is hidden, so the composer asks for it back (`lost_keyboard`), unless one
types elsewhere by then.

## 5k. What it looks like (`glass.rs`, `Glass.kt`, `Glass.swift`)

Near-black glass (white in the light) under light from above, with the same numbers in every
app and by one call (`.glass(Glass::Row, ..)`, `.lit(..)`), never by a fill and a border of
its own. When all of it shines, nothing stands out, so there are three kinds:

1. **Bright**, for as little of a page as possible: the message box, what floats, cards, the
   one button to press.
2. **Dim**, with half the light on its rim: what is chosen in a list or among tabs and what
   the user said (`Row`), and dimmer still what can be pressed (`Quiet`).
3. **Carved in**, for what is typed into (`Well`): dark inside, and the light falls on its
   lower lip instead of its top. So a field never looks like what is chosen.

On phones the chat lies on top and slides right off the chats and left off the tools. It has
no edge: what it slides over goes dark towards it. Settings and the like come over everything.
Sheets are one plain surface with the edge of the screen on Android, and the system's on
iPhone. Tools are black, the terminal above all. Tabs of which there are few are marks, and
only the chosen one says its name (`MarkTabs`). Whatever is tapped is felt (`Touch`, `Feel.tap`), unless what it did is.

Color is for what means something, and then a dot is enough: the state of a chat, added and
removed, the accent. The dot is a small lamp (`Dot`, `ui::dot`), the words beside it are not
colored, and work is three dots wherever it shows. A project is a small black card, wider than
high, with a little of its color rising from below; a brighter one shows behind it while a
terminal is open there.

Rows of tabs do not repeat each other: a tool is chosen among tabs with a mark, and what is
open in it, or which changes are shown, among words (`TabStrip`, `ui::tabs`), which a single
page of the browser does without. In both, the same dim mark glides behind the chosen one. A
list goes under what is above it (`goesUnder`) rather than being cut off. What belongs
together is one card, as the message box is, such as a commit with its branch and button.
On phones, what a sheet lies on steps back while it is there (`behindSheet`, `StepsBack`),
with no line around it. On Android a `Pull` says where a sheet is: a finger can catch it at any
time, also on its way out, and once none is on it, it goes where it belongs. Never let the end
of a gesture be the only thing that does so, as the system takes fingers away without a word.
What opens is uncovered like a curtain: it stands still and at most a screen of it is drawn.

## 5p. The layout of a project (`hub/layouts.rs` in the bridge, `layout.rs` in the core)

The bridge keeps where blocks are, one layout per project folder, so that two
windows or two computers show the same and neither can put the other's work away.
A layout has one or more tabs, each with its own blocks; with a single tab no tab
bar is shown. It is kept in `layouts.json` of the state folder and written at once,
atomically. Every change has a number (`rev`) that goes up with it.

- Frames: `layouts {layouts[]}` on connecting and on asking, `layout {folder, rev,
  layout}` to ask for one, and `layout_set {folder, rev, layout}` to change one. A
  change built on an old number is answered with the one that holds, and not
  applied, so an app can build on it again. Every change is told to all as `layout`.
- Only what a person or an agent did is sent, never the outcome of a small window
  or the end of a drag in between: the app sends the layout when the change is
  done, not on every frame of a drag.
- **Which tab one looks at** is each window's own: `followed_from` finds its tab again in what another device
  made of the layout. Only a change that has `looks`, as when `tive block open` puts something there for the
  user, brings all of them along. The `active` that is kept is the one that was looked at last.
- **Undo** (`hub/undo.rs`). Whatever leaves a layout is remembered with where it was, whoever did it, and `undo`
  puts the last of it back: a block, a tab, or a whole project (`project_close {folder}`, which puts away its
  terminals, views and chats). It all runs on for `undoFor` seconds, a setting. The app has the same for its keys.
- `tab_to {at, to}` moves a tab to another project; terminals and pages go along, tools and views stay.
- An older bridge does not know these frames: the app then keeps the layout itself,
  as before. What the app had in its settings is taken over once.
- `tive block list|open|move|split|float|fill|focus|swap|resize|close` arranges it from
  the command line, with `--json`. The change is made in the bridge, so it works whether
  or not an app is open; an agent arranges only the project it works in.
- **Terminals** are blocks, each of them (`terminal:ID`), behind the same tabs or side by side like any other. `terminal` in a
  layout, from before or from whoever asks for “terminal”, means all of the project that are nowhere yet: the app puts them
  there (`unfold_terminals`) and starts the first one if there is none. In commands it means the one in sight (`stands_for`).
- **Web pages** are blocks as well: `page:KEY` in the layout (`browser.rs`); `browser` stands for them as `terminal` does
  (`unfold_pages`). One that another page or an agent opens comes behind the one used last. The
  desktop app keeps the page itself; its address is with the bridge (§5l), so it comes back after a restart and on
  other devices. With an older bridge it is in `desktop.json`. A closed page stays loaded and quiet for a minute (`parked`),
  so undo brings it back as it was, with what was typed in it.
- **Pages that nobody looks at** give their memory back after half an hour (`asleep.rs`, a setting, Mac only: elsewhere
  pages are the bridge's). What WebKit calls their interaction state stays, so they come back where they were, for a person
  or an agent. One that plays or listens, or in which something was typed, stays loaded.
- **Dragging out of a block** (`dragging.rs`): files (`DraggedFile`), pictures of a chat, which become a file once they are
  dragged, code (`DraggedText`, by its “Copy”), and text that is selected in a chat or a terminal, once the mouse is over it (`lifts`). A terminal types them, the chat takes them into the message.
- A page whose process ended loads again and says so; the third time within a minute it stays down until one asks.
- `to-window` moves a block to what another window of the project looks at, or to a tab and a window of its own (`send_away`).
- **Tabs to use again** (`hub/saved.rs`). `tab_save {name}` keeps the tab in front with what its terminals run, for all projects;
  `tab_use` opens it as a new tab and starts them. An agent without full access has to ask first, and the question says what
  would start. Apps send `folder`, `tive block save|use|forget|saved` the chat it is run in; one that is not there is refused.

- **Who shows a file** (`open_file`, `open_with.rs`): Tive, a plugin, `browser` (a page of the project) or `system` (the
  computer's own program). The user picks it for one file or for an ending (`opener_set`). `system` only follows a click of
  the user in the app or in our Files, never an agent, and never for what would be run instead of shown (`kind::is_run`).

## 5l. Blocks (`hub/blocks.rs`, `Block` in the core)

Whatever runs is one kind of thing: a `Block` has an id, a kind (chat, terminal, page or the
view of a plugin), a state (working, waiting for the user, done, failed) and the chat that
started it. `Replica::blocks` tells those of the open chat, and every app shows them as cards
above the message box: one small line that says how they stand ("1 needs you · 2 working"),
which opens into a list. `blocks`, `block_text`, `block_tell` and `block_close` work on any;
the last stops what works and puts away the card of what does not.

- **An agent beside another** is a chat that belongs to a chat (`children` in `marks.json`),
  and nothing more. `start_beside {text | message, copy?, agent?, fresh?}` starts one: it is
  told what was said so far (`retell`), has the same model and may do as much, and works in
  the same folder or in a copy (5h). `message` takes one that waits in the queue.
- There is no limit on how many work at once, but agents that start agents end three deep.
- In lists it stands below its parent (`nested`), and what it does moves the parent up.

### The board (`hub/board.rs`, `hub/kinds.rs`, `board.rs` in the core)

Every block of every project, in sight or not, with one id, kind, title, state and project, the same
on all devices. Chats, terminals, views and the bridge's own pages stay with whoever runs them and
are gathered; web pages that apps show are kept here, in `blocks.json`, with their address and title.

- `board {folder?}` lists them. `board_follow` does as well, and then tells `board_changed {blocks,
  gone}`, of a moment together. `place` is what a layout calls a block (`terminal:ID`); commands take
  either. The tools of a project (`files`, `changes`, `pull`, `chats`, `browser`, `plugins`) have their kind as id.
- `page_keep {page, address, title}` is how an app says where a page of the layout is. `led` goes up
  when someone else sends it elsewhere (method `go`), and only then do the apps that show it follow.
  Phones follow the board of the open project alone, to save data (`follow_board`), and open such a page at its address.
  A page taken out of the layout is off the board, but is kept for a day so that undo finds it.
- `kinds` is one table of what each kind can do. `block_call {block, method, params}` turns a method
  into the frame that does it anyway, and goes through the same questions to the user; what a view
  does not know goes to its plugin. `block_open {kind, ..}` opens any kind, `hidden` without showing it.
  An agent reaches what is in its project or what it started. `tive call ID` says what one can do.
- **With nothing to see** (`hub/quiet.rs`): `tive forward` and `tive copy` are blocks as well (`quiet_open`, `quiet_says`), for as
  long as the connection of their program, and closing them asks it to end.
- `hello` has `can`, a list of what this bridge knows and older ones do not. An app asks
  `Replica::can` before it uses such a thing, and does as before without it.

### Who is connected (`hub/clients.rs`, `guests.rs`, `features.rs` in `tive-proto`)

An app says who it is with `introduce {device, name, kind, version, can}`, and `clients` lists them, told
to all of them on every change. `can` has the names of `FEATURES`, as does `hello` of the bridge, so each
side can say in words what the other is too old for (`lacks`); a new thing in the protocol gets a line there.
`do:show`, `do:open` and `do:tell` in it are what a device can be asked with `device_ask` (`tive app`).

Programs of others and web pages come in as *guests* the user made (Settings, Devices, or `tive guest`):
each with a key of its own, of which only the hash is kept, a web page only from its one `Origin`. `LOOKS`
and `ACTS` name every frame they may send; all else is refused before it gets anywhere. What is new in the
protocol is so not theirs by itself.

An agent or a cloud that Tive did not start is a guest for one project (`tive guest add NAME --project`). It comes by
`POST /mcp` alone, with its key as a bearer, and `mcp.rs` says which tools it has: those that look, with `--acts` the
terminals too, and never the browser or keys. Each is a `tive` command run in the folder of its project. The bridge still
listens on this computer alone, so from elsewhere it takes a tunnel of the user.

## 5m. The bridge's own browser (`pages.rs`)

A Chromium that is installed anyway (Edge, Chrome, Brave), started without a window when the
first page is opened and ended with the last. It has a profile of its own in
`~/.tivecode/browser`, so none of the user's logins, and is spoken to by two pipes that
nobody else can reach (on Windows by a port, as it has no pipes for that). `TIVE_BROWSER`
names another program.

- `page_open {sid, address}`, `page_go {page, address | to}`, `page_close`; every change is
  told to all as `pages`. Pages belong to a folder and to the chat whose agent opened them,
  and are blocks (§5l). Only http and https are opened.
- **Looking at one:** `page_view {page, width, height, scale, phone, quality}` starts
  pictures (`page_picture`, JPEG), and the next is made once every viewer has said
  `page_got`, so nobody gets more than they can take. `page_leave` ends them.
- **Using one:** `page_input {do: move | down | up | scroll | text | key, x, y, ..}`, in points
  of the page and handled in order.
- Agents have the same commands as with the Mac app, by the same scripts (`agents.js`).
- **What a page says and loads:** `watch.js` runs before the scripts of every page, in both browsers, and keeps the console, errors
  and requests in the page itself. `tive browser console` and `network` read it; a page could change it, so it is information like all else.
- **Pointing at a thing:** `pick.js` runs apart from the page and says what was clicked: the way to it, its HTML and looks. The app
  puts that and a picture of it into the message. For a page of the bridge the app sends `page_point {page, do: pick | picked | unpick}`.
- **Sizes:** `Screen` in `browser.rs` shows a page at the size of a device, made smaller if it is wider than its room.
- **Under menus** a page of the Mac app, which lies above all of ours, makes way for a picture of itself (`Web::set_covered`).
- **Sign-ins of its own:** a project can have cookies of its own: a store of its own on a Mac (`own_logins`), and in the bridge (`page_profile {own}`) a browser with a profile of its own, `browser-own/`.

## 5n. Dictation (`speech.rs` and `ears.rs` in the bridge)

While someone speaks, a wave takes the place of the message box (`voice.rs`, `Voice.kt`,
`Voice.swift`). Stop puts the text in the box, after what was there; send sends it unseen. The
bridge writes it down, so there is one choice of model for all devices, and one kind of quality.

- **Models.** `gemini-transcribe-1` with a key of the user; the same by way of OpenRouter, if pi
  is signed in there; Qwen3-ASR or Whisper Turbo on the computer, downloaded once and checked by
  hash; and models other apps have downloaded (`PLACES`). Until the user chooses, `best` does:
  what is good and on the computer, then Google with a key that is there, then OpenRouter, then
  the smaller ones. The `news` in `speech` says which, and where what is said goes. An app shows
  it when someone first speaks, so before anything is sent, and answers with `speech_set {told}`.
  The Mac and Android can also use the dictation of the system, which is a setting of that device
  alone, and what they do if nothing on the computer can listen.
- **What is sent to Google:** the recording, and up to 200 names of files, so that they are spelled
  right. `store: false`, or Google keeps recordings. `verbatim`, as its other mode obeys what
  sounds like an order: "delete the last function" would delete what was said before.
  Users can turn that on ("Tidy up").
- **On the computer** the model runs in a process of its own, `tive-bridge hear <file>`
  (transcribe.cpp): it takes up to a gigabyte, and must not take the bridge along if it fails. It
  is loaded when someone starts to speak and leaves after four quiet minutes. The first load after
  an update takes ten seconds, so the bridge does that by itself.
- **Words of the user** (`speech_set {words}`) go before the names of files, in every project, as the models take them.
- **Reading aloud** (`aloud.rs` in the desktop app, `markdown::spoken`) uses the voice of the system. The text is its
  input and never part of a command.
- **Silence is not sent anywhere**, as models make up words for it.
- **What was said is not lost**: a recording stays until it is text, also when the connection goes.
- Phones record M4A at 16 kHz. Computers send WAV (`mic.rs`), and the bridge brings both to the
  16 kHz that models want.
- `TIVE_MIC=/file.wav` speaks for the microphone in the app for computers. A debug build on Android
  takes `files/mic.m4a`, the iPhone's simulator `Documents/mic.m4a`.
- **One device can have a model of its own:** it keeps which, and says it with `transcribe {model}`.
- **Talking back and forth** (`talk.rs` in the core, action `talk`, "Talk" on phones). `Talk::next` is asked every 200 ms with how loud it
  is, whether the agent works and what it last said, and answers with what comes next: send what was said after 1.7 s of quiet, read
  the answer (`markdown::spoken`, at most 1,500 bytes of it) or the agent's question, listen again, or end when nobody speaks for 25 s. The
  apps only have the ears and the voice, which is that of the system. It ends when the chat changes or a phone's app is left.

## 5o. Plugins (`plugins/` in the bridge)

A plugin is a program that says what to show, in parts, and every app draws those with its own
controls. `PLUGINS.md` has the design and the frames, and `tive block guide` prints what an
author needs. What matters elsewhere:

- **The bridge owns the views** and sends them to whoever looks (`view_look`): all of it first, then
  only what changed. `Seen` in the core keeps a view and asks for rows of long lists as they come
  into sight.
- **Files go to whoever says they can show them** (`openers`). A client asks with `open_file` for
  those, and shows all others itself: text, pictures, films, sounds and PDFs. On a Mac those
  are AVKit and PDFKit (`Viewer` in `panes.rs`); Windows and Linux show what it looks like and
  open it with the system's program.
- **Our own have no other way in.** Files and Viewer are processes of the bridge's own program
  (`tive-bridge plugin files`), which speak the same protocol.
- **`GET /file?path=&was=HEAD`** (or a commit, with `^` for the one before) gives a file as it was in git, also as a `thumb`: Changes shows
  both sides of a picture with it. The tree of Files takes its colours from what Changes knows.
- **Who allows a plugin:** only the user, in an app. `tive` has no command for it, and what an agent gets with it (`tive block add`) waits,
  also one of ours. A `thumb` of an SVG is drawn by the bridge (`resvg`), clear where it is clear, and without other files it names.
- **Blocks of others** (`gallery.rs`) come from git, a folder, a zip, or a list that somebody keeps (`plugin_list`: JSON with `blocks`, each with
  `id`, `name`, `description`, `icon`, `by`, `from`, `path` and the `commit` that is got, whatever its author does later). They are only
  files until the user allows them: no hook, link or install script of theirs does anything. `.tive-source.json` says where one came from and what
  its files were, so an update never takes away what was changed here without saying so, and keeps the one before (`plugins-before`). After one,
  a block that can do everything has to be allowed again; one that is held to `may` goes on. Lists are not signed yet.
- **A program that knows nothing of Tive can be one** (`terminal` instead of `run` in `plugin.json`): `open_any` starts it with
  `terminal_new`, once for each project, and answers `terminal` in place of `view`. It may do all that the user can, so its line is
  told before the user agrees, and nothing runs until then. The path of a file it opens is quoted, or refused if a shell could take it for more.
- **What is hard to draw is worked out once.** `chart.rs` in the core turns a chart into lines, bars, slices and places to point at,
  from 0 to 1; `shaped.rs` makes trees into lists whose rows unfold, and panes into tabs where there is no room. What is unfolded
  belongs to the screen (`Seen::act`), so the plugin does not hear of it. Edges between panes are kept in the app's settings.
- **Films play among the parts on a Mac** (`film.rs`): AVPlayer gives pictures, and we paint them, so they scroll and lie below
  menus. Elsewhere, and on phones, a film opens in the viewer.
- **The first run is asked for**, by the folder it is in, and agents with limits have to ask before
  they change a plugin (`RUNS`).
- **What it may do** it says in `plugin.json` (`may`), and is held to by `may.rs`: `wish` refuses the rest, and the
  system keeps its program from files and the network (`sandbox-exec`, `bwrap`; not on Windows, which the user is told).
  A new wish of a plugin (`wish`) or method of the API needs a line there, or only those that may do everything have it.

## 5e. An answer as it is written (`stream.rs` in `tive-core`)

Text arrives in bursts. `Live` follows the answer being written, and `Stream` shows it at
an even pace: it learns how fast text comes and spreads each burst until the next, whole
words at a time, and catches up at once after a pause or when something comes after it.
Markup that is only begun is ended or left out (`tidy`). Only the text after the last
settled block is parsed again.

- **What a frame costs** on a computer: new words come every other frame, and every frame is
  drawn only while something glides. Settled parts of the answer that are out of sight are
  left out, with room in their place (`Parts`), so a long answer costs no more than a short
  one. The sidebar is a cached view, drawn again only when the workspace is notified;
  `Transcript::news` keeps an answer from doing that.
- **On a computer** drawing steps the stream. `fresh` says which words are how far from
  being there; `motion::grows` lets the row's height glide after its text, and the list,
  which holds on to its end, moves with it. The steps of a mouse wheel glide as well.
  `TIVE_FRAMES=1` reports how far apart frames are.
- **On phones** the core steps it 30 times a second and tells `write {at, from, blocks}`:
  the blocks from the first that changed, and the whole message (`update`) at the end. The
  apps see what was added and fade it in (`Fresh`), and let the height glide (`Grows`).
  On an iPhone text can be selected once it is complete: SwiftUI draws selectable text
  without a renderer.

## 5d. When a turn breaks off (`problems.rs`)

An agent reports a lost connection, a limit or an expired login as an empty message with
`stopReason: "error"`. While it tries again, `meta.note` says so. When it gives up,
`meta.problem {title, advice, detail}` stays until the next turn, also after a restart, and
the apps show it with a button that goes on.

## 5e. Several chats in one window

`beside.rs` in the desktop app. Each has a connection and a `Transcript` of its own, so
all of them are live without the bridge knowing about it. One is looked at (`active`);
`Workspace::transcript` is its, and the message box, the panel and the shortcuts go by
that. Terminals and the browser stay with one connection (`home`), whichever chat is
looked at. Columns under 300 points make way for a while.

## 5f. Who is let in

- **Websites** never, but for those the user let in as guests (§5l): the bridge refuses every other request with
  an `Origin`, and all for a host that is not this computer by name. There always is a token (`Config::with_token`).
- **Folders** (`trust.rs`). A project can make git and agents run things by settings it
  brings. So before either starts in a folder, the chat asks "Do you trust this folder?";
  messages wait until then, and only then does the chat count as waiting. `trusted.json` keeps the answers, which hold for folders further
  down unless those are projects of their own. Folders with chats from before this existed
  count as trusted. `TIVE_TRUSTED` names more. Files can be looked at without.
- **Git** always runs through `git::git`, which turns off what it can of the above.
- **Edits.** With the usual access an agent changes files of the project without asking, but
  not outside of it, through links, or files that make something run later (`RUNS`).
- **Phones** can do everything the user can, terminals included, and nothing takes back what
  one did before it was removed. Tunnels lead to any port but that of the bridge.

- **A device may do less** (`device_rights {device, rights: "looks"|"chats"|null}`, `Rights` in `guests.rs`), chosen under Devices or with
  `tive device let`. It is then held to a list of commands like an app of others, gets no ports, and it is cut off and comes
  back when that changes. Whoever may only look, or only chat, sees files of projects alone (`is_of_a_project`): the bridge's own key is
  a file as well.
- **What macOS allows** (`permits.rs`) is asked about in the name of the bridge, for all that runs in it. `build.rs` puts an `Info.plist` with
  the reasons into the program: without one, macOS ends whatever wants the microphone or the calendar. Settings > Bridge shows how
  each stands. macOS keeps an answer over an update only for a program signed with a certificate (`packaging/mac.entitlements`); one
  built here is asked about again.
- **Whose yes it is** (`hands.rs`). `needs` lists what only the user may say (`App`), what a person may also type (`Person`), what apps do
  for the hand at the mouse (`NoAgent`), and what is asked about in the chat of an agent (`ItsChat`). A new command that gives leave to something belongs in it.
  When the first of these comes over a connection of this computer, the program at its other end is looked up by the port, with its file, its
  environment and what started it (`lsof` and `ps`, `/proc`, or Windows itself), which takes some 70 ms, once for each connection. Paired devices have keys
  of their own and are not looked at. An app may have been opened by an agent, as after an update: what counts is that it is the app, and that nobody drives it.
  Test bridges take every yes with `TIVE_HANDS=any` in their environment; `below=PID;NAME` judges, up to that process, with that program as the app.
- **What an agent may do** is decided for every command: `tests/cli.rs` has the lists (looks, asks, refused), and fails for a
  command that is in none of them. `SECURITY.md` says what Tive holds against, and what not.
- **Later computers.** iroh agrees on keys with X25519 and ML-KEM-768 at once (`tls-ring-ml-kem`), so that what someone writes down
  today cannot be read by a quantum computer. With a device that has only the first way it uses that one.

## 6. Schedules

`schedules.rs` + `cron.rs`. A schedule is "at this cadence,
start a fresh chat in this folder and send this prompt". The bridge is the only
always-on part of the system, so it owns them; a scheduled run is exactly what
`new` + `prompt` do, minus a client, which is why everything downstream
(transcript, `status` broadcast, the app's completion notification) works with
no extra code. The run's chat carries `origin: {kind:"schedule", id, name}`, so
the sidebar can mark it, and pi is told the name too (`set_session_name`) so it
survives on disk.

- **Cron.** `cron.rs` matches on wall-clock fields in the
  schedule's timezone, which is what cron means: "daily at 09:00
  local" stays 09:00 across a daylight-saving change, an hour that does not
  exist that day is skipped rather than invented, and an ambiguous autumn hour
  fires once. Presets (`5m`, `2h`, `daily@09:00`, `weekdays@07:15`) compile to
  cron; cron is the stored form.
- **State** is `~/.tivecode/schedules.json` (`TIVECODE_STATE_DIR`), written atomically. A corrupt file
  starts empty rather than taking the bridge down.
- **Limits, because every run costs money.** A schedule may not run more often
  than every 5 minutes. At most 2 scheduled runs are active at once so 09:00
  does not starve interactive chat, and at most 4 including manual runs, with a
  10 s cooldown on run-now: a client looping on `run_schedule` must not be able
  to start agents without bound.
- **Missed runs.** A run missed while the bridge was down still happens if it
  was due within the last 30 minutes; older ones are skipped, not replayed.
- **Overlap.** A scheduled run is skipped, and recorded as skipped, while that
  schedule's previous run is still going.

The wire object is round-trippable: the bridge sends `cron` plus a display-only
`cadenceLabel`, and reads the write-only `cadence`, so an editor can send back
the object it was given.

- **Waiting for something** instead of a time (`hub/triggers.rs`): `on issue`, `on issue LABEL` and `on webhook` stand
  where the cron does. Issues are looked for every two minutes, by `gh`. Strangers can open them, so one only counts if
  someone of the project wrote it, or if a person of the project put the
  label on it that is asked for: one that a template or a program gave does not count, as GitHub's events tell (`labels_by_people`). A webhook is a `POST` to
  `/hook/<secret>` at the port of the bridge, so only from this computer unless the user leads a tunnel there; the
  secret starts that one schedule and nothing else. What came along is given as what others wrote.

## 7. Client contract

`crates/tive-core` implements it.

- `seq` must be exactly `last + 1`. On anything else, `open` the chat again.
- A new chat may be drawn before `created` arrives. Hold its prompts until then.
- Show the chat's own `meta.cwd`. A chat with messages cannot change folder.
- Notify only for a chat that is not on screen.

## 8. Tests

    cargo test                                              # everything
    cargo test -p tive-bridge --test remote -- --ignored    # a phone, over the internet
    REAL_PI=1 cargo test -p tive-bridge --test chats        # against the real pi; uses its default model

A failing bridge test prints that bridge's log.

`tests/broken.rs` breaks things on purpose: a disk without room (on a Mac, one of its own), and files cut in half. A full disk is
told to all apps once in ten minutes (`tell_if_full`). `tests/rough.rs` has a line that breaks at any byte and a bridge that is
killed at any moment: every message has to be there once. What the user sent and the agent does not have yet, as it is only
starting, is in `unreached.json` until then (`hub/unreached.rs`), and the next bridge sends it. If the agent has it,
but the chat was not written down with it (`live/`), the next bridge shows it instead, before anybody can say more. What an app says is for
the connection it last heard of (`Commands` in `client.rs`): on a newer one it is dropped, as the app says again what nobody confirmed once it
hears of that, in order. Whoever shares `Commands` between threads takes and handles events in one go (`Events::ready`). `scripts/numbers.sh` measures what must stay fast, with 100 chats and 50
terminals, and fails if it is not. On a Mac it also starts the app (`TIVE_CLOCK`, `clock.rs`), which has to have everything in its place
within half a second and nothing move after that. `kept.rs` sees to it: the lists and the open chat as they were are in the first
picture, from `kept/` beside `desktop.json`, written when the user turns to another app and at the end. What terminals print has a queue of its own in the hub, behind everything else, so that
twenty that never stop do not hold up a prompt.

## 9. Removed on 2026-12-23

Not in this repository: the Node bridge with
Whisper dictation, the relay with FCM and APNs push, the `tivecode` CLI with QR
pairing, the first Android app, and the Swift and Compose desktop apps.
