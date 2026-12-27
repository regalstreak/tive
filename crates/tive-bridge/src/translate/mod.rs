//! Agents other than pi, made to look like pi.
//!
//! The hub knows one vocabulary, that of `pi --mode rpc`. A translator sits
//! between it and the output of another agent, and turns each line of one into
//! lines of the other. Translators do no I/O, so recorded sessions test them.

mod acp;
mod claude;
mod codex;

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::transcript::string;

/// How much an agent may do without asking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Access {
    /// Asks before changing files and running commands.
    Ask,
    /// Changes files freely, asks before running commands.
    #[default]
    Edits,
    /// Never asks.
    Full,
}

impl Access {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "ask" => Self::Ask,
            "edits" => Self::Edits,
            "full" => Self::Full,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Edits => "edits",
            Self::Full => "full",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Pi,
    Acp,
    Codex,
    Claude,
}

/// One kind of agent that can run a chat.
#[derive(Debug)]
pub struct Kind {
    pub id: &'static str,
    pub name: &'static str,
    pub program: &'static str,
    pub protocol: Protocol,
    args: &'static [&'static str],
    /// What to run in a terminal to sign in.
    pub login: &'static str,
}

/// `TIVE_CHAT` in a process of several chats, where the agent says which it is.
pub const SHARED: &str = "shared";

impl Kind {
    /// Whether one process serves all its chats. That pays off for OpenCode, which
    /// takes 250 MB for the first and 20 for each other. It also tells the commands
    /// it runs which chat they are of (`OPENCODE_SESSION_ID`), as `tive` has to know.
    pub fn is_shared(&self) -> bool {
        self.id == "opencode"
    }
}

pub const KINDS: &[Kind] = &[
    Kind { id: "pi", name: "Pi", program: "pi", protocol: Protocol::Pi, args: &[], login: "pi, then /login" },
    Kind {
        id: "claude",
        name: "Claude Code",
        program: "claude",
        protocol: Protocol::Claude,
        args: &[
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--permission-prompt-tool",
            "stdio",
        ],
        login: "claude auth login",
    },
    Kind {
        id: "codex",
        name: "Codex",
        program: "codex",
        protocol: Protocol::Codex,
        args: &["app-server"],
        login: "codex login",
    },
    Kind {
        id: "opencode",
        name: "OpenCode",
        program: "opencode",
        protocol: Protocol::Acp,
        args: &["acp"],
        login: "opencode auth login",
    },
    Kind {
        id: "cursor",
        name: "Cursor",
        program: "cursor-agent",
        protocol: Protocol::Acp,
        args: &["acp"],
        login: "cursor-agent login",
    },
    Kind {
        id: "gemini",
        name: "Gemini",
        program: "gemini",
        protocol: Protocol::Acp,
        args: &["--acp"],
        login: "gemini",
    },
    Kind {
        id: "antigravity",
        name: "Antigravity",
        program: "agy",
        protocol: Protocol::Acp,
        args: &["acp"],
        login: "agy acp --login",
    },
    Kind {
        id: "copilot",
        name: "Copilot",
        program: "copilot",
        protocol: Protocol::Acp,
        args: &["--acp"],
        login: "copilot login",
    },
];

pub fn kind(id: &str) -> &'static Kind {
    KINDS.iter().find(|kind| kind.id == id).unwrap_or(&KINDS[0])
}

/// What a chat needs its agent to know when it starts.
#[derive(Clone, Debug)]
pub struct Launch {
    pub kind: &'static Kind,
    pub sid: String,
    pub cwd: String,
    /// The agent's own name for this chat, once it has one.
    pub native: Option<String>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub access: Access,
    /// It said something in this chat before.
    pub was_answered: bool,
    /// The agent is asked to tell the whole chat again, for one that was not
    /// started here.
    pub replay: bool,
    /// Servers of tools (MCP), for agents that take them when a chat opens.
    pub tools: Value,
}

impl Default for Launch {
    fn default() -> Self {
        Self {
            kind: &KINDS[0],
            sid: String::new(),
            cwd: String::new(),
            native: None,
            model: None,
            thinking: None,
            access: Access::default(),
            was_answered: false,
            replay: false,
            tools: Value::Null,
        }
    }
}

