//! Every method that is meant for others, in one table: `tive api` lists them and
//! calls them, `docs/API.md` is made from them, and a test keeps the two together.
//!
//! A method that is not in this table cannot be called with `tive api`, and one
//! that acts for the user goes through the same permission as its command does,
//! because it is the same frame: the bridge asks, as it always has.

use anyhow::ensure;
use serde_json::{Value, json};

use super::bridge::Bridge;
use super::json_of;
use super::out::{Cell, Out};
use super::words::Words;
use crate::failure::{Code, Failure};

/// One method: what it is called, what it takes, and what it answers.
pub struct Method {
    /// The frame on the socket, and the name here.
    pub name: &'static str,
    /// One line: what it does.
    pub about: &'static str,
    /// What it takes, name and what it is.
    pub params: &'static [(&'static str, &'static str)],
    /// What comes back.
    pub answer: &'static str,
    /// Something to go on from, as JSON.
    pub example: &'static str,
    /// It acts for the user, so the bridge may ask them first.
    pub asks: bool,
}

/// All of them, in the order of the help: reads first, then the ones that act.
pub const METHODS: &[Method] = &[
    Method {
        name: "status",
        about: "The bridge: its version, how long it runs, who is connected, what it holds.",
        params: &[],
        answer: "version, uptime in seconds, clients, chats, working, terminals, pages, views, folder, owner, port",
        example: "{}",
        asks: false,
    },
    Method {
        name: "report",
        about: "What helps to find out what is wrong: versions, what runs, and the end of the log, without anything private.",
        params: &[],
        answer: "text",
        example: "{}",
        asks: false,
    },
    Method {
        name: "usage",
        about: "How much of its plan each agent has used, as it last said, and what the chats cost.",
        params: &[],
        answer: "plans: agent, name, at, limits (name, used from 0 to 1, resetsAt); cost: today, week and month in dollars",
        example: "{}",
        asks: false,
    },
    Method {
        name: "logs",
        about: "What the bridge itself wrote down, latest last.",
        params: &[("lines", "how many, 40 unless given")],
        answer: "lines: one string each",
        example: r#"{"lines": 20}"#,
        asks: false,
    },
    Method {
        name: "project",
        about: "The folder that asks here: that of the chat, or of where the command runs.",
        params: &[],
        answer: "folder",
        example: "{}",
        asks: false,
    },
    Method {
        name: "blocks",
        about: "What was started here: chats, terminals, pages and views, and how they stand.",
        params: &[("for", "one block that is waited for, so it knows someone waits")],
        answer: "blocks: id, kind, title, state, by, code, folder, activity, agent",
        example: "{}",
        asks: false,
    },
    Method {
        name: "board",
        about: "Every block of this project, of every kind: what runs, in sight or not, and its tools.",
        params: &[],
        answer: "blocks: id, place (as a layout calls it), kind, title, state, project, by, agent, address, shown",
        example: "{}",
        asks: false,
    },
    Method {
        name: "kinds",
        about: "The kinds of blocks, with what each can do and what is told of it.",
        params: &[],
        answer: "kinds: kind, about, icon, tool, methods [{name, about, params}], events",
        example: "{}",
        asks: false,
    },
    Method {
        name: "block_open",
        about: "Opens a block of any kind, and answers its id.",
        params: &[
            ("kind", "terminal, page, chat, view, files, changes, pull, chats, browser or plugins"),
            ("name", "what the user sees"),
            ("run", "for a terminal: a command, instead of a shell"),
            ("address", "for a page"),
            ("text", "for a chat: what it has to do"),
            ("plugin", "for a view: whose, with `view` for which of its views and `params`"),
            ("at", "beside, with, edge or float"),
            ("anchor", "the block it goes beside or with"),
            ("side", "left, right, top or bottom"),
            ("hidden", "it runs without being shown"),
            ("key", "asking twice with the same key makes one"),
        ],
        answer: "block: its id; place: as a layout calls it. A view answers `view_opened` with `view`",
        example: r#"{"kind": "page", "address": "localhost:3000", "side": "right"}"#,
        asks: true,
    },
    Method {
        name: "block_call",
        about: "Has a block do one of the things that `kinds` lists, or a method of the plugin of a view.",
        params: &[("block", "its id"), ("method", "which"), ("params", "what the method takes, as an object")],
        answer: "what that method answers",
        example: r#"{"block": "1a2b3c4d", "method": "read", "params": {"lines": 20}}"#,
        asks: true,
    },
    Method {
        name: "agents",
        about: "Every agent that needs the user, works, or is done and was not read. An agent sees those of its project.",
        params: &[],
        answer: "agents: id, state (waiting, failed, working, done or later), agent, title, folder, says, by, since",
        example: "{}",
        asks: false,
    },
    Method {
        name: "block_text",
        about: "The last words of an agent, or the end of what a terminal shows.",
        params: &[("block", "its id"), ("lines", "100 unless given")],
        answer: "text, and pictures that the last turn made",
        example: r#"{"block": "1a2b3c4d", "lines": 40}"#,
        asks: false,
    },
    Method {
        name: "terminals",
        about: "The terminals of this project, with what runs in them and how that ended.",
        params: &[],
        answer: "terminals: id, folder, number, name, job {command, by, again, has_ended, code}; tabs",
        example: "{}",
        asks: false,
    },
    Method {
        name: "terminal_text",
        about: "What a terminal shows and showed.",
        params: &[
            ("terminal", "its id"),
            ("lines", "how many from the end; 0 is all that is kept"),
            ("format", "text, ansi or html"),
            ("unwrap", "join the lines the terminal broke"),
            ("trim", "without the spaces at the end of lines"),
        ],
        answer: "text",
        example: r#"{"terminal": "1a2b3c4d", "lines": 50}"#,
        asks: false,
    },
    Method {
        name: "pages",
        about: "The pages of the browser, and what each is loading.",
        params: &[],
        answer: "pages: id, folder, by, address, title, loading, problem",
        example: "{}",
        asks: false,
    },
    Method {
        name: "views",
        about: "The views of plugins that are open.",
        params: &[],
        answer: "views: id, plugin, title, state, folder, by, note",
        example: "{}",
        asks: false,
    },
    Method {
        name: "view_text",
        about: "What a view of a plugin shows, in words.",
        params: &[("view", "its id")],
        answer: "text",
        example: r#"{"view": "1a2b3c4d"}"#,
        asks: false,
    },
    Method {
        name: "plugins",
        about: "The plugins of the user, and the methods each one has.",
        params: &[],
        answer: "plugins: id, name, description, state, problem, methods [{name, description, params}]",
        example: "{}",
        asks: false,
    },
    Method {
        name: "plugin_log",
        about: "What a plugin printed, and what is wrong with it.",
        params: &[("plugin", "its id"), ("all", "everything, not only since it last changed")],
        answer: "text",
        example: r#"{"plugin": "board"}"#,
        asks: false,
    },
    Method {
        name: "servers",
        about: "What listens on a port of this computer, those of this project first.",
        params: &[],
        answer: "servers: port, name, ours",
        example: "{}",
        asks: false,
    },
    Method {
        name: "models",
        about: "The agents that are installed, with the models and thinking levels of each.",
        params: &[],
        answer: "agents: id, name, models, thinkingLevels, defaultModel, problem",
        example: "{}",
        asks: false,
    },
    Method {
        name: "files",
        about: "Files of this project that fit a name.",
        params: &[("query", "part of a name")],
        answer: "files: path, name",
        example: r#"{"query": "readme"}"#,
        asks: false,
    },
    Method {
        name: "list_files",
        about: "What is in a folder of this project, and nothing outside of it.",
        params: &[("path", "from the root of the project")],
        answer: "entries: name, path, is_dir, size",
        example: r#"{"path": "docs"}"#,
        asks: false,
    },
    Method {
        name: "read_file",
        about: "A file of this project, as text.",
        params: &[("path", "from the root of the project")],
        answer: "text, modified, path",
        example: r#"{"path": "README.md"}"#,
        asks: false,
    },
    Method {
        name: "changes",
        about: "What is not committed where this chat works.",
        params: &[("scope", "turn, for what the last turn changed")],
        answer: "files: path, added, removed, isRepo",
        example: "{}",
        asks: false,
    },
    Method {
        name: "diff",
        about: "What changed in one file, as a diff.",
        params: &[("path", "the file"), ("scope", "turn, for what the last turn changed")],
        answer: "diff, and the file it is of",
        example: r#"{"path": "src/main.rs"}"#,
        asks: false,
    },
    Method {
        name: "find",
        about: "Where something is said in this chat, by message number.",
        params: &[("query", "what to look for")],
        answer: "at: the message numbers",
        example: r#"{"query": "login"}"#,
        asks: false,
    },
    Method {
        name: "costs",
        about: "How much memory each chat and terminal of this project takes, with all that it started.",
        params: &[],
        answer: "blocks: block, kind, title, folder, memory in bytes, programs; most: the limit in gigabytes",
        example: "{}",
        asks: false,
    },
    Method {
        name: "returns",
        about: "What would come back after a restart of the computer now, and why the rest would not.",
        params: &[],
        answer: "terminals: id, name, folder, comes (program, shell, text or gone), command, why; working: chats that would stop; how, agents, programs",
        example: "{}",
        asks: false,
    },
    Method {
        name: "terminal_again",
        about: "Says how what runs in a terminal starts again after a restart of the computer.",
        params: &[("terminal", "its id"), ("command", "what to type into the new shell; empty takes it back")],
        answer: "terminal_comes_back",
        example: r#"{"terminal": "1a2b3c4d", "command": "./server --resume 42"}"#,
        asks: true,
    },
    Method {
        name: "clients",
        about: "Who is connected: each device with its name, what it can be asked to do, and what it is too old for.",
        params: &[],
        answer: "clients: device, name, kind, version, here, since, windows, does, lacks",
        example: "{}",
        asks: false,
    },
    Method {
        name: "device_ask",
        about: "Asks one device to show a block, to open a file or an address, or to tell its user something.",
        params: &[
            ("device", "its name, or a part of it"),
            ("do", "show, open or tell"),
            ("block", "for show"),
            ("what", "for open: a file or an address"),
            ("text", "for tell"),
        ],
        answer: "device_told: device, its name",
        example: r#"{"device": "phone", "do": "tell", "text": "The build is done"}"#,
        asks: false,
    },
    Method {
        name: "events_follow",
        about: "Follow what happens: blocks opened, changed state, closed, renamed. One event frame each.",
        params: &[("block", "only this block and what it started"), ("cwd", "the project to follow")],
        answer: "events_started, then event {event, at, block {id, kind, title, state}}",
        example: r#"{"cwd": "/home/you/project"}"#,
        asks: false,
    },
    Method {
        name: "selected",
        about: "The file that the user looks at in the app, and the lines they chose in it.",
        params: &[],
        answer: "path, in the project or whole; lines: the first and the last, or null",
        example: "{}",
        asks: false,
    },
    Method {
        name: "terminal_new",
        about: "Starts a terminal, or runs a command in one, and answers its id.",
        params: &[
            ("run", "a line for the shell, instead of an empty one"),
            ("name", "what the user sees"),
            ("again", "start it again after a restart of the computer"),
            ("beside", "split the room of this terminal"),
            ("key", "asking twice with the same key makes one"),
        ],
        answer: "terminal: the id",
        example: r#"{"run": "npm run dev", "name": "dev"}"#,
        asks: true,
    },
    Method {
        name: "terminal_type",
        about: "Types into a terminal, as a person would.",
        params: &[("terminal", "its id"), ("text", "what to type; \\r is a return")],
        answer: "typed",
        example: r#"{"terminal": "1a2b3c4d", "text": "ls\r"}"#,
        asks: true,
    },
    Method {
        name: "terminal_says",
        about: "Says how what runs in a terminal stands. The user sees it at its tab, and `wait` goes by it.",
        params: &[
            ("terminal", "its id"),
            ("stand", "working, waiting, done, failed, or none to take it back"),
            ("progress", "how far it is, of 100"),
            ("message", "a few words"),
        ],
        answer: "said",
        example: r#"{"terminal": "1a2b3c4d", "stand": "working", "progress": 40}"#,
        asks: false,
    },
    Method {
        name: "terminal_notice",
        about: "Tells the user something from a terminal. A notice of the system only if they allowed those.",
        params: &[("terminal", "its id"), ("message", "what to tell"), ("title", "a title")],
        answer: "said",
        example: r#"{"terminal": "1a2b3c4d", "message": "The build is done"}"#,
        asks: false,
    },
    Method {
        name: "terminal_clear",
        about: "Takes away what a terminal showed, on all devices, but for the line one types in.",
        params: &[("terminal", "its id"), ("reset", "also the mode that a program left it in")],
        answer: "terminal_cleared",
        example: r#"{"terminal": "1a2b3c4d"}"#,
        asks: false,
    },
    Method {
        name: "terminal_close",
        about: "Closes a terminal and ends what runs in it, or puts it away for a minute.",
        params: &[("terminal", "its id"), ("undo", "go on for a minute, so `undo` can bring it back")],
        answer: "terminal_closed, with its name if it was put away",
        example: r#"{"terminal": "1a2b3c4d"}"#,
        asks: false,
    },
    Method {
        name: "terminal_reopen",
        about: "Brings back a terminal that was put away, still running and where it was.",
        params: &[("terminal", "its id")],
        answer: "terminal_started",
        example: r#"{"terminal": "1a2b3c4d"}"#,
        asks: false,
    },
    Method {
        name: "undo",
        about: "Puts back what was closed last in this project where it was: a block, several or a tab.",
        params: &[],
        answer: "undone: blocks, and what it was called",
        example: "{}",
        asks: false,
    },
    Method {
        name: "block_tell",
        about: "Says something to an agent, or types a line into a terminal.",
        params: &[("block", "its id"), ("text", "what to say")],
        answer: "told",
        example: r#"{"block": "1a2b3c4d", "text": "also the readme"}"#,
        asks: true,
    },
    Method {
        name: "block_close",
        about: "Stops what a block does, or puts away its card.",
        params: &[("block", "its id")],
        answer: "closed",
        example: r#"{"block": "1a2b3c4d"}"#,
        asks: false,
    },
    Method {
        name: "rename",
        about: "Gives a chat, a terminal or a page a name that the user sees.",
        params: &[("block", "its id"), ("name", "what to call it")],
        answer: "renamed: block, name",
        example: r#"{"block": "1a2b3c4d", "name": "Tests"}"#,
        asks: false,
    },
    Method {
        name: "start_beside",
        about: "Has another agent do a task beside this chat, where the user sees it.",
        params: &[
            ("text", "what it has to do"),
            ("name", "two to four words for the user"),
            ("agent", "which agent; the same as this one unless given"),
            ("copy", "work in a copy of the project on a branch"),
            ("fresh", "do not tell it what was said here"),
            ("key", "asking twice with the same key makes one"),
        ],
        answer: "started_beside: block, the id of the new chat",
        example: r#"{"text": "fix the failing test", "name": "Fix the test"}"#,
        asks: false,
    },
    Method {
        name: "show_file",
        about: "Gives the user files in this chat, to open, save and share on whatever device they are.",
        params: &[("paths", "the files")],
        answer: "files: path, size",
        example: r#"{"paths": ["/tmp/report.pdf"]}"#,
        asks: false,
    },
    Method {
        name: "open_file",
        about: "Shows a file beside the chat, in whatever shows such files.",
        params: &[("path", "the file"), ("with", "the plugin to show it with")],
        answer: "shown, and with what",
        example: r#"{"path": "/tmp/report.pdf"}"#,
        asks: false,
    },
    Method {
        name: "page_file",
        about: "The address the browser can open a page of this project at.",
        params: &[("path", "the file, inside the project")],
        answer: "address",
        example: r#"{"path": "docs/index.html"}"#,
        asks: false,
    },
    Method {
        name: "view_open",
        about: "Shows a view of a plugin to the user, and answers its id.",
        params: &[
            ("plugin", "the plugin"),
            ("name", "which view of it"),
            ("params", "what the plugin is to show"),
            ("key", "asking twice with the same key makes one"),
        ],
        answer: "view: the id",
        example: r#"{"plugin": "board", "params": {"list": "todo"}}"#,
        asks: false,
    },
    Method {
        name: "plugin_call",
        about: "Calls a method of a plugin and answers what it says.",
        params: &[("plugin", "the plugin"), ("method", "from `plugins`"), ("params", "what the method takes")],
        answer: "result",
        example: r#"{"plugin": "board", "method": "add", "params": {"title": "Fix the login"}}"#,
        asks: true,
    },
    Method {
        name: "plugin_shared",
        about: "What the views of a plugin share in this project, by name.",
        params: &[("plugin", "the plugin"), ("name", "only this one")],
        answer: "values, and how many steps there are to undo and redo",
        example: r#"{"plugin": "chess"}"#,
        asks: false,
    },
    Method {
        name: "plugin_share",
        about: "Changes what the views of a plugin share. Every device sees it at once.",
        params: &[
            ("plugin", "the plugin"),
            ("set", "a value for each name; null takes one away"),
            ("live", "not kept over a restart"),
        ],
        answer: "values: those that are others now",
        example: r#"{"plugin": "chess", "set": {"turn": "black"}}"#,
        asks: true,
    },
    Method {
        name: "plugin_undo",
        about: "Takes back the last change to what the views of a plugin share.",
        params: &[("plugin", "the plugin"), ("redo", "does it again instead")],
        answer: "values: those that are others now",
        example: r#"{"plugin": "chess"}"#,
        asks: true,
    },
    Method {
        name: "plugin_check",
        about: "Opens the views of a plugin where nobody sees them, wide and narrow, and says what is wrong.",
        params: &[("plugin", "the plugin"), ("params", "what its views are opened with")],
        answer: "health: views, with what each shows or what is wrong with it, wrong[], memory and times",
        example: r#"{"plugin": "chess"}"#,
        asks: false,
    },
    Method {
        name: "plugin_picture",
        about: "What a view of a plugin looks like. The app on the computer draws it, unseen.",
        params: &[
            ("plugin", "the plugin"),
            ("name", "which view of it, if there are several"),
            ("params", "what it is opened with"),
            ("view", "one that is open, instead"),
            ("wide", "false as on a phone"),
            ("dark", "in the dark"),
        ],
        answer: "data: a PNG, in base64",
        example: r#"{"plugin": "chess", "wide": true, "dark": true}"#,
        asks: false,
    },
    Method {
        name: "browser",
        about: "The browser the user sees: open, read, click, type, key, scroll, picture, eval.",
        params: &[
            ("action", "open, tabs, read, click, type, key, scroll, picture, eval, back, reload or close"),
            ("address", "for open"),
            ("ref", "the number of what to click or type into, from read"),
            ("text", "what to type"),
            ("key", "which key"),
            ("script", "one line of JavaScript, for eval"),
            ("tab", "which tab; the one in front unless given"),
        ],
        answer: "answer: what the page said, and what can be used on it",
        example: r#"{"action": "open", "address": "localhost:3000"}"#,
        asks: true,
    },
    Method {
        name: "secrets",
        about: "The keys and passwords the user gave for this project: what they are called and where they go, never what they are.",
        params: &[],
        answer: "secrets: name, host, how, given, used, allowed",
        example: "{}",
        asks: false,
    },
    Method {
        name: "secret_ask",
        about: "Asks the user for a key or password, on a card that only they see.",
        params: &[
            ("name", "what to call it"),
            ("host", "the one server it may go to"),
            ("how", "bearer, basic:USER or header:NAME; bearer unless given"),
            ("why", "for the user, in a few words"),
            ("again", "only say how it stands, without asking them once more"),
        ],
        answer: "state: given, asked or refused",
        example: r#"{"name": "STRIPE_KEY", "host": "api.stripe.com", "why": "to read the last payments"}"#,
        asks: true,
    },
    Method {
        name: "secret_request",
        about: "Has the bridge make a request with a secret, which is not in what comes back.",
        params: &[
            ("name", "of the secret"),
            ("method", "GET, HEAD, POST, PUT, PATCH or DELETE; GET unless given"),
            ("url", "the whole address, at the host of the secret"),
            ("headers", "more of them, by name"),
            ("body", "text to send"),
            ("file", "true if the answer goes into a file, and so may be up to 24 MB instead of 1"),
        ],
        answer: "status, headers, body or base64, and whether it was cut",
        example: r#"{"name": "STRIPE_KEY", "url": "https://api.stripe.com/v1/balance"}"#,
        asks: true,
    },
    Method {
        name: "secret_forget",
        about: "Forgets a secret of this project.",
        params: &[("name", "which one")],
        answer: "secret_forgotten",
        example: r#"{"name": "STRIPE_KEY"}"#,
        asks: false,
    },
    Method {
        name: "action",
        about: "Does what a key or a menu of the app does, in the window that was in front last.",
        params: &[("action", "its name and what it takes, such as `tab 2`; all of them are listed without it")],
        answer: "answer: done, or actions [{id, label, takes, keys [{keys, from}], agents}]",
        example: r#"{"action": "tab 2"}"#,
        asks: true,
    },
];

