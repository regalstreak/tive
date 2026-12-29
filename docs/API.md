# The API of the bridge

Everything between an app and the bridge is one JSON object a frame, over the socket, `ws://127.0.0.1:PORT/?token=…`.
This is what is meant for others: what `tive api` calls, and what the app calls. `tive api METHOD '{"…": …}'`
sends one and prints the answer; `tive api` lists them.

Every failure answers `{"type": "error", "code": …, "message": …, "next": …}`, where the code is one of
`not_found`, `not_allowed`, `bad_request`, `away`, `timeout`, `conflict` or `failed`.

Methods that act for the user go through the same permission as the command that does the same thing: the
bridge asks them once per chat before an agent types into a terminal, clicks or types on a page, or calls a
method of a plugin that acts. The ones marked so here may ask.

This file is made from the table in `crates/tive-bridge/src/cli/api.rs`, and a test keeps it so.

## `status`

The bridge: its version, how long it runs, who is connected, what it holds.

Takes nothing.

Answers: version, uptime in seconds, clients, chats, working, terminals, pages, views, folder, owner, port.

```bash
tive api status '{}'
```

## `report`

What helps to find out what is wrong: versions, what runs, and the end of the log, without anything private.

Takes nothing.

Answers: text.

```bash
tive api report '{}'
```

## `usage`

How much of its plan each agent has used, as it last said, and what the chats cost.

Takes nothing.

Answers: plans: agent, name, at, limits (name, used from 0 to 1, resetsAt); cost: today, week and month in dollars.

```bash
tive api usage '{}'
```

## `logs`

What the bridge itself wrote down, latest last.

| What | Which |
|---|---|
| `lines` | how many, 40 unless given |

Answers: lines: one string each.

```bash
tive api logs '{"lines": 20}'
```

## `project`

The folder that asks here: that of the chat, or of where the command runs.

Takes nothing.

Answers: folder.

```bash
tive api project '{}'
```

## `blocks`

What was started here: chats, terminals, pages and views, and how they stand.

| What | Which |
|---|---|
| `for` | one block that is waited for, so it knows someone waits |

Answers: blocks: id, kind, title, state, by, code, folder, activity, agent.

```bash
tive api blocks '{}'
```

## `board`

Every block of this project, of every kind: what runs, in sight or not, and its tools.

Takes nothing.

Answers: blocks: id, place (as a layout calls it), kind, title, state, project, by, agent, address, shown.

```bash
tive api board '{}'
```

## `kinds`

The kinds of blocks, with what each can do and what is told of it.

Takes nothing.

Answers: kinds: kind, about, icon, tool, methods [{name, about, params}], events.

```bash
tive api kinds '{}'
```

## `block_open`

Opens a block of any kind, and answers its id.

| What | Which |
|---|---|
| `kind` | terminal, page, chat, view, files, changes, pull, chats, browser or plugins |
| `name` | what the user sees |
| `run` | for a terminal: a command, instead of a shell |
| `address` | for a page |
| `text` | for a chat: what it has to do |
| `plugin` | for a view: whose, with `view` for which of its views and `params` |
| `at` | beside, with, edge or float |
| `anchor` | the block it goes beside or with |
| `side` | left, right, top or bottom |
| `hidden` | it runs without being shown |
| `key` | asking twice with the same key makes one |

Answers: block: its id; place: as a layout calls it. A view answers `view_opened` with `view`.

```bash
tive api block_open '{"kind": "page", "address": "localhost:3000", "side": "right"}'
```

May ask the user first: it acts for them.

## `block_call`

Has a block do one of the things that `kinds` lists, or a method of the plugin of a view.

| What | Which |
|---|---|
| `block` | its id |
| `method` | which |
| `params` | what the method takes, as an object |

Answers: what that method answers.

```bash
tive api block_call '{"block": "1a2b3c4d", "method": "read", "params": {"lines": 20}}'
```

May ask the user first: it acts for them.

## `agents`

