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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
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
    /// Its command that tells how much of the plan is used, if it does not say
    /// so in a chat.
    pub limits: &'static [&'static str],
    /// What it can do that others may not, for these to know.
    pub can: &'static str,
    /// Set for its process.
    env: &'static [(&'static str, &'static str)],
}

/// `TIVE_CHAT` in a process of several chats, where the agent says which it is.
pub const SHARED: &str = "shared";

impl Kind {
    /// One that the user added, which speaks ACP.
    pub fn added(
        id: &'static str,
        name: &'static str,
        program: &'static str,
        args: &'static [&'static str],
        env: &'static [(&'static str, &'static str)],
    ) -> Self {
        Self { id, name, program, protocol: Protocol::Acp, args, login: "", limits: &[], can: "", env }
    }

    /// Whether one process serves all its chats. That pays off for OpenCode, which
    /// takes 250 MB for the first and 20 for each other. It also tells the commands
    /// it runs which chat they are of (`OPENCODE_SESSION_ID`), as `tive` has to know.
    pub fn is_shared(&self) -> bool {
        self.id == "opencode"
    }
}

pub const KINDS: &[Kind] = &[
    Kind {
        id: "pi",
        name: "Pi",
        program: "pi",
        protocol: Protocol::Pi,
        args: &[],
        login: "pi, then /login",
        limits: &[],
        can: "",
        env: &[],
    },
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
        limits: &[],
        can: "",
        env: &[],
    },
    Kind {
        id: "codex",
        name: "Codex",
        program: "codex",
        protocol: Protocol::Codex,
        args: &["app-server"],
        login: "codex login",
        limits: &[],
        can: "makes pictures",
        env: &[],
    },
    Kind {
        id: "opencode",
        name: "OpenCode",
        program: "opencode",
        protocol: Protocol::Acp,
        args: &["acp"],
        login: "opencode auth login",
        limits: &[],
        can: "",
        env: &[],
    },
    Kind {
        id: "cursor",
        name: "Cursor",
        program: "cursor-agent",
        protocol: Protocol::Acp,
        args: &["acp"],
        login: "cursor-agent login",
        limits: &[],
        can: "",
        env: &[],
    },
    Kind {
        id: "gemini",
        name: "Gemini",
        program: "gemini",
        protocol: Protocol::Acp,
        args: &["--acp"],
        login: "gemini",
        limits: &[],
        can: "",
        env: &[],
    },
    Kind {
        id: "antigravity",
        name: "Antigravity",
        program: "agy",
        protocol: Protocol::Acp,
        args: &["acp"],
        login: "agy acp --login",
        limits: &["usage", "--json"],
        can: "makes pictures",
        env: &[],
    },
    Kind {
        id: "copilot",
        name: "Copilot",
        program: "copilot",
        protocol: Protocol::Acp,
        args: &["--acp"],
        login: "copilot login",
        limits: &[],
        can: "",
        env: &[],
    },
];

pub fn kind(id: &str) -> &'static Kind {
    let ours = KINDS.iter().find(|kind| kind.id == id);
    ours.or_else(|| crate::added::kind(id)).unwrap_or(&KINDS[0])
}

/// Stands before what the user says, after what was said elsewhere.
pub const NEXT: &str = "The user's next message:";

/// What makes pi ask before it does something, for `--extension`.
pub fn pi_asks(state: &Path) -> PathBuf {
    state.join("pi-asks.ts")
}

/// Puts that in place.
pub fn install(state: &Path) {
    if let Err(error) = crate::config::write_private(&pi_asks(state), include_bytes!("pi-asks.ts")) {
        crate::log!("chats of pi cannot have limits: {error}");
    }
}

/// Another chat of the same agent that this one goes on from, with its memory.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fork {
    /// The agent's own name for it.
    pub native: String,
    /// The first prompt that is left out, and how many like it came before.
    pub before: Option<(String, usize)>,
}

impl Fork {
    /// Which of its prompts is the first that is left out.
    fn find<'a>(&self, prompts: impl Iterator<Item = &'a str>) -> Option<usize> {
        let (text, nth) = self.before.as_ref()?;
        let is_it = |prompt: &str| {
            let prompt = tive_proto::typed(prompt).trim();
            prompt == text || prompt.strip_suffix(&**text).is_some_and(|rest| rest.trim_end().ends_with(NEXT))
        };
        prompts.enumerate().filter(|(_, prompt)| is_it(prompt)).nth(*nth).map(|(at, _)| at)
    }
}