/// The one of that name, if it is one of ours.
pub fn method(name: &str) -> Option<&'static Method> {
    METHODS.iter().find(|method| method.name == name)
}

/// `tive api`, `tive api METHOD [JSON]`, `tive api METHOD --help`.
pub async fn run(bridge: anyhow::Result<Bridge>, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let Some(what) = words.0.first().cloned() else {
        return list(out);
    };
    if what == "--doc" {
        out.line(markdown());
        return Ok(());
    }
    let asks = |word: &str| matches!(word, "help" | "--help" | "-h" | "?");
    if asks(&what) {
        return list(out);
    }
    let Some(method) = method(&what) else {
        let near = super::help::meant(&what, &METHODS.iter().map(|method| method.name).collect::<Vec<_>>());
        let guess = near.map(|one| format!("; did you mean `{one}`?")).unwrap_or_default();
        return Err(Failure::new(Code::BadRequest, format!("there is no method “{what}”{guess}"))
            .with_next("tive api lists them all")
            .into());
    };
    words.0.remove(0);
    if words.0.first().is_some_and(|word| asks(word)) {
        out.line(one(method));
        return Ok(());
    }
    let mut fields = json_of(words.0.first().cloned())?;
    ensure!(fields.is_object(), "a method takes one JSON object, as in: {}", method.example);
    let mut bridge = bridge?;
    let answer = bridge.answer(method.name, fields.take()).await?;
    if answer["type"] == "error" {
        let message = answer["message"].as_str().unwrap_or("it did not work").to_owned();
        let code = answer["code"].as_str().map(Code::parse).unwrap_or_else(|| crate::failure::code_of(&message));
        return Err(Failure { code, message, next: answer["next"].as_str().map(str::to_owned) }.into());
    }
    // The answer as it comes, for the program that asked.
    println!("{answer}");
    Ok(())
}