Every agent that needs the user, works, or is done and was not read. An agent sees those of its project.

Takes nothing.

Answers: agents: id, state (waiting, failed, working, done or later), agent, title, folder, says, by, since.

```bash
tive api agents '{}'
```

## `block_text`

The last words of an agent, or the end of what a terminal shows.

| What | Which |
|---|---|
| `block` | its id |
| `lines` | 100 unless given |

Answers: text, and pictures that the last turn made.

```bash
tive api block_text '{"block": "1a2b3c4d", "lines": 40}'
```

## `terminals`

The terminals of this project, with what runs in them and how that ended.

Takes nothing.

Answers: terminals: id, folder, number, name, job {command, by, again, has_ended, code}; tabs.

```bash
tive api terminals '{}'
```

## `terminal_text`

What a terminal shows and showed.

| What | Which |
|---|---|
| `terminal` | its id |
| `lines` | how many from the end; 0 is all that is kept |
| `format` | text, ansi or html |
| `unwrap` | join the lines the terminal broke |
| `trim` | without the spaces at the end of lines |

Answers: text.

```bash
tive api terminal_text '{"terminal": "1a2b3c4d", "lines": 50}'
```

## `pages`

The pages of the browser, and what each is loading.

Takes nothing.

Answers: pages: id, folder, by, address, title, loading, problem.

```bash
tive api pages '{}'
```

## `views`

The views of plugins that are open.

Takes nothing.

Answers: views: id, plugin, title, state, folder, by, note.

```bash
tive api views '{}'
```

## `view_text`

What a view of a plugin shows, in words.

| What | Which |
|---|---|
| `view` | its id |

Answers: text.

```bash
tive api view_text '{"view": "1a2b3c4d"}'
```

## `plugins`

The plugins of the user, and the methods each one has.

Takes nothing.

Answers: plugins: id, name, description, state, problem, methods [{name, description, params}].

```bash
tive api plugins '{}'
```

## `plugin_log`

What a plugin printed, and what is wrong with it.

| What | Which |
|---|---|
| `plugin` | its id |
| `all` | everything, not only since it last changed |

Answers: text.

```bash
tive api plugin_log '{"plugin": "board"}'
```

## `servers`

What listens on a port of this computer, those of this project first.

Takes nothing.

Answers: servers: port, name, ours.

```bash
tive api servers '{}'
```

## `models`

The agents that are installed, with the models and thinking levels of each.

Takes nothing.

Answers: agents: id, name, models, thinkingLevels, defaultModel, problem.

```bash
tive api models '{}'
```

## `files`

Files of this project that fit a name.

| What | Which |
|---|---|
| `query` | part of a name |

Answers: files: path, name.

```bash
tive api files '{"query": "readme"}'
```

## `list_files`

What is in a folder of this project, and nothing outside of it.

| What | Which |
|---|---|
| `path` | from the root of the project |

Answers: entries: name, path, is_dir, size.

```bash
tive api list_files '{"path": "docs"}'
```

## `read_file`

A file of this project, as text.

| What | Which |
|---|---|
| `path` | from the root of the project |

Answers: text, modified, path.

```bash
tive api read_file '{"path": "README.md"}'
```

## `changes`

What is not committed where this chat works.

| What | Which |
|---|---|
| `scope` | turn, for what the last turn changed |

Answers: files: path, added, removed, isRepo.

```bash
tive api changes '{}'
```

## `diff`

What changed in one file, as a diff.

| What | Which |
|---|---|
| `path` | the file |
| `scope` | turn, for what the last turn changed |

Answers: diff, and the file it is of.

```bash
tive api diff '{"path": "src/main.rs"}'
```

## `find`

Where something is said in this chat, by message number.

| What | Which |
|---|---|
| `query` | what to look for |

Answers: at: the message numbers.

```bash
tive api find '{"query": "login"}'
```

## `costs`

How much memory each chat and terminal of this project takes, with all that it started.

Takes nothing.