/// What to tell the agent: with what was said before, unless it knows.
fn told(command: &Value, knows: bool) -> String {
    let message = string(command, "message").unwrap_or_default();
    match string(command, "carried").filter(|_| !knows) {
        Some(carried) => format!("{carried}\n\n{message}"),
        None => message.to_owned(),
    }
}

/// How much of a plan is used, from 0 to 1, and when that starts over.
fn limit(name: String, used: f64, resets_at: Option<i64>) -> Value {
    json!({"name": name, "used": used.clamp(0., 1.), "resetsAt": resets_at})
}

fn milliseconds(date: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(date).ok().map(|at| at.timestamp_millis())
}

/// What `agy usage --json` says.
pub fn limits_of_antigravity(said: &Value) -> Vec<Value> {
    let groups = said["command"]["data"]["groups"].as_array().cloned().unwrap_or_default();
    let buckets = groups.iter().flat_map(|group| {
        let of = string(group, "name").filter(|_| groups.len() > 1).map(|name| format!(", {name}")).unwrap_or_default();
        let buckets = group["buckets"].as_array().into_iter().flatten();
        buckets.filter_map(move |bucket| {
            let name = if bucket["window"] == "weekly" { "Week" } else { "5 hours" };
            let used = 1. - bucket["remaining_fraction"].as_f64()?;
            Some(limit(format!("{name}{of}"), used, string(bucket, "reset_time").and_then(milliseconds)))
        })
    });
    buckets.collect()
}

/// Questions of an agent to the user, put one after the other.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Asked {
    questions: Vec<Value>,
    answers: Vec<String>,
}

impl Asked {
    fn new(questions: &Value) -> Self {
        Self { questions: questions.as_array().cloned().unwrap_or_default(), answers: Vec::new() }
    }

    /// The dialog that this answers is one of these.
    fn id(dialog: &str) -> &str {
        dialog.split_once('#').map_or(dialog, |(id, _)| id)
    }

    fn is_answered(&self) -> bool {
        self.answers.len() >= self.questions.len()
    }

    fn show(&self, id: &str, out: &mut Out) {
        let at = self.answers.len();
        let Some(question) = self.questions.get(at) else { return };
        let title = string(question, "header").unwrap_or("Question");
        let title = match self.questions.len() {
            0 | 1 => title.to_owned(),
            all => format!("{title} ({} of {all})", at + 1),
        };
        let text = string(question, "question").unwrap_or_default();
        let options = question["options"].as_array().into_iter().flatten().filter_map(|o| string(o, "label"));
        let options: Vec<_> = options.collect();
        // Another one each time, or the apps would not see that it changed.
        let id = if at == 0 { id.to_owned() } else { format!("{id}#{at}") };
        if options.is_empty() {
            out.ask_text(&id, &title, text);
        } else {
            out.ask(&id, &title, text, &options);
        }
    }

    /// What identifies each question, and the answer to it.
    fn pairs(&self, key: &str) -> impl Iterator<Item = (String, &String)> {
        let keys = self.questions.iter().map(move |question| string(question, key).unwrap_or_default().to_owned());
        keys.zip(&self.answers)
    }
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
    pub fork: Option<Fork>,
    /// What it is told of Tive.
    pub guide: String,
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
            fork: None,
            guide: String::new(),
        }
    }
}