/// All of them, with what each takes.
fn list(out: &Out) -> anyhow::Result<()> {
    let all: Vec<Value> = METHODS
        .iter()
        .map(|method| {
            let params =
                method.params.iter().map(|(name, about)| json!({"name": name, "about": about})).collect::<Vec<_>>();
            json!({"name": method.name, "about": method.about, "params": params, "answer": method.answer,
                "example": method.example, "asks": method.asks})
        })
        .collect();
    out.value(&json!({"methods": all}));
    let rows: Vec<Vec<Cell>> = METHODS
        .iter()
        .map(|method| {
            let params: Vec<&str> = method.params.iter().map(|(name, _)| *name).collect();
            vec![
                Cell::dim(method.name),
                Cell::new(method.about),
                Cell::dim(match params.is_empty() {
                    true => String::new(),
                    false => format!("({})", params.join(", ")),
                }),
            ]
        })
        .collect();
    out.table(&rows, 1);
    out.line(format!("\n{} methods. One with an example: tive api NAME --help", METHODS.len()));
    Ok(())
}

/// One method, with an example.
fn one(method: &Method) -> String {
    let mut said = format!("{}\n  {}\n", method.name, method.about);
    match method.params.is_empty() {
        true => said += "\n  It takes nothing.\n",
        false => {
            said += "\n  It takes:\n";
            for (name, about) in method.params {
                said += &format!("    {name}: {about}\n");
            }
        }
    }
    said += &format!("\n  It answers: {}\n", method.answer);
    said += &format!("\n  As in: tive api {} '{}'\n", method.name, method.example);
    if method.asks {
        said += "\n  It acts for the user, so the bridge may ask them first.\n";
    }
    said
}