Answers: blocks: block, kind, title, folder, memory in bytes, programs; most: the limit in gigabytes.

```bash
tive api costs '{}'
```

## `returns`

What would come back after a restart of the computer now, and why the rest would not.

Takes nothing.

Answers: terminals: id, name, folder, comes (program, shell, text or gone), command, why; working: chats that would stop; how, agents, programs.

```bash
tive api returns '{}'
```

## `terminal_again`

Says how what runs in a terminal starts again after a restart of the computer.

| What | Which |
|---|---|
| `terminal` | its id |
| `command` | what to type into the new shell; empty takes it back |

Answers: terminal_comes_back.

```bash
tive api terminal_again '{"terminal": "1a2b3c4d", "command": "./server --resume 42"}'
```

May ask the user first: it acts for them.

## `clients`

Who is connected: each device with its name, what it can be asked to do, and what it is too old for.

Takes nothing.

Answers: clients: device, name, kind, version, here, since, windows, does, lacks.

```bash
tive api clients '{}'
```

## `device_ask`

Asks one device to show a block, to open a file or an address, or to tell its user something.

| What | Which |
|---|---|
| `device` | its name, or a part of it |
| `do` | show, open or tell |
| `block` | for show |
| `what` | for open: a file or an address |
| `text` | for tell |

Answers: device_told: device, its name.

```bash
tive api device_ask '{"device": "phone", "do": "tell", "text": "The build is done"}'
```

## `events_follow`

Follow what happens: blocks opened, changed state, closed, renamed. One event frame each.

| What | Which |
|---|---|
| `block` | only this block and what it started |
| `cwd` | the project to follow |

Answers: events_started, then event {event, at, block {id, kind, title, state}}.

```bash
tive api events_follow '{"cwd": "/home/you/project"}'
```

## `selected`

The file that the user looks at in the app, and the lines they chose in it.

Takes nothing.

Answers: path, in the project or whole; lines: the first and the last, or null.

```bash
tive api selected '{}'
```

## `terminal_new`

Starts a terminal, or runs a command in one, and answers its id.

| What | Which |
|---|---|
| `run` | a line for the shell, instead of an empty one |
| `name` | what the user sees |
| `again` | start it again after a restart of the computer |
| `beside` | split the room of this terminal |
| `key` | asking twice with the same key makes one |

Answers: terminal: the id.

```bash
tive api terminal_new '{"run": "npm run dev", "name": "dev"}'
```

May ask the user first: it acts for them.

## `terminal_type`

Types into a terminal, as a person would.

| What | Which |
|---|---|
| `terminal` | its id |
| `text` | what to type; \r is a return |

Answers: typed.

```bash
tive api terminal_type '{"terminal": "1a2b3c4d", "text": "ls\r"}'
```

May ask the user first: it acts for them.

## `terminal_says`

Says how what runs in a terminal stands. The user sees it at its tab, and `wait` goes by it.

| What | Which |
|---|---|
| `terminal` | its id |
| `stand` | working, waiting, done, failed, or none to take it back |
| `progress` | how far it is, of 100 |
| `message` | a few words |

Answers: said.

```bash
tive api terminal_says '{"terminal": "1a2b3c4d", "stand": "working", "progress": 40}'
```

## `terminal_notice`

Tells the user something from a terminal. A notice of the system only if they allowed those.

| What | Which |
|---|---|
| `terminal` | its id |
| `message` | what to tell |
| `title` | a title |

Answers: said.

```bash
tive api terminal_notice '{"terminal": "1a2b3c4d", "message": "The build is done"}'
```

## `terminal_clear`

Takes away what a terminal showed, on all devices, but for the line one types in.

| What | Which |
|---|---|
| `terminal` | its id |
| `reset` | also the mode that a program left it in |

Answers: terminal_cleared.

```bash
tive api terminal_clear '{"terminal": "1a2b3c4d"}'
```

## `terminal_close`

Closes a terminal and ends what runs in it, or puts it away for a minute.