/// Changing these makes something run later, without being asked again.
const RUNS: [&str; 18] = [
    ".tive",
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
    pub fn allows(&self, is_read: bool, files: &[&str]) -> bool {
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

    /// The chat that Claude goes on from and where to cut it, if it can and did
    /// not do so yet.
    fn claude_fork(&self) -> Option<(&str, Option<String>)> {
        let fork = self.fork.as_ref()?;
        let is_new = !claude::is_stored(self.native.as_ref().unwrap_or(&self.sid));
        Some((&*fork.native, claude::cut(fork)?)).filter(|_| is_new)
    }

    pub fn args(&self) -> Vec<String> {
        let mut args: Vec<String> = self.kind.args.iter().map(|arg| (*arg).to_owned()).collect();
        if self.kind.protocol == Protocol::Claude {
            // It only keeps a chat in which something was said, and does not
            // start if it is told to go on with any other.
            let chat = self.native.as_ref().unwrap_or(&self.sid);
            if let Some((other, cut)) = self.claude_fork() {
                args.extend(["--resume".to_owned(), other.to_owned(), "--fork-session".to_owned()]);
                args.extend(["--session-id".to_owned(), chat.clone()]);
                args.extend(cut.into_iter().flat_map(|at| ["--resume-session-at".to_owned(), at]));
            } else {
                let how = if claude::is_stored(chat) { "--resume" } else { "--session-id" };
                args.extend([how.to_owned(), chat.clone()]);
            }
            // `acceptEdits` also lets commands through that write files. In this
            // mode it asks about both, and we answer for edits.
            args.extend(["--permission-mode".to_owned(), "default".to_owned()]);
            args.extend(["--append-system-prompt".to_owned(), self.guide.clone()]);
            args.extend(self.model.iter().flat_map(|model| ["--model".to_owned(), model.clone()]));
            args.extend(self.thinking.iter().flat_map(|level| ["--effort".to_owned(), level.clone()]));
        }
        args
    }

    pub fn env(&self) -> Vec<(&'static str, String)> {
        // OpenCode runs anything by default. Told to ask, it asks us.
        let chat = if self.kind.is_shared() { SHARED.to_owned() } else { self.sid.clone() };
        let mut env = vec![("TIVE_CHAT", chat)];
        env.extend(self.kind.env.iter().map(|(name, value)| (*name, (*value).to_owned())));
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

    /// How much of the plan is used. Each is made by `limit`.
    fn limits(&mut self, list: Vec<Value>, plan: Option<&str>) {
        self.event(json!({"type": "limits", "list": list, "plan": plan}));
    }

    /// What an agent has set itself to do, and what of it is done. `turn` tells one list from the next.
    fn plan(&mut self, turn: &str, steps: &[(String, bool)]) {
        let lines = steps.iter().map(|(step, done)| format!("- [{}] {step}", if *done { "x" } else { " " }));
        let result = lines.collect::<Vec<_>>().join("\n");
        let id = if turn.is_empty() { "plan".into() } else { format!("plan {turn}") };
        let tool = Tool { id, name: "plan".into(), result, ..Tool::default() };
        self.start_tool(&tool);
        self.end_tool(&tool, false);
        self.steps(steps.iter().filter(|(_, done)| *done).count(), steps.len());
    }

    fn steps(&mut self, done: usize, all: usize) {
        self.event(json!({"type": "steps", "done": done, "all": all}));
    }

    fn start_tool(&mut self, tool: &Tool) {
        // Claude Code keeps its list with a tool.
        if let Some(todos) = tool.args["todos"].as_array() {
            self.steps(todos.iter().filter(|todo| todo["status"] == "completed").count(), todos.len());
        }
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

/// Whether a line for the shell is nothing but a command of ours that is free to
/// use: it shows something to the user, or has to do with agents, which get no
/// more access than the one that starts them. Never `tive run` and the like.
pub fn is_ours(line: &str) -> bool {
    let (mut words, mut word, mut quote) = (Vec::new(), String::new(), None);
    let mut letters = line.trim().chars();
    while let Some(letter) = letters.next() {
        match (quote, letter) {
            (Some(open), _) if open == letter => quote = None,
            // The shell does something of its own with these, even there.
            (Some('"') | None, '$' | '`' | '\\') => return false,
            (Some(_), _) => word.push(letter),
            (None, '"' | '\'') => quote = Some(letter),
            (None, ';' | '&' | '|' | '<' | '>' | '(' | ')' | '\n' | '{' | '}' | '*' | '?' | '!' | '#') => return false,
            (None, _) if letter.is_whitespace() => words.push(std::mem::take(&mut word)),
            (None, _) => word.push(letter),
        }
    }
    words.push(word);
    // On another computer, nothing is free.
    if words.iter().any(|word| word.starts_with("--on")) {
        return false;
    }
    let mut words = words.iter().filter(|word| !word.is_empty());
    let free = ["help", "show", "list", "read", "wait", "agent", "agents", "tell", "close"];
    quote.is_none()
        && words.next().is_some_and(|word| word == "tive")
        && words.next().is_some_and(|word| free.contains(&&**word))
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