/// `docs/API.md`, as the test says it has to be.
pub fn markdown() -> String {
    let mut said = String::from(
        "# The API of the bridge\n\n\
         Everything between an app and the bridge is one JSON object a frame, over the socket, `ws://127.0.0.1:PORT/?token=…`.\n\
         This is what is meant for others: what `tive api` calls, and what the app calls. `tive api METHOD '{\"…\": …}'`\n\
         sends one and prints the answer; `tive api` lists them.\n\n\
         Every failure answers `{\"type\": \"error\", \"code\": …, \"message\": …, \"next\": …}`, where the code is one of\n\
         `not_found`, `not_allowed`, `bad_request`, `away`, `timeout`, `conflict` or `failed`.\n\n\
         Methods that act for the user go through the same permission as the command that does the same thing: the\n\
         bridge asks them once per chat before an agent types into a terminal, clicks or types on a page, or calls a\n\
         method of a plugin that acts. The ones marked so here may ask.\n\n\
         This file is made from the table in `crates/tive-bridge/src/cli/api.rs`, and a test keeps it so.\n",
    );
    for method in METHODS {
        said += &format!("\n## `{}`\n\n{}\n\n", method.name, method.about);
        match method.params.is_empty() {
            true => said += "Takes nothing.\n\n",
            false => {
                said += "| What | Which |\n|---|---|\n";
                for (name, about) in method.params {
                    said += &format!("| `{name}` | {about} |\n");
                }
                said += "\n";
            }
        }
        said += &format!("Answers: {}.\n\n", method.answer);
        said += &format!("```bash\ntive api {} '{}'\n```\n", method.name, method.example);
        if method.asks {
            said += "\nMay ask the user first: it acts for them.\n";
        }
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reference is made from the table, so the two cannot drift apart.
    #[test]
    fn the_doc_is_what_the_table_says() {
        // Git gives files other line ends on Windows.
        let have = include_str!("../../../../docs/API.md").replace("\r\n", "\n");
        assert!(
            have.trim_end() == markdown().trim_end(),
            "docs/API.md is not current: make it again with `tive api --doc > docs/API.md`"
        );
    }

    #[test]
    fn every_method_is_there_once_and_says_what_it_takes() {
        let mut names = METHODS.iter().map(|method| method.name).collect::<Vec<_>>();
        names.sort();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count, "a method is in the table twice");
        for method in METHODS {
            assert!(!method.about.is_empty() && method.about.ends_with('.'), "{}", method.name);
            let example: Value = serde_json::from_str(method.example).expect("an example is JSON");
            assert!(example.is_object(), "{}", method.name);
            // What it takes is written down for the one who calls it.
            let said = one(method);
            for (name, _) in method.params {
                assert!(said.contains(name), "{} does not say what {name} is", method.name);
            }
        }
    }

    #[test]
    fn a_method_is_listed_with_what_it_takes() {
        let said = markdown();
        for method in METHODS {
            assert!(said.contains(&format!("## `{}`", method.name)), "{}", method.name);
        }
        assert!(one(method("terminal_text").unwrap()).contains("As in: tive api terminal_text"));
    }
}