| What | Which |
|---|---|
| `terminal` | its id |
| `undo` | go on for a minute, so `undo` can bring it back |

Answers: terminal_closed, with its name if it was put away.

```bash
tive api terminal_close '{"terminal": "1a2b3c4d"}'
```

## `terminal_reopen`

Brings back a terminal that was put away, still running and where it was.

| What | Which |
|---|---|
| `terminal` | its id |

Answers: terminal_started.

```bash
tive api terminal_reopen '{"terminal": "1a2b3c4d"}'
```

## `undo`

Puts back what was closed last in this project where it was: a block, several or a tab.

Takes nothing.

Answers: undone: blocks, and what it was called.

```bash
tive api undo '{}'
```

## `block_tell`

Says something to an agent, or types a line into a terminal.

| What | Which |
|---|---|
| `block` | its id |
| `text` | what to say |

Answers: told.

```bash
tive api block_tell '{"block": "1a2b3c4d", "text": "also the readme"}'
```

May ask the user first: it acts for them.

## `block_close`

Stops what a block does, or puts away its card.

| What | Which |
|---|---|
| `block` | its id |

Answers: closed.

```bash
tive api block_close '{"block": "1a2b3c4d"}'
```

## `rename`

Gives a chat, a terminal or a page a name that the user sees.

| What | Which |
|---|---|
| `block` | its id |
| `name` | what to call it |

Answers: renamed: block, name.

```bash
tive api rename '{"block": "1a2b3c4d", "name": "Tests"}'
```

## `start_beside`

Has another agent do a task beside this chat, where the user sees it.

| What | Which |
|---|---|
| `text` | what it has to do |
| `name` | two to four words for the user |
| `agent` | which agent; the same as this one unless given |
| `copy` | work in a copy of the project on a branch |
| `fresh` | do not tell it what was said here |
| `key` | asking twice with the same key makes one |

Answers: started_beside: block, the id of the new chat.

```bash
tive api start_beside '{"text": "fix the failing test", "name": "Fix the test"}'
```

## `show_file`

Gives the user files in this chat, to open, save and share on whatever device they are.

| What | Which |
|---|---|
| `paths` | the files |

Answers: files: path, size.

```bash
tive api show_file '{"paths": ["/tmp/report.pdf"]}'
```

## `open_file`

Shows a file beside the chat, in whatever shows such files.

| What | Which |
|---|---|
| `path` | the file |
| `with` | the plugin to show it with |

Answers: shown, and with what.

```bash
tive api open_file '{"path": "/tmp/report.pdf"}'
```

## `page_file`

The address the browser can open a page of this project at.

| What | Which |
|---|---|
| `path` | the file, inside the project |

Answers: address.

```bash
tive api page_file '{"path": "docs/index.html"}'
```

## `view_open`

Shows a view of a plugin to the user, and answers its id.

| What | Which |
|---|---|
| `plugin` | the plugin |
| `name` | which view of it |
| `params` | what the plugin is to show |
| `key` | asking twice with the same key makes one |

Answers: view: the id.

```bash
tive api view_open '{"plugin": "board", "params": {"list": "todo"}}'
```

## `plugin_call`

Calls a method of a plugin and answers what it says.

| What | Which |
|---|---|
| `plugin` | the plugin |
| `method` | from `plugins` |
| `params` | what the method takes |

Answers: result.

```bash
tive api plugin_call '{"plugin": "board", "method": "add", "params": {"title": "Fix the login"}}'
```

May ask the user first: it acts for them.

## `plugin_shared`

What the views of a plugin share in this project, by name.

| What | Which |
|---|---|
| `plugin` | the plugin |
| `name` | only this one |

Answers: values, and how many steps there are to undo and redo.

```bash
tive api plugin_shared '{"plugin": "chess"}'
```

## `plugin_share`

Changes what the views of a plugin share. Every device sees it at once.

| What | Which |
|---|---|
| `plugin` | the plugin |
| `set` | a value for each name; null takes one away |
| `live` | not kept over a restart |