/// Changing these makes something run later, without being asked again.
const RUNS: [&str; 17] = [
    ".git",
    ".claude",
    ".codex",
    ".opencode",
    ".cursor",
    ".gemini",
    ".pi",
    ".agents",
    ".vscode",
    ".idea",
    ".zed",
    ".husky",
    ".github",
    ".mcp.json",
    ".envrc",
    ".gitmodules",
    ".gitattributes",
];

/// Where a path leads, also if its end is not there yet.
fn leads_to(path: &Path) -> Option<PathBuf> {
    if path.components().any(|part| part == Component::ParentDir) {
        return None;
    }
    let mut rest = Vec::new();
    let mut at = path;
    loop {
        if let Ok(real) = crate::config::real(&at) {
            return Some(rest.iter().rev().fold(real, |path, name| path.join(name)));
        }
        // A link to nowhere: it would be made there.
        if at.is_symlink() {
            return None;
        }
        rest.push(at.file_name()?);
        at = at.parent()?;
    }
}

impl Launch {
    /// Whether an agent may do this without being asked about it. `files` are all
    /// that it reads or changes, or nothing if that is not known.
    fn allows(&self, is_read: bool, files: &[&str]) -> bool {
        match self.access {
            Access::Full => true,
            Access::Ask => false,
            Access::Edits => !files.is_empty() && files.iter().all(|file| self.is_harmless(is_read, file)),
        }
    }

    fn is_harmless(&self, is_read: bool, file: &str) -> bool {
        let Ok(project) = crate::config::real(Path::new(&self.cwd)) else { return false };
        // `join` takes an absolute path as it is; `~` is for a shell.
        let Some(file) = leads_to(&project.join(file)).filter(|_| !file.starts_with('~')) else { return false };
        let Ok(inside) = file.strip_prefix(&project) else { return false };
        let runs = |part: Component| RUNS.iter().any(|name| part.as_os_str().eq_ignore_ascii_case(name));
        is_read || !inside.components().any(runs)
    }

    pub fn args(&self) -> Vec<String> {
        let mut args: Vec<String> = self.kind.args.iter().map(|arg| (*arg).to_owned()).collect();
        if self.kind.protocol == Protocol::Claude {
            // It only keeps a chat in which something was said, and does not
            // start if it is told to go on with any other.
            let chat = self.native.as_ref().unwrap_or(&self.sid);
            let how = if claude::is_stored(chat) { "--resume" } else { "--session-id" };
            args.extend([how.to_owned(), chat.clone()]);
            // `acceptEdits` also lets commands through that write files. In this
            // mode it asks about both, and we answer for edits.
            args.extend(["--permission-mode".to_owned(), "default".to_owned()]);
            args.extend(["--append-system-prompt".to_owned(), crate::cli::GUIDE.to_owned()]);
            args.extend(self.model.iter().flat_map(|model| ["--model".to_owned(), model.clone()]));
            args.extend(self.thinking.iter().flat_map(|level| ["--effort".to_owned(), level.clone()]));
        }
        args
    }