Answers: values: those that are others now.

```bash
tive api plugin_share '{"plugin": "chess", "set": {"turn": "black"}}'
```

May ask the user first: it acts for them.

## `plugin_undo`

Takes back the last change to what the views of a plugin share.

| What | Which |
|---|---|
| `plugin` | the plugin |
| `redo` | does it again instead |

Answers: values: those that are others now.

```bash
tive api plugin_undo '{"plugin": "chess"}'
```

May ask the user first: it acts for them.

## `plugin_check`

Opens the views of a plugin where nobody sees them, wide and narrow, and says what is wrong.

| What | Which |
|---|---|
| `plugin` | the plugin |
| `params` | what its views are opened with |

Answers: health: views, with what each shows or what is wrong with it, wrong[], memory and times.

```bash
tive api plugin_check '{"plugin": "chess"}'
```

## `plugin_picture`

What a view of a plugin looks like. The app on the computer draws it, unseen.

| What | Which |
|---|---|
| `plugin` | the plugin |
| `name` | which view of it, if there are several |
| `params` | what it is opened with |
| `view` | one that is open, instead |
| `wide` | false as on a phone |
| `dark` | in the dark |

Answers: data: a PNG, in base64.

```bash
tive api plugin_picture '{"plugin": "chess", "wide": true, "dark": true}'
```

## `browser`

The browser the user sees: open, read, click, type, key, scroll, picture, eval.

| What | Which |
|---|---|
| `action` | open, tabs, read, click, type, key, scroll, picture, eval, back, reload or close |
| `address` | for open |
| `ref` | the number of what to click or type into, from read |
| `text` | what to type |
| `key` | which key |
| `script` | one line of JavaScript, for eval |
| `tab` | which tab; the one in front unless given |

Answers: answer: what the page said, and what can be used on it.

```bash
tive api browser '{"action": "open", "address": "localhost:3000"}'
```

May ask the user first: it acts for them.

## `secrets`

The keys and passwords the user gave for this project: what they are called and where they go, never what they are.

Takes nothing.

Answers: secrets: name, host, how, given, used, allowed.

```bash
tive api secrets '{}'
```

## `secret_ask`

Asks the user for a key or password, on a card that only they see.

| What | Which |
|---|---|
| `name` | what to call it |
| `host` | the one server it may go to |
| `how` | bearer, basic:USER or header:NAME; bearer unless given |
| `why` | for the user, in a few words |
| `again` | only say how it stands, without asking them once more |

Answers: state: given, asked or refused.

```bash
tive api secret_ask '{"name": "STRIPE_KEY", "host": "api.stripe.com", "why": "to read the last payments"}'
```

May ask the user first: it acts for them.

## `secret_request`

Has the bridge make a request with a secret, which is not in what comes back.

| What | Which |
|---|---|
| `name` | of the secret |
| `method` | GET, HEAD, POST, PUT, PATCH or DELETE; GET unless given |
| `url` | the whole address, at the host of the secret |
| `headers` | more of them, by name |
| `body` | text to send |
| `file` | true if the answer goes into a file, and so may be up to 24 MB instead of 1 |

Answers: status, headers, body or base64, and whether it was cut.

```bash
tive api secret_request '{"name": "STRIPE_KEY", "url": "https://api.stripe.com/v1/balance"}'
```

May ask the user first: it acts for them.

## `secret_forget`

Forgets a secret of this project.

| What | Which |
|---|---|
| `name` | which one |

Answers: secret_forgotten.

```bash
tive api secret_forget '{"name": "STRIPE_KEY"}'
```

## `action`

Does what a key or a menu of the app does, in the window that was in front last.

| What | Which |
|---|---|
| `action` | its name and what it takes, such as `tab 2`; all of them are listed without it |

Answers: answer: done, or actions [{id, label, takes, keys [{keys, from}], agents}].

```bash
tive api action '{"action": "tab 2"}'
```

May ask the user first: it acts for them.