    pub fn env(&self) -> Vec<(&'static str, String)> {
        // OpenCode runs anything by default. Told to ask, it asks us.
        let chat = if self.kind.is_shared() { SHARED.to_owned() } else { self.sid.clone() };
        let mut env = vec![("TIVE_CHAT", chat)];
        if self.kind.id == "opencode" {
            env.push(("OPENCODE_PERMISSION", r#"{"bash":"ask","edit":"ask"}"#.into()));
        }
        env
    }

    pub fn translator(&self) -> Option<Box<dyn Translate>> {
        match self.kind.protocol {
            Protocol::Pi => None,
            Protocol::Acp => Some(Box::new(acp::Acp::new(self.clone()))),
            Protocol::Codex => Some(Box::new(codex::Codex::new(self.clone()))),
            Protocol::Claude => Some(Box::new(claude::Claude::new(self.clone()))),
        }
    }
}

pub trait Translate: Send {
    /// The first lines to write.
    fn start(&mut self, out: &mut Out);
    /// A command of the hub.
    fn command(&mut self, command: &Value, out: &mut Out);
    /// A line the agent printed.
    fn output(&mut self, line: &Value, out: &mut Out);
    /// All it knows, for the translator of the next bridge.
    fn state(&self) -> Value;
    /// Goes on from there. Not if another version wrote it that knew other things.
    fn restore(&mut self, state: Value) -> bool;
}

/// Both for a translator that can be written down, but for its `launch`.
macro_rules! keeps_its_state {
    () => {
        fn state(&self) -> Value {
            serde_json::to_value(self).unwrap_or_default()
        }

        fn restore(&mut self, state: Value) -> bool {
            let Ok(known) = serde_json::from_value::<Self>(state) else { return false };
            let launch = std::mem::take(&mut self.launch);
            *self = Self { launch, ..known };
            true
        }
    };
}
use keeps_its_state;

/// What came of translating one line.
#[derive(Default)]
pub struct Out {
    /// For the agent.
    pub write: Vec<Value>,
    /// For the hub.
    pub events: Vec<Value>,
    /// Whether an assistant message is being streamed.
    pub speaking: bool,
    /// Whether the agent showed anything since the turn started.
    pub spoke: bool,
}

impl Out {
    fn event(&mut self, event: Value) {
        self.events.push(event);
    }

    fn respond(&mut self, to: &Value, data: Value) {
        let (id, command) = (&to["id"], &to["type"]);
        self.event(json!({"type": "response", "id": id, "command": command, "success": true, "data": data}));
    }

    fn refuse(&mut self, to: &Value, error: &str) {
        let (id, command) = (&to["id"], &to["type"]);
        self.event(json!({"type": "response", "id": id, "command": command, "success": false, "error": error}));
    }

    /// Something the hub never asked for, in the shape of an answer.
    fn catalog(&mut self, command: &str, key: &str, list: Vec<Value>) {
        self.event(json!({"type": "response", "command": command, "success": true, "data": {key: list}}));
    }

    fn start_turn(&mut self) {
        self.spoke = false;
        self.event(json!({"type": "agent_start"}));
    }

    fn say(&mut self, text: &str) {
        self.delta("text_delta", text);
    }

    fn think(&mut self, text: &str) {
        self.delta("thinking_delta", text);
    }

    fn delta(&mut self, kind: &str, text: &str) {
        if text.is_empty() {
            return;
        }
        self.spoke = true;
        if !std::mem::replace(&mut self.speaking, true) {
            self.event(json!({"type": "message_start", "message": {"role": "assistant"}}));
        }
        self.event(json!({"type": "message_update", "assistantMessageEvent": {"type": kind, "delta": text}}));
    }

    fn end_message(&mut self) {
        if std::mem::take(&mut self.speaking) {
            self.event(json!({"type": "message_end", "message": {"role": "assistant", "content": []}}));
        }
    }

    fn settle(&mut self) {
        self.end_message();
        self.event(json!({"type": "agent_settled"}));
    }

    /// The chat cannot go on: the hub stops the agent and says why.
    /// The chat goes on without what was said, which the user should know.
    fn forgot(&mut self, launch: &Launch) {
        if launch.was_answered {
            let text = format!("{} no longer has this chat, so it does not remember it.", launch.kind.name);
            self.event(json!({"type": "extension_ui_request", "method": "notify", "message": text}));
        }
    }

    fn fail(&mut self, error: String) {
        self.event(json!({"type": "agent_failed", "error": error}));
    }

    fn usage(&mut self, used: Option<u64>, size: Option<u64>, cost: Option<f64>) {
        self.event(json!({"type": "usage", "used": used, "size": size, "cost": cost}));
    }

    fn start_tool(&mut self, tool: &Tool) {
        self.spoke = true;
        self.end_message();
        self.event(json!({"type": "tool_execution_start", "toolCallId": tool.id, "toolName": tool.name,
            "args": tool.args}));
    }

    fn update_tool(&mut self, tool: &Tool) {
        self.event(json!({"type": "tool_execution_update", "toolCallId": tool.id, "toolName": tool.name,
            "args": tool.args, "partialResult": {"content": [{"type": "text", "text": tool.result}]}}));
    }

    fn end_tool(&mut self, tool: &Tool, failed: bool) {
        let mut content = vec![json!({"type": "text", "text": tool.result})];
        content.extend(tool.pictures.iter().cloned());
        self.event(json!({"type": "tool_execution_end", "toolCallId": tool.id, "toolName": tool.name,
            "args": tool.args, "isError": failed,
            "result": {"content": content, "details": {"diff": tool.diff}}}));
    }

    /// A question with a few answers. The hub answers with the text of one.
    fn ask(&mut self, id: &str, title: &str, message: &str, options: &[&str]) {
        self.event(json!({"type": "extension_ui_request", "id": id, "method": "select", "title": title,
            "message": message, "options": options}));
    }

    fn ask_text(&mut self, id: &str, title: &str, message: &str) {
        self.event(json!({"type": "extension_ui_request", "id": id, "method": "input", "title": title,
            "message": message}));
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Tool {
    id: String,
    /// By pi's names: `bash`, `read`, `edit`, `write`, `grep`, `find`, `ls`, or
    /// whatever the agent calls it.
    name: String,
    args: Value,
    result: String,
    diff: String,
    /// As pi has them: `{type: "image", mimeType, data}`.
    pictures: Vec<Value>,
}

/// The pictures among the parts of a result, however the agent writes them.
fn pictures<'a>(parts: impl IntoIterator<Item = &'a Value>) -> Vec<Value> {
    let picture = |part: &'a Value| {
        let (source, url) = (&part["source"], string(part, "imageUrl"));
        let (mime, data) = match url.and_then(|url| url.strip_prefix("data:")?.split_once(";base64,")) {
            Some((mime, data)) => (Some(mime), data),
            None if string(part, "type") != Some("image") => return None,
            None => match string(source, "data") {
                Some(data) => (string(source, "media_type"), data),
                None => (string(part, "mimeType"), string(part, "data")?),
            },
        };
        Some(json!({"type": "image", "mimeType": mime.unwrap_or("image/png"), "data": data}))
    };
    parts.into_iter().filter_map(picture).collect()
}

/// Arguments under the names pi uses for them.
fn tool_args(input: &Value) -> Value {
    let mut args = serde_json::Map::new();
    let pairs = [
        ("path", &["path", "filePath", "file_path", "filepath", "notebook_path"][..]),
        ("command", &["command", "cmd"]),
        ("oldText", &["oldText", "oldString", "old_string"]),
        ("newText", &["newText", "newString", "new_string"]),
        ("content", &["content"]),
    ];
    for (name, theirs) in pairs {
        if let Some(value) = theirs.iter().find_map(|key| string(input, key)) {
            args.insert(name.into(), value.into());
        }
    }
    Value::Object(args)
}

/// The changed and surrounding lines of a patch, without its headers.
fn diff_lines(patch: &str) -> String {
    let is_header = |line: &&str| {
        ["Index: ", "=====", "--- ", "+++ ", "diff ", "index ", "@@", "\\ No newline"]
            .iter()
            .any(|h| line.starts_with(h))
    };
    let mut in_hunk = false;
    let lines = patch.lines().filter(|line| {
        let starts = line.starts_with("@@");
        in_hunk |= starts;
        // Inside a hunk, "--- a" is a removed line that says "-- a".
        !starts && (in_hunk && !line.starts_with('\\') || !is_header(line))
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// Shows where the shell hides the actual command: `/bin/zsh -lc '…'`.
fn unwrap_shell(command: &str) -> String {
    let inner = ["/bin/zsh -lc ", "/bin/bash -lc ", "bash -lc ", "zsh -lc ", "/bin/sh -c "]
        .iter()
        .find_map(|shell| command.strip_prefix(shell));
    let Some(inner) = inner else { return command.to_owned() };
    let quoted = |q: char| inner.strip_prefix(q).and_then(|rest| rest.strip_suffix(q));
    match quoted('\'') {
        Some(plain) => plain.replace(r"'\''", "'"),
        None => quoted('"').map_or_else(|| inner.to_owned(), |plain| plain.replace("\\\"", "\"")),
    }
}

/// `data:` address of an image the hub sent with a prompt.
fn data_url(image: &Value) -> String {
    let (mime, data) = (string(image, "mimeType").unwrap_or("image/png"), string(image, "data").unwrap_or_default());
    format!("data:{mime};base64,{data}")
}

fn images(command: &Value) -> impl Iterator<Item = &Value> {
    command["images"].as_array().into_iter().flatten()
}

/// Whether an error is about not being signed in.
fn is_login_error(error: &str) -> bool {
    let error = error.to_lowercase();
    ["authentication required", "not logged in", "sign in", "log in", "unauthorized", "invalid api key", "/login"]
        .iter()
        .any(|sign| error.contains(sign))
}

fn explain(kind: &Kind, error: &str) -> String {
    if is_login_error(error) {
        format!("{} is not signed in. Run `{}` in a terminal, then try again.", kind.name, kind.login)
    } else {
        error.to_owned()
    }
}

#[cfg(test)]
mod tests;
