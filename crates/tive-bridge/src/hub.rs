//! The one task that owns all chat state. See the crate docs.

mod accounts;
mod api;
mod apps;
mod attention;
mod back;
mod blocks;
mod board;
mod clients;
mod comments;
mod compare;
mod costs;
mod events;
mod far;
mod kept;
mod kinds;
mod kit;
mod layouts;
mod left;
mod looks;
mod moving;
mod notice;
mod programs;
mod prompts;
mod quiet;
mod report;
mod returns;
mod roster;
mod rows;
mod saved;
mod scratch;
mod secrets;
mod settings;
mod triggers;
mod undo;
mod unreached;
mod updates;
mod usage;
mod watching;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use notify::Watcher as _;
use serde_json::{Value, json};
use tive_proto::{Attachment, ChatMessage, Role};
use tokio::sync::{mpsc, watch};

use crate::added::kinds;
use crate::agent::{Agent, Output, Spawn, find_program};
use crate::chats::{self, Chats, Head};
use crate::config::{Config, write_private};
use crate::connection::{self, Frame, Health};
use crate::disk::{self, FileInfo, Index};
use crate::git::{Repo, Turn};
use crate::live::{Messages, Op, drop_settled};
use crate::lock::Lock;
use crate::remote::Remote;
use crate::schedules::{Reason, Schedule, Schedules};
use crate::search;
use crate::transcript::{SessionMeta, Transcript, branch_session, failure, read_session, string};
use crate::translate::{self, Access, KINDS, Kind, Launch, Protocol};
use crate::worktrees::{self, Worktree, Worktrees};
use crate::{log, now_ms, problems, short};

const APPEND_FLUSH: Duration = Duration::from_millis(40);
const SCAN_DELAY: Duration = Duration::from_millis(300);
/// An agent that prints nothing is asked for its state anyway after this long.
const BOOT_SILENT: Duration = Duration::from_secs(8);
const BOOT_DEAD: Duration = Duration::from_secs(45);
/// How long an agent waits for a turn to be recorded.
const RECORDING: Duration = Duration::from_millis(2500);
/// From a prompt being written to the turn starting.
const TURN_START: Duration = Duration::from_secs(30);
const HEARTBEAT: Duration = Duration::from_secs(5);
const SCHEDULE_TICK: Duration = Duration::from_secs(20);
/// After the start, when everyone has what they need.
const PREPARE_SEARCH: Duration = Duration::from_secs(20);
const SWEEP: Duration = Duration::from_secs(60);
const DRAFT_TTL: Duration = Duration::from_secs(15 * 60);
const TRANSCRIPT_TTL: Duration = Duration::from_secs(30 * 60);
/// Chats nobody has open that stay in memory, so switching back is instant.
const MAX_RESTING: usize = 4;
/// A terminal that nobody looks at and that says nothing is only on disk after so long.
const REST: Duration = Duration::from_secs(10 * 60);
const MAX_LISTED: usize = 300;
/// How long what an agent said about its plan is good for.
const PLAN_AGE: Duration = Duration::from_secs(60);

const CATALOG_COMMANDS: [&str; 3] = ["get_available_models", "get_available_thinking_levels", "get_commands"];
const BLOCKED_MODELS: [&str; 1] = ["fable"];

/// A handle for sending messages to the hub.
#[derive(Clone)]
pub struct Hub {
    messages: mpsc::UnboundedSender<Msg>,
    /// What terminals print can wait: twenty that never stop must not hold up a prompt.
    printed: mpsc::UnboundedSender<Msg>,
}

impl Hub {
    pub fn send(&self, message: Msg) {
        // The end of the holder stays behind the last that came from it.
        let way = match message {
            Msg::Held(_) | Msg::Holding(..) => &self.printed,
            _ => &self.messages,
        };
        way.send(message).ok();
    }

    fn after(&self, delay: Duration, message: Msg) {
        let hub = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            hub.send(message);
        });
    }
}

pub enum Msg {
    /// The files of a chat that came from another computer are in place, or not.
    MovedHere(Box<moving::Taken>),
    Connected {
        id: u64,
        sender: mpsc::UnboundedSender<Frame>,
        /// On this machine, rather than a phone.
        local: bool,
    },
    /// A phone was paired, came or went.
    Devices,
    Command {
        conn: u64,
        command: Value,
    },
    /// Of whoever just connected: not one of ours.
    Guest {
        conn: u64,
        guest: crate::guests::Guest,
    },
    /// Which program is at the other end.
    Hands {
        conn: u64,
        hands: crate::hands::Hands,
    },
    Disconnected {
        conn: u64,
    },
    /// Whether a file belongs to a project, for a device that may not see all.
    IsOfAProject(String, tokio::sync::oneshot::Sender<bool>),
    /// From the holder, or that it is gone and all in it.
    Held(Option<Value>),
    /// The way to the holder and what is in it, for a bridge that takes over.
    Holding(crate::held::Link, Vec<Value>),
    /// What a terminal followed is over, and how.
    FollowedEnded(String, String),
    /// What a chat left running, seen after a turn.
    LeftRunning {
        sid: String,
        found: Vec<crate::left::Left>,
    },
    LookAtLeft,
    /// The terminals of those that have ended.
    LeftEnded(Vec<String>),
    /// The time to bring back a closed terminal is over.
    ClosedOver,
    Agent {
        sid: String,
        run: u64,
        output: Output,
    },
    CatalogProbe {
        agent: &'static str,
        output: Output,
    },
    ProbeOverdue(&'static str),
    Loaded {
        sid: String,
        transcript: Option<Transcript>,
    },
    FilesChanged,
    /// Something that was put away until later is due back.
    Later,
    /// Whether phones have to hear of a chat after all, see `attention.rs`.
    StillNews(String),
    LookAtPulls,
    LookAtIssues,
    /// What is open where schedules wait for an issue: which they are, and with what label.
    IssuesSeen {
        schedules: Vec<(String, String)>,
        issues: Vec<Value>,
    },
    /// A request for the address of a schedule, and who waits to hear what came of it.
    Hooked {
        secret: String,
        body: String,
        answer: tokio::sync::oneshot::Sender<(&'static str, Value)>,
    },
    LookAtPorts,
    /// How much memory blocks take.
    Costs(BTreeMap<String, crate::costs::Cost>),
    /// The agents that run in terminals, by terminal.
    AgentsIn(HashMap<String, crate::returns::Back>),
    /// By terminal.
    Ports(HashMap<String, Vec<u16>>),
    /// Terminals have these colors from now on.
    Look {
        dark: bool,
        look: Option<Box<tive_core::look::Look>>,
    },
    /// Programs in terminals call themselves something else.
    Titles,
    /// An agent was updated, or not.
    Updated {
        agent: &'static str,
        ended: Value,
    },
    /// One of several that did the same was kept.
    Kept(Box<compare::Kept>),
    /// How a pull request stands that a chat watches, and who asked GitHub.
    PullSeen {
        sid: String,
        pull: Value,
        me: String,
    },
    Scan,
    Scanned(Index),
    Attach {
        sid: String,
        id: u64,
        hello: Value,
        terminal: crate::attach::Terminal,
    },
    Terminal {
        sid: String,
        id: u64,
        message: Value,
    },
    Detached {
        sid: String,
        id: u64,
    },
    /// A copy of the project for a chat, and the prompt that waits for it.
    Copied {
        conn: u64,
        sid: String,
        prompt: Value,
        copy: Result<(PathBuf, Worktree), String>,
    },
    /// For every app.
    Tell(Value),
    /// A picture for a terminal was written down, or not.
    Pasted {
        conn: u64,
        command: Value,
        path: Result<String, String>,
    },
    /// The working tree when a turn started.
    TurnBegan {
        sid: String,
        /// Which turn that was, as another may have begun since.
        turn: u64,
        tree: Option<String>,
    },
    /// What is uncommitted where a chat works.
    WentBack {
        conn: u64,
        command: Value,
        files: Result<crate::git::WentBack, String>,
    },
    Limits {
        agent: &'static str,
        list: Vec<Value>,
    },
    Changed {
        sid: String,
        totals: Value,
    },
    /// The result of work done outside the hub.
    Reply {
        conn: u64,
        frame: Value,
    },
    Flush(String),
    BootSilent {
        sid: String,
        run: u64,
    },
    BootDead {
        sid: String,
        run: u64,
    },
    TurnOverdue {
        sid: String,
        run: u64,
        watch: u64,
        command: Value,
    },
    /// Get what was said in all chats ready to be searched.
    PrepareSearch,
    Heartbeat,
    ScheduleTick,
    Sweep,
    /// Look at what is followed, while someone follows it.
    EventsTick,
    /// Blocks may be different from what was last told.
    BoardTick,
}

struct Connection {
    sender: mpsc::UnboundedSender<Frame>,
    viewing: Option<String>,
    local: bool,
    /// The client asked for a page of the transcript, so it also understands
    /// attachments by reference.
    paged: bool,
    /// Agents may use the browser in it.
    has_browser: bool,
    /// What it said of itself.
    who: Option<clients::Who>,
    /// It is not one of ours, and may do less.
    guest: Option<crate::guests::Guest>,
    /// Which program is at the other end; none for devices, which have keys of their own.
    hands: Option<crate::hands::Hands>,
    /// An app with a window, and when that was in front last, as a number that goes up.
    app: u64,
    /// It can make pictures of views.
    draws: bool,
    /// The list of chats as it was last told, by id, if it takes what changed in that.
    listed: Option<rows::Listed>,
}

struct Process {
    agent: Agent,
    run: u64,
    /// It has printed something, so it is reading its input.
    ready: bool,
    /// It has answered the boot ping; commands go straight through.
    live: bool,
    /// It was told to do something, rather than only started ahead of time.
    engaged: bool,
    queued: Vec<Value>,
    /// Identifies the latest prompt waiting for its turn to start.
    turn_watch: u64,
    /// Command id -> (model before, model requested).
    model_changes: HashMap<String, (Value, Value)>,
    /// A pi that asks us before it does something (`pi-asks.ts`).
    asks: bool,
}

struct Terminal {
    id: u64,
    pid: Option<i64>,
    sender: crate::attach::Terminal,
}

impl Terminal {
    fn send(&self, message: Value) {
        self.sender.send(message).ok();
    }
}

struct Session {
    kind: &'static Kind,
    /// The agent's own name for this chat, for agents that choose one.
    native: Option<String>,
    /// It went from one agent to another, and is kept by us alone.
    moved: bool,
    access: Access,
    /// The account of its agent, if that is not the usual one.
    account: Option<String>,
    /// Tokens in the context, how many fit, and the cost so far.
    usage: Value,
    /// An earlier chat this one goes on from, told with the first prompt.
    carried: Option<String>,
    /// The chat it goes on from, until its agent has that in a chat of its own.
    fork: Option<translate::Fork>,
    /// What that chat was called.
    carried_from: Option<String>,
    /// The first message makes a copy of the project to work in.
    wants_copy: bool,
    /// The branch and project, if it works in a copy.
    worktree: Value,
    /// What its agent runs in the background, and the terminals that show it.
    tasks: HashMap<String, String>,
    /// The working tree when the current turn started.
    began: Option<String>,
    /// The turn whose beginning is being recorded. What the agent is told waits for that.
    recording: Option<u64>,
    /// Ends with the last work on the snapshots of this chat, see `in_order`.
    snapshots: Option<tokio::sync::oneshot::Receiver<()>>,
    /// The number of the prompt that this turn began with.
    began_at: usize,
    /// The last step back, until something is said again.
    undone: Option<back::Undone>,
    /// Files and lines that are not committed.
    changes: Value,
    /// Prompts for when the agent is done, oldest first.
    queue: Vec<Value>,
    /// The user stopped the agent, so what waits keeps waiting.
    queue_held: bool,
    /// The agent has to start again to take on a setting.
    outdated: bool,
    path: Option<PathBuf>,
    cwd: PathBuf,
    name: Option<String>,
    preview: Option<String>,
    origin: Value,
    mtime: i64,
    model: Value,
    thinking: Option<String>,
    /// Those its model has, once the agent has said so.
    thinking_levels: Option<Vec<Value>>,
    /// How much of the plan of its agent is used.
    limits: Vec<Value>,
    /// When it was told to do what it does now.
    since: i64,
    /// Where the user was when they last wrote, as far as the agent was told.
    place: String,
    /// A turn is pending or running.
    busy: bool,
    /// The agent has said the turn started, and not yet that it settled.
    turn_active: bool,
    /// Of the steps its agent has set itself: so many are done, and there are so many.
    steps: Option<(u64, u64)>,
    /// The user ended this turn, and knows that it is over.
    was_stopped: bool,
    turn_retried: bool,
    note: Option<String>,
    /// Why the last turn ended early, see `problems.rs`.
    problem: Value,
    dialog: Value,
    /// Its agent may act in the terminals and the browser of the user.
    may_use_tools: bool,
    /// What it asked `tive` for, until that is decided.
    tool_asks: Vec<(u64, Value)>,
    /// The same for other computers, which are more than this one.
    far: far::Far,
    /// What every client was last told this chat is doing.
    told: (bool, String),
    seq: u64,
    messages: Messages,
    /// `messages` reflects the file or a live agent.
    loaded: bool,
    loading: bool,
    /// What arrived while loading, replayed in order once done.
    waiting: Vec<Waiting>,
    process: Option<Process>,
    terminal: Option<Terminal>,
    viewers: BTreeSet<u64>,
    created: Instant,
    used: Instant,
    appends: Vec<(String, String, String)>,
    flushing: bool,
    /// Prompts the agent has not acknowledged, by command id.
    outstanding: HashMap<String, Value>,
    /// Choices made before there was a process to tell.
    pending_model: Option<String>,
    pending_thinking: Option<String>,
}

enum Waiting {
    Command { conn: u64, command: Value },
    Terminal { id: u64, message: Value },
    Attached(u64),
}

/// The first line, short enough for a list.
fn brief(text: &str) -> String {
    const MOST: usize = 90;
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    if line.chars().count() > MOST { line.chars().take(MOST - 1).chain(['…']).collect() } else { line.to_owned() }
}

impl Session {
    fn new(cwd: PathBuf) -> Self {
        Self {
            kind: &KINDS[0],
            native: None,
            moved: false,
            access: Access::default(),
            account: None,
            usage: Value::Null,
            carried: None,
            fork: None,
            carried_from: None,
            wants_copy: false,
            worktree: Value::Null,
            tasks: HashMap::new(),
            began: None,
            recording: None,
            snapshots: None,
            began_at: 0,
            undone: None,
            changes: Value::Null,
            queue: Vec::new(),
            queue_held: false,
            outdated: false,
            path: None,
            cwd,
            name: None,
            preview: None,
            origin: Value::Null,
            mtime: now_ms(),
            model: Value::Null,
            thinking: None,
            thinking_levels: None,
            limits: Vec::new(),
            since: 0,
            place: String::new(),
            busy: false,
            turn_active: false,
            was_stopped: false,
            steps: None,
            turn_retried: false,
            note: None,
            problem: Value::Null,
            dialog: Value::Null,
            may_use_tools: false,
            tool_asks: Vec::new(),
            far: far::Far::default(),
            told: (false, String::new()),
            seq: 0,
            messages: Messages::default(),
            loaded: false,
            loading: false,
            waiting: Vec::new(),
            process: None,
            terminal: None,
            viewers: BTreeSet::new(),
            created: Instant::now(),
            used: Instant::now(),
            appends: Vec::new(),
            flushing: false,
            outstanding: HashMap::new(),
            pending_model: None,
            pending_thinking: None,
        }
    }

    /// What it may do without asking.
    fn access(&self, sid: &str, marks: &Marks) -> Access {
        match self.speaks_pi() {
            true => marks.limits.get(sid).and_then(|name| Access::parse(name)).unwrap_or(Access::Full),
            false => self.access,
        }
    }

    /// Its file, which pi writes, is the truth about it.
    fn is_pi(&self) -> bool {
        self.speaks_pi() && !self.moved
    }

    fn speaks_pi(&self) -> bool {
        self.kind.protocol == Protocol::Pi
    }

    fn of(head: Head) -> Self {
        let mut session = Self::new(head.cwd);
        session.kind = translate::kind(&head.agent);
        session.native = head.native;
        session.moved = head.moved;
        session.name = head.name;
        session.preview = head.preview;
        session.mtime = head.mtime;
        session.model = head.model;
        session.thinking = head.thinking;
        session.access = head.access.as_deref().and_then(Access::parse).unwrap_or_default();
        session.origin = head.origin;
        session.account = head.account;
        session.usage = head.usage;
        session
    }

    /// What another bridge needs to go on with the turn, next to the agent's own.
    fn live(&mut self, folder: &Path, sid: &str) -> std::io::Result<Value> {
        let messages = self.messages.state(folder, sid)?;
        let process = self.process.as_ref().map(|process| {
            json!({"run": process.run, "ready": process.ready, "live": process.live, "engaged": process.engaged,
                "queued": process.queued, "asks": process.asks})
        });
        // Under another name than once, as a bridge from then would miss the settled messages.
        Ok(json!({"chat": self.head(), "path": self.path, "messages": messages, "process": process,
            "busy": self.busy, "turnActive": self.turn_active, "note": self.note, "problem": self.problem,
            "dialog": self.dialog, "mayUseTools": self.may_use_tools, "tasks": self.tasks, "began": self.began, "beganAt": self.began_at,
            "outstanding": self.outstanding, "changes": self.changes, "carried": self.carried,
            "fork": self.fork,
            "carriedFrom": self.carried_from, "queueHeld": self.queue_held}))
    }

    /// The other way round, without the process.
    fn revive(folder: &Path, sid: &str, live: &Value) -> Option<Self> {
        let head = live.get("chat").unwrap_or(&live["head"]);
        let mut session = Self::of(serde_json::from_value(head.clone()).ok()?);
        let text = |key: &str| string(live, key).map(str::to_owned);
        session.path = text("path").map(PathBuf::from);
        if !session.messages.restore(folder, sid, &live["messages"]) {
            return None;
        }
        session.loaded = true;
        session.busy = live["busy"] == true;
        session.turn_active = live["turnActive"] == true;
        session.note = text("note");
        session.problem = live["problem"].clone();
        session.dialog = live["dialog"].clone();
        // Whoever asked for a secret has left with the bridge before this one.
        if secrets::is_ours(&session.dialog) {
            session.dialog = Value::Null;
        }
        session.may_use_tools = live["mayUseTools"] == true;
        session.tasks = serde_json::from_value(live["tasks"].clone()).unwrap_or_default();
        session.began = text("began");
        session.began_at = live["beganAt"].as_u64().unwrap_or(0) as usize;
        session.outstanding = serde_json::from_value(live["outstanding"].clone()).unwrap_or_default();
        session.changes = live["changes"].clone();
        (session.carried, session.carried_from) = (text("carried"), text("carriedFrom"));
        session.fork = serde_json::from_value(live["fork"].clone()).unwrap_or_default();
        session.queue_held = live["queueHeld"] == true;
        Some(session)
    }

    fn head(&self) -> Head {
        Head {
            agent: self.kind.id.into(),
            native: self.native.clone(),
            moved: self.moved,
            cwd: self.cwd.clone(),
            name: self.name.clone(),
            preview: self.preview.clone(),
            mtime: self.mtime,
            model: self.model.clone(),
            thinking: self.thinking.clone(),
            access: Some(self.access.name().into()),
            origin: self.origin.clone(),
            account: self.account.clone(),
            usage: self.usage.clone(),
            is_listed_only: false,
        }
    }

    fn has_file(&self) -> bool {
        self.path.as_deref().is_some_and(Path::exists)
    }

    /// Whether the user has yet to say something about it, not the agent.
    fn asks(&self, what: &str) -> bool {
        self.dialog["id"] == what
    }

    fn is_draft(&self) -> bool {
        self.messages.all().is_empty() && !self.has_file()
    }

    /// Whether it waits for an answer, and what it is doing in a few words.
    fn doing(&self) -> (bool, String) {
        // Whether to trust its folder is only pressing once there is something to do.
        if self.asks(TRUST) {
            let waits = !self.queue.is_empty();
            return (waits, if waits { text_of(&self.dialog, "title").to_owned() } else { String::new() });
        }
        if self.dialog.is_object() {
            let asked = [text_of(&self.dialog, "message"), text_of(&self.dialog, "title")];
            return (true, brief(asked.into_iter().find(|t| !t.trim().is_empty()).unwrap_or_default()));
        }
        if !self.busy {
            return (false, String::new());
        }
        let activity = self.note.clone().or_else(|| self.messages.activity());
        let activity = activity.map_or_else(|| "Thinking".into(), |activity| brief(&activity));
        match self.steps {
            Some((done, all)) if all > 1 => (false, format!("{done}/{all} · {activity}")),
            _ => (false, activity),
        }
    }

    /// How the last turn ended, for a notification.
    fn outcome(&self) -> String {
        string(&self.problem, "title").map_or_else(|| self.messages.snippet(), str::to_owned)
    }

    fn asks_first(&self) -> bool {
        self.process.as_ref().is_some_and(|process| process.asks)
    }

    fn title(&self) -> Option<&str> {
        self.name.as_deref().or(self.preview.as_deref())
    }

    fn meta(&self, sid: &str, marks: &Marks) -> Value {
        json!({
            "sid": sid, "path": self.path, "cwd": self.cwd, "name": self.name, "preview": self.preview,
            "mtime": self.mtime, "model": self.model, "thinkingLevel": self.thinking,
            "thinkingLevels": self.thinking_levels, "busy": self.busy,
            "note": self.note, "problem": if self.busy { &Value::Null } else { &self.problem }, "dialog": self.dialog, "origin": self.origin,
            "live": self.process.is_some() || self.terminal.is_some(),
            "attached": self.terminal.is_some(),
            "agent": self.kind.id,
            "access": self.access(sid, marks).name(),
            "account": self.account,
            "usage": self.usage,
            "limits": self.limits,
            "undone": self.undone.as_ref().map(back::Undone::wire),
            "changes": self.changes,
            "queue": self.queue.iter().map(|prompt| {
                let files = prompt["attachments"].as_array().map_or(0, Vec::len);
                json!({"id": prompt["localId"], "text": prompt["text"], "attachments": files})
            }).collect::<Vec<_>>(),
            "worktree": self.worktree,
            "watchesPull": marks.watched.contains_key(sid),
            "carriedFrom": self.carried_from.as_ref().filter(|_| self.carried.is_some()),
        })
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Catalog {
    models: Vec<Value>,
    thinking_levels: Vec<Value>,
    commands: Vec<Value>,
    default_model: Value,
    /// Why it could not be asked, such as not being signed in.
    problem: Option<String>,
    /// What the user pays for, if it says so.
    plan: Option<String>,
    /// What it says it cannot do, in words.
    cannot: Vec<String>,
    asked: i64,
}

struct State {
    config: Arc<Config>,
    hub: Hub,
    instance: String,
    /// When the user last heard that the disk is full.
    told_full: Option<Instant>,
    lock: Lock,
    health: watch::Sender<Health>,
    sessions: HashMap<String, Session>,
    connections: HashMap<u64, Connection>,
    index: Index,
    scan: Scan,
    hidden: HashSet<String>,
    chats: Chats,
    /// By agent; pi's is always there.
    catalogs: HashMap<&'static str, Catalog>,
    /// Of chats that went back somewhere.
    versions: HashMap<String, back::Versions>,
    /// Agents that look at pictures for a chat whose model cannot: by the chat of
    /// the agent, who sent the prompt, and the prompt.
    looks: HashMap<String, (u64, Value)>,
    /// How much of the plans is used, of agents that are asked for it by a command.
    plans: HashMap<&'static str, (Instant, Vec<Value>)>,
    /// Installed agents, and where.
    programs: HashMap<&'static str, PathBuf>,
    /// How the last update of each agent went.
    updates: BTreeMap<&'static str, Value>,
    /// Processes that serve all chats of their agent.
    probe: Option<(&'static str, Agent)>,
    to_probe: Vec<&'static str>,
    schedules: Schedules,
    link: crate::held::Link,
    shells: crate::shells::Shells,
    /// The file that is looked at in an app, and its chosen lines, by project.
    looked_at: HashMap<PathBuf, Value>,
    pages: crate::pages::Pages,
    /// The tabs and blocks of every project, which every device follows.
    layouts: layouts::Layouts,
    board: board::Board,
    /// What was closed in each project, latest last.
    undo: undo::Undo,
    costs: costs::Costs,
    /// Blocks with nothing to see.
    quiets: quiet::Quiets,
    /// Heartbeats so far.
    beats: u64,
    prompts: prompts::Prompts,
    comments: comments::Comments,
    saved_tabs: saved::SavedTabs,
    /// What agents used of their plans, and what chats cost.
    used: usage::Usage,
    settings: settings::Settings,
    secrets: secrets::Secrets,
    attention: attention::Attention,
    accounts: accounts::Accounts,
    left: left::LeftRunning,
    triggers: triggers::Triggers,
    /// Pages of projects, for the browser.
    sites: crate::site::Sites,
    plugins: crate::plugins::Plugins,
    remote: Remote,
    speech: crate::speech::Speech,
    marks: Marks,
    worktrees: Worktrees,
    trust: crate::trust::Trust,
    /// What waits in every chat, as it is on disk.
    queues: HashMap<String, Vec<Value>>,
    unreached: unreached::Unreached,
    /// Since when nobody needs a bridge that was only started for someone.
    unneeded: Option<std::time::Instant>,
    runs: u64,
    /// When this bridge started, for `status`.
    started: Instant,
    /// Who follows what happens.
    events: events::Events,
    /// What was asked with a key, so that asking twice makes one.
    keys: api::Keys,
    /// It will be looked whether a chat is due that was put away.
    watches_later: bool,
    watches_pulls: bool,
    titles_wait: bool,
    looks_at_ports: bool,
}

/// Chats the user put somewhere.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Marks {
    /// Latest first.
    pinned: Vec<String>,
    archived: HashSet<String>,
    /// Their agents ended with the computer, in the middle of something.
    cut_off: HashSet<String>,
    /// Chats that were started from another, by their id.
    children: HashMap<String, blocks::Child>,
    /// The user does not let agents use a browser.
    no_browsing: bool,
    /// Chats, by the names their agents have for them, that a chat of ours left
    /// behind when it went back or to another agent. Agents still list them.
    left: HashSet<String>,
    /// What chats of pi may do, which has no limits of its own. Not in here: all.
    limits: HashMap<String, String>,
    /// Chats that said something while nobody was looking.
    unread: HashSet<String>,
    /// Chats that tell nothing, also when they need the user.
    muted: HashSet<String>,
    /// Chats put away until later, by when they come back.
    later: HashMap<String, kept::Later>,
    /// Chats that watch their pull request, and what their agents know of it.
    watched: HashMap<String, watching::Watch>,
}

/// Where the output of a task goes that has no file of its own.
fn task_file(state: &Path, sid: &str, task: &str) -> PathBuf {
    let name: String = task.chars().filter(char::is_ascii_alphanumeric).take(64).collect();
    state.join("tasks").join(format!("{sid}-{name}.log"))
}

fn cut_off() -> Value {
    json!({"title": "Cut off by a restart", "advice": "Its last step may be half done. Ask it to check and go on.",
        "interrupted": true})
}

#[derive(Clone, Copy, PartialEq)]
enum Scan {
    Idle,
    Scheduled,
    Running,
    /// Something changed while scanning.
    RunningStale,
}

// Questions of the bridge itself, by the id of their dialog, and what agrees.
const TRUST: &str = "tive-trust";
const TOOLS: &str = "tive-tools";
const YES_TRUST: &str = "Trust this folder";
const YES_TOOLS: &str = "Allow in this chat";

/// Runs a bridge until it is told to stop.
pub async fn run(config: Config) -> anyhow::Result<()> {
    anyhow::ensure!(!config.token.is_empty(), "a bridge without a token would let every website in");
    crate::config::private_folder(&config.state_dir)?;
    let config = Arc::new(config);
    let (sender, mut messages) = mpsc::unbounded_channel();
    let (printed, mut prints) = mpsc::unbounded_channel();
    let hub = Hub { messages: sender, printed };
    let instance = format!("{}-{}", std::process::id(), now_ms());
    let lock = Lock::acquire(&config, &instance);
    if lock.held {
        crate::cli::install(&config.state_dir);
        translate::install(&config.state_dir);
        crate::added::load(&config.state_dir);
        log!("single-instance lock acquired: {}", config.state_dir.join("bridge.lock").display());
    } else {
        log!("STANDBY: lock held by pid {}; serving /health only", lock.owner["pid"]);
    }
    let (health, health_reader) = watch::channel(Health::default());
    let hidden = std::fs::read(config.state_dir.join("hidden-sessions.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default();
    // One that only stands by must not take it from the bridge that works.
    let (link, held) = match lock.held {
        true => crate::held::connect(config.state_dir.clone(), hub.clone()).await,
        false => (crate::held::Link::none(), Vec::new()),
    };
    let settings = settings::Settings::load(config.state_dir.join("settings.json"));
    let mut state = State {
        remote: Remote::load(&config, hub.clone()),
        speech: crate::speech::Speech::load(&config.state_dir, hub.clone()),
        worktrees: Worktrees::load(&config.state_dir),
        trust: crate::trust::Trust::load(&config.state_dir),
        marks: std::fs::read(config.state_dir.join("marks.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default(),
        unneeded: None,
        unreached: unreached::Unreached::load(&config.state_dir),
        queues: std::fs::read(config.state_dir.join("queues.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default(),
        schedules: Schedules::load(config.schedules.clone()),
        shells: {
            let trusts = trusting(&config.state_dir);
            let (usual, returns) = (settings.terminals(), settings.returns());
            crate::shells::Shells::restore(link.clone(), &config.state_dir, &held, usual, returns, trusts)
        },
        looked_at: HashMap::new(),
        layouts: layouts::Layouts::load(&config.state_dir),
        undo: undo::Undo::default(),
        costs: costs::Costs::default(),
        quiets: quiet::Quiets::default(),
        beats: 0,
        board: board::Board::load(config.state_dir.join("blocks.json")),
        prompts: prompts::Prompts::load(config.state_dir.join("prompts.json")),
        comments: comments::Comments::load(config.state_dir.join("comments.json")),
        saved_tabs: saved::SavedTabs::load(config.state_dir.join("saved-tabs.json")),
        used: usage::Usage::load(config.state_dir.join("usage.json")),
        settings,
        secrets: secrets::Secrets::default(),
        attention: attention::Attention::default(),
        accounts: accounts::Accounts::load(&config.state_dir),
        left: left::LeftRunning::load(config.state_dir.join("left.json")),
        triggers: triggers::Triggers::load(config.state_dir.join("triggers.json")),
        pages: crate::pages::Pages::new(&config.state_dir, hub.clone()),
        sites: crate::site::Sites::load(&config.state_dir),
        plugins: crate::plugins::Plugins::load(&config.state_dir, hub.clone()),
        link,
        config: config.clone(),
        hub: hub.clone(),
        instance,
        told_full: None,
        lock,
        health,
        sessions: HashMap::new(),
        connections: HashMap::new(),
        index: Index::new(),
        scan: Scan::Idle,
        hidden,
        chats: Chats::load(config.state_dir.join("chats")),
        catalogs: load_catalogs(&config),
        plans: HashMap::new(),
        looks: HashMap::new(),
        versions: back::load(&config.state_dir),
        updates: BTreeMap::new(),
        programs: kinds().into_iter().filter_map(|kind| Some((kind.id, program(&config, kind)?))).collect(),
        probe: None,
        to_probe: Vec::new(),
        runs: 0,
        started: Instant::now(),
        events: events::Events::default(),
        keys: api::Keys::default(),
        watches_later: false,
        watches_pulls: false,
        titles_wait: false,
        looks_at_ports: false,
    };
    state.watch_later();
    state.watch_pulls();
    state.watch_left();
    if state.lock.held {
        state.go_on(held);
    }
    state.publish_health();
    // Before anything with side effects, so a taken port fails cleanly.
    if let Err(error) = connection::listen(config.clone(), hub.clone(), health_reader).await {
        state.lock.release();
        anyhow::bail!("port {}: {error}", config.port);
    }
    if state.lock.held
        && let Err(error) = crate::attach::listen(&config, hub.clone())
    {
        log!("live attachment socket error: {error}");
    }
    state.probe_catalogs(false);
    let _watcher = watch_files(&config.sessions_dir, hub.clone());
    hub.send(Msg::Scan);
    hub.after(PREPARE_SEARCH, Msg::PrepareSearch);
    for (every, message) in
        [(HEARTBEAT, (|| Msg::Heartbeat) as fn() -> Msg), (SCHEDULE_TICK, || Msg::ScheduleTick), (SWEEP, || Msg::Sweep)]
    {
        let hub = hub.clone();
        tokio::spawn(async move {
            let mut ticks = tokio::time::interval(every);
            loop {
                ticks.tick().await;
                hub.send(message());
            }
        });
    }
    let stop = stop_signal();
    tokio::pin!(stop);
    loop {
        let message = tokio::select! {
            biased;
            () = &mut stop => break,
            Some(message) = messages.recv() => message,
            Some(message) = prints.recv() => message,
        };
        if state.handle(message).is_break() {
            break;
        }
    }
    // Agents and terminals go on in the holder. But if this is the computer
    // going off, what they said until now is all there will be.
    let busy = state.sessions.values().filter(|session| session.busy);
    busy.filter_map(|session| session.process.as_ref()).for_each(|process| process.agent.mark());
    let last = tokio::time::Instant::now() + Duration::from_millis(200);
    let mut next = async || tokio::select! { message = messages.recv() => message, message = prints.recv() => message };
    while let Ok(Some(message)) = tokio::time::timeout_at(last, next()).await {
        if state.handle(message).is_break() {
            break;
        }
    }
    state.shells.save_output(true);
    state.plugins.write_views();
    state.link.leave();
    tokio::time::sleep(Duration::from_millis(100)).await;
    state.lock.release();
    if state.lock.held {
        std::fs::remove_file(&config.live_socket).ok();
    }
    Ok(())
}

/// What the user said, as all apps show it.
fn shown(id: &str, command: &Value) -> ChatMessage {
    let mut prompt = ChatMessage::new(id, Role::User);
    text_of(command, "text").trim().clone_into(&mut prompt.text);
    let files = command["attachments"].as_array().into_iter().flatten().filter(|file| file["data"].is_string());
    let files = files.filter_map(|file| {
        let is_text = file["isText"] == true;
        let name = string(file, "name").unwrap_or(if is_text { "file" } else { "image" });
        inline(file, name, text_of(file, "mimeType"), is_text)
    });
    prompt.attachments = files.collect();
    for (ix, attachment) in prompt.attachments.iter_mut().enumerate() {
        attachment.blob = format!("{id}/{ix}");
    }
    prompt
}

/// Which folders are trusted, before there is a state that knows it.
fn trusting(state: &Path) -> impl Fn(&Path) -> bool + use<> {
    let (trust, copies) = (crate::trust::Trust::load(state), Worktrees::load(state));
    move |folder| trust.has(copies.get(folder).map_or(folder, |tree| &tree.project))
}

async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    tokio::signal::ctrl_c().await.ok();
}

fn watch_files(root: &Path, hub: Hub) -> Option<notify::RecommendedWatcher> {
    std::fs::create_dir_all(root).ok();
    let changed = move |event: notify::Result<notify::Event>| {
        if event.is_ok_and(|e| !e.kind.is_access()) {
            hub.send(Msg::FilesChanged);
        }
    };
    let mut watcher = notify::recommended_watcher(changed).ok()?;
    if let Err(error) = watcher.watch(root, notify::RecursiveMode::Recursive) {
        log!("cannot watch {}: {error}", root.display());
    }
    Some(watcher)
}

fn text_of<'a>(command: &'a Value, key: &str) -> &'a str {
    string(command, key).unwrap_or_default()
}

fn owned(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}

fn frame(value: &Value) -> Frame {
    value.to_string().into()
}

impl State {
    fn handle(&mut self, message: Msg) -> std::ops::ControlFlow<()> {
        if !matches!(message, Msg::Heartbeat | Msg::ScheduleTick | Msg::Sweep | Msg::EventsTick | Msg::BoardTick) {
            self.board_later();
        }
        match message {
            Msg::Connected { id, sender, local } => {
                self.connections.insert(
                    id,
                    Connection {
                        sender,
                        viewing: None,
                        local,
                        paged: false,
                        has_browser: false,
                        who: None,
                        guest: None,
                        hands: None,
                        app: 0,
                        draws: false,
                        listed: None,
                    },
                );
                self.send(id, &self.hello());
                self.send(id, &self.layouts.wire());
                self.send(id, &self.prompts.wire());
                self.send(id, &self.settings.wire());
                self.send(id, &self.used.wire());
                self.send(id, &self.accounts.wire());
                self.send(id, &self.saved_tabs.wire());
                self.send(id, &self.updates_wire());
                self.send(id, &json!({"type": "schedules", "schedules": self.schedules.wire(self.config.port)}));
                self.send(id, &self.pages.wire());
                self.send(id, &self.plugins.wire());
                self.send(id, &self.plugins.views());
                self.send(id, &self.session_list());
            }
            Msg::Guest { conn, guest } => {
                if let Some(connection) = self.connections.get_mut(&conn) {
                    connection.guest = Some(guest);
                }
                self.clients_changed();
            }
            Msg::IsOfAProject(path, answer) => drop(answer.send(self.is_of_a_project(&path))),
            Msg::Command { conn, command } if self.is_refused(conn, &command) => {}
            Msg::Hands { conn, hands } => {
                if let Some(connection) = self.connections.get_mut(&conn) {
                    connection.hands = Some(hands);
                }
            }
            Msg::Command { conn, mut command } => {
                if !self.is_not_for(conn, &mut command) {
                    self.command(conn, command, false);
                }
            }
            Msg::Disconnected { conn } => {
                self.set_viewing(conn, None);
                let was_known =
                    self.connections.remove(&conn).is_some_and(|one| one.who.is_some() || one.guest.is_some());
                if was_known {
                    self.clients_changed();
                }
                let frames = self.shells.disconnected(conn);
                self.send_sizes(frames);
                self.pages.disconnected(conn);
                self.plugins.disconnected(conn);
                self.events.forget(conn);
                self.board.forget(conn);
                self.quiets.disconnected(conn);
                self.keys.forget(conn);
                self.secrets_left(conn);
                self.attention_left(conn);
            }
            Msg::Held(Some(frame)) => self.held(&frame),
            Msg::Holding(link, held) => {
                self.shells = crate::shells::Shells::restore(
                    link.clone(),
                    &self.config.state_dir,
                    &held,
                    self.settings.terminals(),
                    self.settings.returns(),
                    trusting(&self.config.state_dir),
                );
                self.link = link;
                self.go_on(held);
                self.terminals_changed();
            }
            Msg::Held(None) => self.holder_lost(),
            Msg::ClosedOver => self.shells.end_closed(),
            Msg::LeftRunning { sid, found } => self.left_running(&sid, found),
            Msg::LookAtLeft => self.look_at_left(),
            Msg::LeftEnded(gone) => self.left_ended(&gone),
            Msg::FollowedEnded(id, how) => {
                let frames = self.shells.finish(&id, &how);
                self.send_all(frames);
                self.terminals_changed();
            }
            Msg::Agent { sid, run, output } => {
                let current = self.sessions.get(&sid).and_then(|s| s.process.as_ref()).is_some_and(|p| p.run == run);
                match output {
                    _ if !current => {}
                    Output::Event(event) => {
                        self.first_output(&sid);
                        self.agent_event(&sid, event);
                    }
                    Output::Exited(status, complaint) => self.process_exited(&sid, &status, &complaint),
                    Output::Mark(mark) => self.mark(&sid, &mark),
                }
            }
            Msg::CatalogProbe { agent, .. } if self.probe.as_ref().is_none_or(|(id, _)| *id != agent) => {}
            Msg::CatalogProbe { agent, output } => {
                let finished = match output {
                    Output::Event(event) if event["type"] == "chats" => {
                        self.found_chats(agent, event["chats"].as_array().cloned().unwrap_or_default());
                        true
                    }
                    Output::Event(event) => {
                        self.absorb_catalog(agent, &event);
                        let catalog = self.catalogs.entry(agent).or_default();
                        if event["type"] == "agent_failed" {
                            catalog.problem = string(&event, "error").map(str::to_owned);
                        }
                        if event["type"] == "can" {
                            catalog.cannot = cannot(&event);
                        }
                        if event["type"] == "limits" {
                            catalog.plan = string(&event, "plan").map(str::to_owned).or(catalog.plan.take());
                        }
                        let state = &event["data"]["model"];
                        if let Some(model) = model_choice(state, agent).filter(|_| event["command"] == "get_state") {
                            catalog.default_model = model;
                            catalog.problem = None;
                        }
                        let answered = event["command"] == "get_state";
                        if let Some((_, process)) = self.probe.as_ref().filter(|_| answered && agent != "pi") {
                            process.write(&json!({"type": "list_chats"}));
                        }
                        event["type"] == "agent_failed" || (agent == "pi" && answered && !catalog.models.is_empty())
                    }
                    Output::Exited(..) => true,
                    Output::Mark(_) => false,
                };
                if finished {
                    self.probed(agent);
                }
            }
            Msg::ProbeOverdue(agent) => {
                if self.probe.as_ref().is_some_and(|(id, _)| *id == agent) {
                    self.probed(agent);
                }
            }
            Msg::Later => self.later_due(),
            Msg::LookAtPulls => self.look_at_pulls(),
            Msg::LookAtPorts => {
                let hub = self.hub.clone();
                tokio::task::spawn_blocking(move || hub.send(Msg::Ports(crate::servers::by_terminal())));
            }
            Msg::Ports(found) => {
                self.looks_at_ports = false;
                if self.shells.set_ports(found) {
                    self.broadcast(&self.shells.wire());
                }
                // Until all are gone, as a server can end without its terminal.
                if self.shells.has_ports() {
                    self.looks_at_ports = true;
                    self.hub.after(Duration::from_secs(10), Msg::LookAtPorts);
                }
            }
            Msg::Look { dark, look } => self.use_look(dark, look.map(|look| *look)),
            Msg::Titles => {
                self.titles_wait = false;
                self.shells.take_titles();
                self.broadcast(&self.shells.wire());
            }
            Msg::Updated { agent, ended } => self.updated(agent, ended),
            Msg::Kept(kept) => self.kept(*kept),
            Msg::MovedHere(taken) => self.moved_here(*taken),
            Msg::PullSeen { sid, pull, me } => self.pull_seen(&sid, &pull, &me),
            Msg::Loaded { sid, transcript } => self.loaded(&sid, transcript),
            Msg::FilesChanged => self.schedule_scan(),
            Msg::Scan => {
                self.scan = Scan::Running;
                let (hub, root) = (self.hub.clone(), self.config.sessions_dir.clone());
                let known = std::mem::take(&mut self.index);
                // Lookups keep working from the old index meanwhile.
                self.index = known.clone();
                tokio::task::spawn_blocking(move || hub.send(Msg::Scanned(disk::scan(&root, &known))));
            }
            Msg::Scanned(index) => {
                self.index = index;
                self.trust_what_is_known();
                let stale = self.scan == Scan::RunningStale;
                self.scan = Scan::Idle;
                self.broadcast_list();
                if stale {
                    self.schedule_scan();
                }
            }
            Msg::Attach { sid, id, hello, terminal } => self.attach(sid, id, &hello, terminal),
            Msg::Terminal { sid, id, message } => self.terminal_message(&sid, id, message),
            Msg::Detached { sid, id } => self.detached(&sid, id),
            Msg::Devices => {
                let devices = self.remote.wire();
                for id in self.connections.iter().filter(|(_, c)| c.local).map(|(id, _)| *id) {
                    self.send(id, &devices);
                }
            }
            Msg::Reply { conn, frame } => self.send(conn, &frame),
            Msg::Tell(frame) => self.broadcast(&frame),
            Msg::Pasted { conn, command, path } => match path {
                Ok(path) => {
                    // Programs take a pasted path to a picture for the picture.
                    let path = if path.contains(' ') { format!("\"{path}\"") } else { path };
                    let text = if command["marked"] == true { format!("\x1b[200~{path}\x1b[201~") } else { path + " " };
                    self.shells.write(text_of(&command, "terminal"), text.as_bytes());
                }
                Err(why) => {
                    let error = format!("Could not paste the picture: {why}");
                    self.send(conn, &json!({"type": "error", "id": command["id"], "error": error}));
                }
            },
            Msg::Copied { conn, sid, prompt, copy } => {
                let copy = copy.and_then(|(folder, tree)| self.worktrees.add(folder.clone(), tree).map(|()| folder));
                let Some(session) = self.sessions.get_mut(&sid) else { return std::ops::ControlFlow::Continue(()) };
                session.note = None;
                session.busy = false;
                match copy {
                    Ok(folder) => {
                        session.cwd = folder;
                        // It was started in the project.
                        self.kill(&sid);
                    }
                    // One of several that do the same would get in the way of the user and the others.
                    Err(error) if self.marks.children.get(&sid).is_some_and(|child| child.group.is_some()) => {
                        self.not_compared(&sid, &error);
                        return std::ops::ControlFlow::Continue(());
                    }
                    Err(error) => self.toast(&sid, &format!("Working in the project itself: {error}")),
                }
                self.client_prompt(conn, &sid, &prompt);
            }
            Msg::TurnBegan { sid, turn, tree } => self.turn_recorded(&sid, turn, tree),
            Msg::WentBack { conn, command, files } => self.files_went_back(conn, command, files),
            Msg::Limits { agent, list } => {
                self.plans.insert(agent, (Instant::now(), list.clone()));
                self.limits_said(agent, translate::kind(agent).name, &list);
                let chats = self.sessions.iter_mut().filter(|(_, session)| session.kind.id == agent);
                let chats: Vec<_> = chats.map(|(sid, session)| (sid.clone(), session.limits = list.clone())).collect();
                chats.iter().for_each(|(sid, ())| self.emit_meta(sid));
            }
            Msg::Changed { sid, totals } => {
                if let Some(session) = self.sessions.get_mut(&sid).filter(|s| s.changes != totals) {
                    session.changes = totals;
                    self.emit_meta(&sid);
                    // The chat that started it says how much it changed.
                    if self.marks.children.contains_key(&sid) {
                        self.broadcast_status(&sid, false);
                    }
                }
            }
            Msg::Flush(sid) => self.flush(&sid),
            Msg::BootSilent { sid, run } => {
                if self.process(&sid, run).is_some_and(|p| !p.ready) {
                    log!("pi {}: silent boot, pinging anyway", short(&sid));
                    self.first_output(&sid);
                }
            }
            Msg::BootDead { sid, run } => {
                if self.process(&sid, run).is_some_and(|p| !p.live) {
                    log!("pi {}: boot ping unanswered, killing", short(&sid));
                    self.process_exited(&sid, "unresponsive", "");
                }
            }
            Msg::TurnOverdue { sid, run, watch, command } => self.turn_overdue(&sid, run, watch, command),
            Msg::Heartbeat if self.is_done() => {
                log!("nobody has needed it for a while, so it ends until somebody does");
                return std::ops::ControlFlow::Break(());
            }
            Msg::Heartbeat => {
                if self.lock.beat() {
                    log!("single-instance lock acquired (promoted from standby)");
                    crate::attach::listen(&self.config, self.hub.clone()).ok();
                    let (hub, state) = (self.hub.clone(), self.config.state_dir.clone());
                    tokio::spawn(async move {
                        let (link, held) = crate::held::connect(state, hub.clone()).await;
                        hub.send(Msg::Holding(link, held));
                    });
                }
                self.publish_health();
                self.show_secret_asks();
                self.tell_if_full();
                if self.lock.held {
                    self.keep_for_return();
                }
            }
            Msg::Costs(all) => self.costs_known(all),
            Msg::AgentsIn(found) => {
                if self.shells.set_agents(found) {
                    self.terminals_changed();
                }
            }
            Msg::ScheduleTick => {
                if self.lock.held {
                    for id in self.schedules.take_due() {
                        self.run_schedule(&id, Reason::Due, None);
                    }
                    self.watch_triggers();
                }
            }
            Msg::PrepareSearch => {
                let (folder, sources) = (self.config.state_dir.join("search"), self.sources());
                tokio::task::spawn_blocking(move || search::refresh(&folder, &sources));
            }
            Msg::Sweep => {
                self.sweep();
                self.board_sweep();
                self.shells.save_output(true);
                self.shells.rest(REST);
                if self.settings.most_memory() > 0. {
                    self.look_at_costs();
                }
            }
            Msg::LookAtIssues => self.look_at_issues(),
            Msg::IssuesSeen { schedules, issues } => self.issues_seen(schedules, &issues),
            Msg::Hooked { secret, body, answer } => drop(answer.send(self.hooked(&secret, &body))),
            Msg::StillNews(sid) => self.still_news(&sid),
            Msg::EventsTick => self.events_poll(),
            Msg::BoardTick => self.board_poll(),
        }
        std::ops::ControlFlow::Continue(())
    }

    fn publish_health(&self) {
        self.health.send_replace(Health {
            held: self.lock.held,
            owner: self.lock.owner.clone(),
            processes: self.process_count(),
            instance: self.instance.clone(),
        });
    }

    // --- frames ---

    fn send(&self, conn: u64, value: &Value) {
        self.keys.note(conn, value);
        // Every failure says what kind it is, for `tive` and for the apps.
        let coded = api::with_code(value);
        if let Some(connection) = self.connections.get(&conn) {
            connection.sender.send(frame(&coded)).ok();
        }
    }

    /// The same, and those about sizes say whose it is.
    fn send_sizes(&self, frames: crate::shells::Outgoing) {
        for (conn, mut frame) in frames {
            if frame["type"] == "terminal_size" {
                let holder = self.shells.holder_of(text_of(&frame, "terminal")).filter(|holder| *holder != conn);
                frame["by"] = json!(holder.and_then(|holder| self.name_of_client(holder)));
            }
            self.send(conn, &frame);
        }
    }

    fn send_all(&self, frames: crate::shells::Outgoing) {
        frames.iter().for_each(|(conn, frame)| self.send(*conn, frame));
    }

    fn broadcast(&self, value: &Value) {
        let frame = frame(value);
        for connection in self.connections.values() {
            connection.sender.send(frame.clone()).ok();
        }
    }

    fn send_viewers(&self, sid: &str, value: &Value) {
        let Some(session) = self.sessions.get(sid).filter(|s| !s.viewers.is_empty()) else { return };
        let frame = frame(value);
        for connection in session.viewers.iter().filter_map(|id| self.connections.get(id)) {
            connection.sender.send(frame.clone()).ok();
        }
    }

    fn hello(&self) -> Value {
        let mut hello = self.catalog_frame();
        hello["type"] = "hello".into();
        hello["instanceId"] = self.instance.clone().into();
        hello["defaultCwd"] = json!(self.config.cwd);
        hello["protocol"] = 2.into();
        hello["paging"] = true.into();
        hello["can"] = tive_proto::features::names().collect();
        hello["version"] = env!("CARGO_PKG_VERSION").into();
        hello["name"] = crate::config::hostname().into();
        // It lets in other keys of a computer that was let in.
        hello["also"] = true.into();
        hello["home"] = json!(std::env::home_dir());
        hello
    }

    /// pi's catalog at the top, where older clients look, and everyone's in
    /// `agents`.
    fn catalog_frame(&self) -> Value {
        let empty = Catalog::default();
        let of = |id: &str| self.catalogs.get(id).unwrap_or(&empty);
        let agents = kinds().into_iter().filter(|kind| self.programs.contains_key(kind.id)).map(|kind| {
            let c = of(kind.id);
            json!({"id": kind.id, "name": kind.name, "models": c.models, "thinkingLevels": c.thinking_levels,
                "commands": c.commands, "defaultModel": c.default_model, "problem": c.problem, "login": kind.login,
                "cannot": c.cannot, "added": crate::added::is_added(kind.id)})
        });
        let agents: Vec<_> = agents.collect();
        let missing = kinds().into_iter().filter(|kind| !self.programs.contains_key(kind.id));
        let missing: Vec<_> = missing.map(|kind| json!({"id": kind.id, "name": kind.name})).collect();
        let pi = of("pi");
        json!({"type": "models", "models": pi.models, "thinkingLevels": pi.thinking_levels,
            "commands": pi.commands, "defaultModel": pi.default_model, "agents": agents, "missing": missing})
    }

    fn session_list(&self) -> Value {
        let is_ours = |sid: &String| self.hidden.contains(sid) || self.chats.get(sid).is_some();
        let mut files: Vec<_> = self.index.iter().filter(|(sid, _)| !is_ours(sid)).collect();
        files.sort_by_key(|(_, info)| std::cmp::Reverse(info.mtime));
        files.truncate(MAX_LISTED);
        let mut rows: Vec<(i64, Value)> = files
            .into_iter()
            .map(|(sid, info)| {
                let live = self.sessions.get(sid);
                let mtime = info.mtime.max(live.map_or(0, |s| s.mtime));
                let (blocked, activity) = live.map(Session::doing).unwrap_or_default();
                let row = json!({
                    "blocked": blocked, "activity": activity,
                    "sid": sid, "path": info.path, "mtime": mtime,
                    "name": live.and_then(|s| s.name.as_ref()).or(info.name.as_ref()),
                    "preview": live.and_then(|s| s.preview.as_ref()).or(info.preview.as_ref()),
                    "cwd": info.cwd.clone().map(PathBuf::from).or_else(|| live.map(|s| s.cwd.clone())),
                    "busy": live.is_some_and(|s| s.busy),
                    "origin": live.map_or(&Value::Null, |s| &s.origin),
                    "agent": "pi",
                });
                (mtime, row)
            })
            .collect();
        let others = self.chats.iter().filter(|(sid, _)| !self.hidden.contains(*sid));
        rows.extend(others.map(|(sid, head)| {
            let live = self.sessions.get(sid);
            let (blocked, activity) = live.map(Session::doing).unwrap_or_default();
            let mtime = head.mtime.max(live.map_or(0, |s| s.mtime));
            let row = json!({
                "blocked": blocked, "activity": activity, "sid": sid, "mtime": mtime, "agent": head.agent,
                "path": self.chats.path(sid),
                "name": live.map_or(&head.name, |s| &s.name),
                "preview": live.map_or(&head.preview, |s| &s.preview),
                "cwd": live.map_or(&head.cwd, |s| &s.cwd),
                "busy": live.is_some_and(|s| s.busy),
                "origin": head.origin,
            });
            (mtime, row)
        }));
        // New chats the agent has not written a file for yet, or only just now: the look at the
        // folder is a moment behind, and a chat must not be gone from the lists meanwhile.
        let drafts = self.sessions.iter().filter(|(sid, s)| {
            !self.index.contains_key(*sid)
                && self.chats.get(sid).is_none()
                && !self.hidden.contains(*sid)
                && (!s.has_file() || !s.messages.all().is_empty())
        });
        rows.extend(drafts.map(|(sid, s)| {
            let (blocked, activity) = s.doing();
            let row = json!({
                "blocked": blocked, "activity": activity,
                "sid": sid, "path": null, "name": s.name, "preview": s.preview, "mtime": s.mtime,
                "cwd": s.cwd, "busy": s.busy, "origin": s.origin, "draft": !s.has_file(), "agent": s.kind.id,
            });
            (s.mtime, row)
        }));
        rows.sort_by_key(|(mtime, _)| std::cmp::Reverse(*mtime));
        rows.truncate(MAX_LISTED);
        for (_, row) in &mut rows {
            let sid = text_of(row, "sid").to_owned();
            row["pinned"] = self.marks.pinned.contains(&sid).into();
            // What it asks, so that a phone can offer the answers.
            if let Some(session) = self.sessions.get(&sid).filter(|session| session.dialog.is_object()) {
                row["dialog"] = session.dialog.clone();
            }
            // Since when it works, what came of it, and how much it changed.
            if let Some(session) = self.sessions.get(&sid) {
                row["since"] = session.since.into();
                row["changes"] = session.changes.clone();
                if !session.busy && !session.messages.all().is_empty() {
                    row["failed"] = session.problem.is_object().into();
                    row["outcome"] = brief(&session.outcome()).into();
                }
            }
            row["archived"] = self.marks.archived.contains(&sid).into();
            if let (Some(row), kept) = (row.as_object_mut(), self.marks.kept_of(&sid)) {
                row.extend(kept.as_object().cloned().unwrap_or_default());
            }
            if let Some(parent) = self.marks.parent(&sid) {
                row["by"] = parent.into();
                self.about_child(&sid, row);
            }
            if let Some(tree) = string(row, "cwd").and_then(|cwd| self.worktrees.get(Path::new(cwd))) {
                row["project"] = json!(tree.project);
                row["worktree"] = tree.branch.clone().into();
            }
        }
        json!({"type": "sessions", "sessions": rows.into_iter().map(|(_, row)| row).collect::<Vec<_>>()})
    }

    /// The whole transcript, or its last `limit` messages.
    fn snapshot(&mut self, sid: &str, limit: Option<usize>) -> Value {
        self.flush(sid);
        self.note_worktree(sid);
        let Some(session) = self.sessions.get(sid) else { return Value::Null };
        let all = session.messages.all();
        let start = limit.map_or(0, |limit| all.len().saturating_sub(limit));
        let mut snapshot = json!({"type": "session", "sid": sid, "seq": session.seq, "meta": with_versions(session.meta(sid, &self.marks), self.versions.get(sid), session)});
        if limit.is_some() {
            snapshot["start"] = start.into();
            snapshot["total"] = all.len().into();
            snapshot["messages"] = all[start..].iter().map(light).collect();
        } else {
            snapshot["messages"] = inline_images(all, session.path.as_deref());
        }
        snapshot
    }

    fn emit(&mut self, sid: &str, op: Op) {
        match op {
            Op::Append { id, text, thinking } => {
                let Some(session) = self.sessions.get_mut(sid) else { return };
                match session.appends.iter_mut().find(|(at, ..)| *at == id) {
                    Some((_, t, k)) => {
                        t.push_str(&text);
                        k.push_str(&thinking);
                    }
                    None => session.appends.push((id, text, thinking)),
                }
                if !std::mem::replace(&mut session.flushing, true) {
                    self.hub.after(APPEND_FLUSH, Msg::Flush(sid.to_owned()));
                }
            }
            Op::Toast(text) => self.toast(sid, &text),
            Op::Remove(id) => self.sequenced(sid, json!({"type": "d", "id": id})),
            Op::Upsert(id) => {
                let message = self.sessions.get(sid).and_then(|s| s.messages.get(&id)).map(light);
                if let Some(message) = message {
                    self.sequenced(sid, json!({"type": "m", "msg": message}));
                }
            }
        }
    }

    /// The project a command is about: that of the chat, or the innermost one that
    /// holds the folder `cwd`, or that folder.
    fn project_of(&mut self, sid: &str, command: &Value) -> Option<PathBuf> {
        if !sid.is_empty() && self.ensure_session(sid) {
            return self.sessions.get(sid).map(|session| session.cwd.clone());
        }
        let cwd = crate::config::real(Path::new(string(command, "cwd")?)).ok().filter(|cwd| cwd.is_dir())?;
        let known: BTreeSet<_> =
            self.sessions.values().map(|session| &*session.cwd).chain(self.shells.folders()).collect();
        // Also those that nothing was opened in since the bridge started.
        let known: BTreeSet<_> = known.into_iter().chain(self.layouts.folders()).collect();
        // One may be known by a link that leads there, and is called that everywhere.
        let holding = known.into_iter().filter(|folder| {
            cwd.starts_with(folder) || crate::config::real(folder).is_ok_and(|real| cwd.starts_with(real))
        });
        // If it is known by both names, the one that chats have is that of the project.
        let has_chat = |folder: &Path| {
            self.sessions.values().any(|session| session.cwd == folder)
                || self.layouts.folders().any(|one| one == folder)
        };
        let depth = |folder: &Path| crate::config::real(folder).map_or(0, |real| real.components().count());
        let innermost = holding.max_by_key(|folder| (depth(folder), has_chat(folder))).map(Path::to_owned);
        Some(innermost.unwrap_or(cwd))
    }

    /// The folder a layout belongs to: one that an app names, or that of whoever asks.
    fn layout_folder(&mut self, sid: &str, command: &Value) -> Option<String> {
        let named = string(command, "folder").filter(|_| sid.is_empty()).map(PathBuf::from);
        let folder = named.or_else(|| self.project_of(sid, command))?;
        Some(folder.to_string_lossy().into_owned())
    }

    /// Reads and writes the layout of a project, and tells every device.
    fn layout_command(&mut self, conn: u64, sid: &str, command: &Value) {
        let kind = text_of(command, "type");
        let id = command["id"].clone();
        let error = |message: &str| {
            json!({"type": "error", "cmd": kind, "id": id, "sid": command["sid"],
                "localId": command["localId"], "message": message})
        };
        let Some(folder) = self.layout_folder(sid, command) else {
            return self.send(conn, &error("no such project"));
        };
        match kind {
            "tab_to" => match self.tab_to(&folder, command) {
                Ok(()) => self.send(conn, &json!({"type": "tab_moved", "id": id})),
                Err(why) => self.send(conn, &error(&why)),
            },
            "layout" => {
                let mut frame = layouts::Layouts::frame(&folder, &self.layouts.get(&folder));
                frame["id"] = id.clone();
                self.send(conn, &frame);
            }
            "layout_op" => {
                let before = self.layouts.get(&folder).layout;
                match self.meant_blocks(&folder, command).and_then(|command| self.layouts.change(&folder, &command)) {
                    Ok(kept) => {
                        self.layout_changed(&folder, before, &kept.layout);
                        let mut frame = layouts::Layouts::frame(&folder, &kept);
                        frame["id"] = id.clone();
                        // Every window goes to where something was put for the user.
                        frame["looks"] = layouts::is_to_be_seen(text_of(command, "op")).into();
                        frame["names"] = self.block_names(&folder);
                        frame["blocks"] =
                            layouts::summary(&kept.layout, tive_core::layout::Rect::new(0., 0., 1200., 800.));
                        self.broadcast(&frame);
                    }
                    Err(why) => self.send(conn, &error(&why)),
                }
            }
            _ => {
                let rev = command["rev"].as_u64().unwrap_or(0);
                let layout = serde_json::from_value::<tive_core::layout::Layout>(command["layout"].clone())
                    .unwrap_or_default()
                    .mended(|_| true);
                let before = self.layouts.get(&folder).layout;
                let kept = self.layouts.set(&folder, rev, layout);
                self.layout_changed(&folder, before, &kept.layout);
                let mut frame = layouts::Layouts::frame(&folder, &kept);
                frame["id"] = id.clone();
                self.broadcast(&frame);
            }
        }
    }

    fn toast(&self, sid: &str, text: &str) {
        self.send_viewers(sid, &json!({"type": "toast", "sid": sid, "text": text}));
    }

    /// Sends a change clients must see in order. A client that notices a gap in
    /// `seq` opens the chat again.
    fn sequenced(&mut self, sid: &str, mut change: Value) {
        self.flush(sid);
        let Some(session) = self.sessions.get_mut(sid) else { return };
        session.seq += 1;
        change["sid"] = sid.into();
        change["seq"] = session.seq.into();
        self.send_viewers(sid, &change);
    }

    fn flush(&mut self, sid: &str) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        session.flushing = false;
        for (id, text, thinking) in std::mem::take(&mut session.appends) {
            let Some(session) = self.sessions.get_mut(sid) else { return };
            session.seq += 1;
            let mut change = json!({"type": "a", "sid": sid, "seq": session.seq, "id": id});
            if !text.is_empty() {
                change["text"] = text.into();
            }
            if !thinking.is_empty() {
                change["thinking"] = thinking.into();
            }
            self.send_viewers(sid, &change);
        }
    }

    fn emit_meta(&mut self, sid: &str) {
        self.note_worktree(sid);
        if let Some(session) = self.sessions.get(sid) {
            let meta = with_versions(session.meta(sid, &self.marks), self.versions.get(sid), session);
            self.sequenced(sid, json!({"type": "meta", "meta": meta}));
        }
    }

    fn note_worktree(&mut self, sid: &str) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        let tree = self.worktrees.get(&session.cwd);
        session.worktree = match tree {
            Some(tree) => json!({"branch": tree.branch, "project": tree.project}),
            None if session.wants_copy => json!({"branch": null, "project": session.cwd}),
            None => Value::Null,
        };
    }

    /// Tells every client once a chat starts doing something else.
    fn announce(&mut self, sid: &str) {
        if self.sessions.get(sid).is_some_and(|s| s.doing() != s.told) {
            self.broadcast_status(sid, false);
        }
    }

    fn broadcast_status(&mut self, sid: &str, done: bool) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        let was_blocked = session.told.0;
        session.told = session.doing();
        let (blocked, activity) = session.told.clone();
        // What a helper came to is told by the chat that waits for it, and nobody has to hear that
        // something ended which they ended. What several do at once has no one to tell of it.
        let is_helper = self.marks.children.get(sid).is_some_and(|child| child.group.is_none());
        let is_known = done && (session.was_stopped || is_helper);
        let has_news = done && !is_known || blocked && !was_blocked;
        let mut asks = Value::Null;
        if has_news && !self.marks.muted.contains(sid) {
            let text = if blocked { activity.clone() } else { session.outcome() };
            let title = session.title().unwrap_or("Chat").chars().take(120).collect::<String>();
            let notice = notice::waking(sid, &title, &text, blocked, &session.dialog);
            self.tell_phones(blocked, &notice);
            asks = notice["dialog"].clone();
        }
        let Some(session) = self.sessions.get(sid) else { return };
        let mut status = json!({"type": "status", "sid": sid, "busy": session.busy, "blocked": blocked, "activity": activity,
                "muted": self.marks.muted.contains(sid)});
        if !asks.is_null() {
            // For a notice of the system that can be answered where it is.
            status["asks"] = asks;
        }
        status["since"] = session.since.into();
        status["changes"] = session.changes.clone();
        status["dialog"] = session.dialog.clone();
        self.about_child(sid, &mut status);
        let Some(session) = self.sessions.get(sid) else { return };
        if done {
            status["done"] = true.into();
            status["name"] = session.title().unwrap_or("Chat").into();
            status["snippet"] = session.outcome().into();
            if is_known {
                status["known"] = true.into();
            }
        }
        self.broadcast_news(&status);
        // One that was put away until it is done comes back in any case.
        if has_news || done {
            self.has_news(sid, done, is_known);
        }
    }

    fn schedule_scan(&mut self) {
        match self.scan {
            Scan::Idle => {
                self.scan = Scan::Scheduled;
                self.hub.after(SCAN_DELAY, Msg::Scan);
            }
            Scan::Running => self.scan = Scan::RunningStale,
            Scan::Scheduled | Scan::RunningStale => {}
        }
    }

    // --- sessions ---

    fn ensure_session(&mut self, sid: &str) -> bool {
        if self.sessions.contains_key(sid) {
            return true;
        }
        let found = !sid.is_empty() && self.find_session(sid);
        // Left from before a restart, in the middle of who knows what.
        if let Some(queue) = self.queues.get(sid).cloned()
            && let Some(session) = self.sessions.get_mut(sid)
        {
            session.queue = queue;
            session.queue_held = true;
        }
        if self.marks.cut_off.contains(sid)
            && let Some(session) = self.sessions.get_mut(sid)
        {
            session.problem = cut_off();
        }
        found
    }

    fn find_session(&mut self, sid: &str) -> bool {
        if let Some(head) = self.chats.get(sid).cloned() {
            let mut session = Session::of(head);
            session.name = session.name.or_else(|| self.marks.children.get(sid)?.name.clone());
            session.path = Some(self.chats.path(sid));
            self.sessions.insert(sid.to_owned(), session);
            return true;
        }
        let known = self.index.get(sid).filter(|info| info.path.exists()).cloned();
        let Some(info) = known.or_else(|| disk::find(&self.config.sessions_dir, sid)) else { return false };
        let FileInfo { path, mtime, cwd, name, preview, .. } = info;
        let mut session = Session::new(cwd.map_or_else(|| self.config.cwd.clone(), PathBuf::from));
        session.path = Some(path);
        session.name = name.or_else(|| self.marks.children.get(sid)?.name.clone());
        session.preview = preview;
        session.mtime = mtime;
        self.sessions.insert(sid.to_owned(), session);
        true
    }

    /// Starts reading the transcript if it isn't in memory. Returns whether the
    /// caller has to wait.
    fn needs_load(&mut self, sid: &str) -> bool {
        let Some(session) = self.sessions.get_mut(sid) else { return false };
        if session.loading {
            return true;
        }
        if session.loaded || session.process.is_some() {
            return false;
        }
        self.load(sid);
        true
    }

    fn load(&mut self, sid: &str) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        session.loading = true;
        let (hub, sid, path) = (self.hub.clone(), sid.to_owned(), session.path.clone());
        let is_pi = session.is_pi();
        tokio::task::spawn_blocking(move || {
            let transcript = path.and_then(|path| match is_pi {
                true => read_session(&path).ok(),
                false => Some(Transcript { meta: SessionMeta::default(), messages: chats::read_messages(&path).ok()? }),
            });
            hub.send(Msg::Loaded { sid, transcript });
        });
    }

    fn loaded(&mut self, sid: &str, transcript: Option<Transcript>) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        session.loading = false;
        session.loaded = true;
        if let Some(Transcript { meta, messages }) = transcript {
            session.messages.replace(messages);
            session.cwd = meta.cwd.map_or_else(|| std::mem::take(&mut session.cwd), PathBuf::from);
            session.problem = match meta.error.as_deref() {
                Some(error) => problems::explain(error),
                None if self.marks.cut_off.contains(sid) => cut_off(),
                None => Value::Null,
            };
            session.name = meta.name.or(session.name.take());
            session.preview = meta.preview.or(session.preview.take());
            session.thinking = meta.thinking_level.or(session.thinking.take());
            if let Some(id) = meta.model_id.filter(|_| session.process.is_none()) {
                session.model =
                    resolve_model(self.catalogs.get("pi"), meta.provider.as_deref().unwrap_or_default(), &id);
            }
        }
        let waiting = std::mem::take(&mut session.waiting);
        for conn in session.viewers.clone() {
            self.send_snapshot(conn, sid);
        }
        for item in waiting {
            match item {
                Waiting::Command { conn, command } => self.command(conn, command, true),
                Waiting::Terminal { id, message } => self.terminal_message(sid, id, message),
                Waiting::Attached(id) => self.attached(sid, id),
            }
        }
    }

    fn send_snapshot(&mut self, conn: u64, sid: &str) {
        let limit = self.connections.get(&conn).filter(|c| c.paged).map(|_| DEFAULT_PAGE);
        let snapshot = self.snapshot(sid, limit);
        self.send(conn, &snapshot);
    }

    fn set_viewing(&mut self, conn: u64, sid: Option<&str>) {
        let Some(connection) = self.connections.get_mut(&conn) else { return };
        let before = std::mem::replace(&mut connection.viewing, sid.map(str::to_owned));
        if let Some(session) = before.filter(|b| Some(&**b) != sid).and_then(|b| self.sessions.get_mut(&b)) {
            session.viewers.remove(&conn);
            self.evict();
        }
    }

    /// Forgets the transcripts used longest ago; the file still has them.
    fn evict(&mut self) {
        let resting = |s: &&mut Session| {
            s.loaded && s.viewers.is_empty() && !s.busy && s.process.is_none() && s.terminal.is_none() && s.has_file()
        };
        let mut resting: Vec<_> = self.sessions.values_mut().filter(resting).collect();
        resting.sort_by_key(|s| std::cmp::Reverse(s.used));
        for session in resting.into_iter().skip(MAX_RESTING) {
            session.messages = Messages::default();
            session.loaded = false;
        }
    }

    // --- agent processes ---

    fn process_count(&self) -> usize {
        let running = || self.sessions.values().filter(|s| s.process.is_some());
        running().filter(|s| !s.kind.is_shared()).count() + usize::from(running().any(|s| s.kind.is_shared()))
    }

    fn process(&self, sid: &str, run: u64) -> Option<&Process> {
        self.sessions.get(sid)?.process.as_ref().filter(|p| p.run == run)
    }

    fn is_trusted(&self, folder: &Path) -> bool {
        if self.is_scratch(folder) {
            return true;
        }
        // A copy is as good as what it was made from.
        self.trust.has(self.worktrees.get(folder).map_or(folder, |tree| &tree.project))
    }

    /// What is not written down is gone after a restart, so the user has to know.
    fn tell_if_full(&mut self) {
        let is_new = self.told_full.is_none_or(|told| told.elapsed() > Duration::from_secs(10 * 60));
        if !is_new || !crate::config::was_full() {
            return;
        }
        self.told_full = Some(Instant::now());
        let text = format!(
            "The disk of {} is full, so nothing new is kept. Make room, or what happens now is lost after a restart.",
            crate::config::hostname()
        );
        log!("{text}");
        self.broadcast(&json!({"type": "toast", "text": text}));
    }

    /// Whether anything of the project may run for this chat.
    fn trusts(&self, sid: &str) -> bool {
        // In a terminal, the user started the agent there themselves.
        self.sessions.get(sid).is_some_and(|session| session.terminal.is_some() || self.is_trusted(&session.cwd))
    }

    fn ask_trust(&mut self, sid: &str) {
        let Some(session) = self.sessions.get_mut(sid).filter(|session| session.dialog.is_null()) else { return };
        let message = format!(
            "{}\n\nWhat is in it can make agents and git run programs on this computer. Only trust it if you know where it comes from.",
            session.cwd.display()
        );
        session.dialog = json!({"id": TRUST, "method": "select", "title": "Do you trust this folder?",
            "message": message, "options": [YES_TRUST, "No"], "prefill": ""});
        self.emit_meta(sid);
    }

    /// Whoever has chats from before this was asked has decided long ago.
    fn trust_what_is_known(&mut self) {
        if !self.trust.is_new {
            return;
        }
        let ours = self.chats.iter().map(|(_, head)| head.cwd.clone());
        let theirs = self.index.values().filter_map(|info| info.cwd.as_ref().map(PathBuf::from));
        let known: Vec<_> = ours.chain(theirs).chain(self.schedules.folders()).collect();
        self.trust_folders(known);
    }

    fn trust_folders(&mut self, folders: Vec<PathBuf>) {
        if let Err(error) = self.trust.add(folders) {
            log!("could not save which folders are trusted: {error}");
        }
        let waiting = self.sessions.iter().filter(|(_, session)| session.asks(TRUST)).map(|(sid, _)| sid.clone());
        for sid in waiting.collect::<Vec<_>>() {
            if !self.trusts(&sid) {
                continue;
            }
            if let Some(session) = self.sessions.get_mut(&sid) {
                session.dialog = Value::Null;
                session.queue_held = false;
            }
            self.emit_meta(&sid);
            self.announce(&sid);
            self.count_changes(&sid);
            if self.sessions.get(&sid).is_some_and(|session| !session.queue.is_empty()) {
                self.send_queued(&sid, None);
            } else {
                self.ensure_process(&sid);
            }
        }
    }

    /// The chat that a command was run in, by an agent that serves several.
    fn chat_of(&self, native: &str, cwd: &Path) -> Option<String> {
        let shared = || self.sessions.iter().filter(|(_, s)| s.kind.is_shared() && s.process.is_some());
        if let Some((sid, _)) = shared().find(|(_, s)| s.native.as_deref() == Some(native)) {
            return Some(sid.clone());
        }
        // An agent started by another has a name we do not know, but works in the same place.
        let mut here = shared().filter(|(_, s)| s.busy && cwd.starts_with(&s.cwd));
        here.next().filter(|_| here.next().is_none()).map(|(sid, _)| sid.clone())
    }

    /// Whether `tive` has to wait with something an agent wants to do in the
    /// terminals or the browser of the user, which its own limits do not reach.
    fn holds_tool(&mut self, conn: u64, sid: &str, command: &Value) -> bool {
        let acts = match text_of(command, "type") {
            "terminal_type" | "terminal_again" => true,
            "block_tell" => !self.sessions.contains_key(text_of(command, "block")),
            "terminal_new" | "block_open" => command["run"].is_string(),
            "tab_use" => !self.saved_tabs.starts(text_of(command, "name")).is_empty(),
            "action" => !text_of(command, "action").is_empty(),
            "plugin_share" => true,
            // They bring in programs of others, or take away what the user has.
            "plugin_add" | "plugin_get" | "plugin_update" | "plugin_back" | "plugin_remove" => true,
            "plugin_list" => command["add"].is_string() || command["remove"].is_string(),
            "plugin_undo" => true,
            "browser" => matches!(text_of(command, "action"), "eval" | "click" | "type" | "key"),
            "plugin_call" => {
                let folder = self.sessions.get(sid).and_then(|session| session.cwd.to_str());
                self.plugins.acts(text_of(command, "plugin"), text_of(command, "method"), folder)
            }
            _ => false,
        };
        if !acts {
            return false;
        }
        // Whoever says to be a chat has to be one. Without a chat it is the user, in a terminal of their own.
        if !sid.is_empty() && !self.ensure_session(sid) {
            let why = "there is no such chat, so nobody could be asked";
            self.send(conn, &json!({"type": "error", "cmd": command["type"], "id": command["id"], "message": why}));
            return true;
        }
        let Some(session) = self.sessions.get_mut(sid) else { return false };
        if session.may_use_tools || session.access(sid, &self.marks) == Access::Full {
            return false;
        }
        let starts = self.saved_tabs.starts(text_of(command, "name"));
        session.tool_asks.push((conn, command.clone()));
        if session.dialog.is_null() {
            let wanted = ["text", "run", "script", "key", "method", "action", "from", "add", "plugin"]
                .iter()
                .find_map(|key| string(command, key))
                .unwrap_or(&starts);
            session.dialog = json!({"id": TOOLS, "method": "select",
                "title": "Let this chat act in your terminals, browser and other blocks?",
                "message": wanted.trim(), "options": [YES_TOOLS, "No"], "prefill": ""});
            self.emit_meta(sid);
            self.announce(sid);
        }
        true
    }

    /// Takes the answer to a question of ours. False if it was one of the agent.
    fn answered(&mut self, sid: &str, command: &Value) -> bool {
        if self.secret_answered(sid, command) {
            self.show_far(sid);
            return true;
        }
        if self.far_answered(sid, command) {
            return true;
        }
        let Some(session) = self.sessions.get_mut(sid) else { return false };
        let ours = [TRUST, TOOLS].into_iter().find(|what| session.asks(what));
        let Some(ours) = ours.filter(|what| command["id"].is_null() || command["id"] == **what) else { return false };
        let answer = string(command, "value").filter(|_| command["cancelled"] != true).unwrap_or_default().to_owned();
        if ours == TRUST && answer == YES_TRUST {
            let folder =
                self.worktrees.get(&session.cwd).map_or_else(|| session.cwd.clone(), |tree| tree.project.clone());
            self.trust_folders(vec![folder]);
            return true;
        }
        session.dialog = Value::Null;
        if ours == TOOLS {
            session.may_use_tools = answer == YES_TOOLS;
            let (allowed, asks) = (session.may_use_tools, std::mem::take(&mut session.tool_asks));
            // Whoever gave up waiting does not want it any more.
            for (conn, ask) in
                asks.into_iter().filter(|(conn, _)| self.connections.contains_key(conn)).collect::<Vec<_>>()
            {
                match allowed {
                    true => self.command(conn, ask, true),
                    false => self.send(
                        conn,
                        &json!({"type": "error", "cmd": ask["type"], "id": ask["id"],
                        "message": "the user does not want this chat to do that"}),
                    ),
                }
            }
        }
        self.emit_meta(sid);
        self.announce(sid);
        self.show_far(sid);
        true
    }

    fn ensure_process(&mut self, sid: &str) -> bool {
        let Some(session) = self.sessions.get(sid) else { return false };
        if session.terminal.is_some() {
            return false;
        }
        if session.process.is_some() {
            return true;
        }
        if !self.trusts(sid) {
            self.ask_trust(sid);
            return false;
        }
        let joins = |s: &Session| s.kind.is_shared() && s.process.is_some();
        let is_free = session.kind.is_shared() && self.sessions.values().any(joins);
        while !is_free && self.process_count() >= self.config.max_processes {
            let idle = self
                .sessions
                .iter()
                // Others would keep a shared one running.
                .filter(|(_, s)| !s.kind.is_shared() && s.tasks.is_empty())
                .filter(|(_, s)| !s.busy && s.process.as_ref().is_some_and(|p| p.queued.is_empty()));
            let Some(sid) = idle.min_by_key(|(_, s)| (s.viewers.len(), s.used)).map(|(sid, _)| sid.clone()) else {
                break;
            };
            log!("proc cap {}: reaping idle pi for {}", self.config.max_processes, short(&sid));
            self.kill(&sid);
        }
        let guide = self.guide(sid);
        let account = self.account_env(sid);
        let Some(session) = self.sessions.get_mut(sid) else { return false };
        let kind = session.kind;
        let Some(program) = self.programs.get(kind.id).cloned() else {
            log!("{} is not installed", kind.name);
            self.toast(sid, &format!("{} is not installed on this computer", kind.name));
            return false;
        };
        self.runs += 1;
        let run = self.runs;
        let launch = Launch {
            kind,
            sid: sid.to_owned(),
            cwd: session.cwd.to_string_lossy().into_owned(),
            native: session.native.clone(),
            model: string(&session.model, "modelId").map(str::to_owned),
            thinking: session.thinking.clone(),
            access: session.access,
            // In a branch those were answers of another chat, which it is told of.
            was_answered: session.carried.is_none() && session.messages.all().iter().any(|m| m.role == Role::Assistant),
            replay: self.chats.get(sid).is_some_and(|head| head.is_listed_only) && session.messages.all().is_empty(),
            tools: json!([crate::mcp::server(&self.config.state_dir, sid, &guide)]),
            fork: session.fork.clone(),
            guide: guide.clone(),
        };
        let args = if session.speaks_pi() { agent_args(&self.config, sid, session, &guide) } else { launch.args() };
        let (hub, id) = (self.hub.clone(), sid.to_owned());
        let on_output = move |output| hub.send(Msg::Agent { sid: id.clone(), run, output });
        let shown = args.iter().filter(|arg| **arg != guide).cloned().collect::<Vec<_>>().join(" ");
        log!("spawn {} {} ({shown}) cwd={}", kind.id, short(sid), session.cwd.display());
        // One that serves many chats is spoken to by way of a seat for each.
        let myself = std::env::current_exe().ok().filter(|_| kind.is_shared());
        let (program, args) = match myself {
            Some(myself) => (myself, crate::shared::words(&self.config.state_dir, kind.id, &program, &args)),
            None => (program, args),
        };
        let spawn = Spawn {
            program: &program,
            args: &args,
            env: launch.env().into_iter().chain(account).collect(),
            cwd: &session.cwd,
            state: &self.config.state_dir,
            translator: launch.translator(),
        };
        let agent = Agent::hold(&self.link, spawn, None, on_output);
        session.outdated = false;
        session.pending_model = None;
        session.pending_thinking = None;
        session.process = Some(Process {
            agent,
            run,
            ready: false,
            live: false,
            engaged: false,
            queued: Vec::new(),
            turn_watch: 0,
            model_changes: HashMap::new(),
            asks: false,
        });
        self.hub.after(BOOT_SILENT, Msg::BootSilent { sid: sid.to_owned(), run });
        self.hub.after(BOOT_DEAD, Msg::BootDead { sid: sid.to_owned(), run });
        self.publish_health();
        true
    }

    fn kill(&mut self, sid: &str) {
        if let Some(session) = self.sessions.get_mut(sid) {
            session.process = None;
        }
        self.end_tasks(sid);
        self.drop_live(sid);
        self.publish_health();
    }

    /// Its agent has ended, so nobody goes on from there.
    fn drop_live(&self, sid: &str) {
        let file = self.live_file(sid);
        std::fs::remove_file(&file).ok();
        drop_settled(file.parent().unwrap_or(&file), sid, None);
    }

    fn live_file(&self, sid: &str) -> PathBuf {
        self.config.state_dir.join("live").join(format!("{sid}.json"))
    }

    /// Everything the agent did so far has arrived here. Written down with what
    /// its translator knows, the two fit together.
    fn mark(&mut self, sid: &str, mark: &Value) {
        let file = self.live_file(sid);
        let folder = file.parent().unwrap_or(&file);
        crate::config::private_folder(folder).ok();
        let Some(session) = self.sessions.get_mut(sid) else { return };
        let written = session.live(folder, sid).and_then(|mut live| {
            live["mark"] = mark.clone();
            write_private(&file, live.to_string().as_bytes())?;
            Ok(live)
        });
        match written {
            // Only now is what came before not needed any more.
            Ok(live) => {
                drop_settled(folder, sid, Some(&live["messages"]));
                std::fs::remove_file(file.with_extension("done")).ok();
                let (at, through) = (&mark["at"], &mark["through"]);
                self.link.say(json!({"type": "mark", "id": mark["id"], "at": at, "through": through}));
                self.unreached.reached(text_of(mark, "last"));
                self.unreached.written_down(sid);
            }
            Err(error) => log!("could not write down {}: {error}", short(sid)),
        }
    }

    /// Whether this one was started because someone came, and has had nothing to do for long. A service stays.
    fn is_done(&mut self) -> bool {
        if self.config.owner != crate::reach::OWNER {
            return false;
        }
        let is_needed = self.connections.keys().any(|id| *id != crate::plugins::host::SELF)
            || self.sessions.values().any(|session| session.busy || session.process.is_some())
            || self.shells.any_runs()
            || self.schedules.any_waits()
            || !self.remote.devices().is_empty();
        if is_needed {
            self.unneeded = None;
            return false;
        }
        self.unneeded.get_or_insert_with(std::time::Instant::now).elapsed() > self.config.leaves_after
    }

    /// Goes on with the chats of the bridge before this one.
    fn go_on(&mut self, held: Vec<Value>) {
        let folder = self.config.state_dir.join("live");
        let files = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path());
        let mut held: HashMap<String, Value> = held
            .into_iter()
            .filter(|held| held["note"]["kind"] == "agent")
            .map(|held| (text_of(&held, "id").to_owned(), held))
            .collect();
        let notes = held.values().flat_map(|held| held["notes"].as_array().into_iter().flatten());
        let reached: Vec<_> = notes.map(|note| note["note"]["command"].clone()).collect();
        for path in files {
            // Half written when the bridge was killed; the one before it is whole.
            if path.extension().is_some_and(|extension| extension == "tmp") {
                std::fs::remove_file(&path).ok();
                continue;
            }
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let sid = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let live: Option<Value> = std::fs::read(&path).ok().and_then(|raw| serde_json::from_slice(&raw).ok());
            let Some(live) = live else { continue };
            let Some(mut session) = Session::revive(&folder, &sid, &live) else {
                log!("could not go on with {}, which is as it was last saved", short(&sid));
                self.drop_live(&sid);
                continue;
            };
            session.queue = self.queues.get(&sid).cloned().unwrap_or_default();
            // Killed between writing this down and forgetting that it was on its way.
            self.unreached.reached(text_of(&live["mark"], "last"));
            let there = held.remove(text_of(&live["mark"], "id"));
            let was_busy = session.busy;
            let done = path.with_extension("done");
            if there.is_none() && done.exists() {
                // It got to the end, and the chat on disk has that.
                std::fs::remove_file(done).ok();
                self.drop_live(&sid);
                continue;
            }
            self.sessions.insert(sid.clone(), session);
            match there {
                Some(there) => self.reattach(&sid, &live, there),
                None => {
                    self.drop_live(&sid);
                    self.cut_off(&sid, was_busy);
                }
            }
        }
        // Started, but never told anything.
        for id in held.keys() {
            self.link.end(id);
        }
        self.send_unreached(&reached);
        self.publish_health();
    }

    fn reattach(&mut self, sid: &str, live: &Value, held: Value) {
        let guide = self.guide(sid);
        let Some(session) = self.sessions.get_mut(sid) else { return };
        let past = &live["process"];
        let run = past["run"].as_u64().unwrap_or(0);
        self.runs = self.runs.max(run);
        let launch = Launch {
            kind: session.kind,
            sid: sid.to_owned(),
            cwd: session.cwd.to_string_lossy().into_owned(),
            native: session.native.clone(),
            model: string(&session.model, "modelId").map(str::to_owned),
            thinking: session.thinking.clone(),
            access: session.access,
            was_answered: true,
            replay: false,
            tools: json!([crate::mcp::server(&self.config.state_dir, sid, &guide)]),
            fork: session.fork.clone(),
            guide,
        };
        let spawn = Spawn {
            program: Path::new(""),
            args: &[],
            env: Vec::new(),
            cwd: &session.cwd,
            state: &self.config.state_dir,
            translator: launch.translator(),
        };
        let mark = live["mark"].clone();
        let again = crate::agent::Again { id: text_of(&mark, "id").to_owned(), mark, held };
        let (hub, id) = (self.hub.clone(), sid.to_owned());
        let on_output = move |output| hub.send(Msg::Agent { sid: id.clone(), run, output });
        session.process = Some(Process {
            agent: Agent::hold(&self.link, spawn, Some(again), on_output),
            run,
            ready: past["ready"] == true,
            live: past["live"] == true,
            engaged: past["engaged"] == true,
            queued: past["queued"].as_array().cloned().unwrap_or_default(),
            turn_watch: 0,
            model_changes: HashMap::new(),
            asks: past["asks"] == true,
        });
        log!("goes on with {} {} busy={}", session.kind.id, short(sid), session.busy);
        self.ask_levels(sid);
        self.hub.send(Msg::TurnBegan { sid: sid.to_owned(), turn: 0, tree: None });
        // Had it been told something that it never began with.
        let Some(session) = self.sessions.get(sid) else { return };
        let waiting = session.outstanding.values().next().filter(|_| session.busy && !session.turn_active);
        if let Some(command) = waiting.cloned() {
            self.hub.after(TURN_START, Msg::TurnOverdue { sid: sid.to_owned(), run, watch: 0, command });
        }
        self.hub.after(BOOT_DEAD, Msg::BootDead { sid: sid.to_owned(), run });
    }

    /// The agent ended with the computer. What it had said stays.
    fn cut_off(&mut self, sid: &str, was_busy: bool) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        session.messages.apply(&json!({"type": "agent_settled"}));
        (session.busy, session.turn_active, session.note) = (false, false, None);
        (session.dialog, session.tasks) = (Value::Null, HashMap::new());
        session.outstanding.clear();
        // The user decides what happens with those.
        session.queue_held = !session.queue.is_empty();
        if was_busy {
            session.problem = cut_off();
            self.marks.cut_off.insert(sid.to_owned());
            self.save_marks();
        }
        self.save_chat(sid);
    }

    fn held(&mut self, frame: &Value) {
        let id = text_of(frame, "id");
        match text_of(frame, "type") {
            "output" => {
                let bytes = crate::held::bytes(frame);
                let at = frame["at"].as_u64().unwrap_or(0) + bytes.len() as u64;
                let frames = self.shells.output(id, at, &bytes);
                self.send_all(frames);
                self.tell_notices();
                if crate::shells::Shells::sounds_like_a_server(&bytes)
                    && !std::mem::replace(&mut self.looks_at_ports, true)
                {
                    // It says so a moment before or after it is true.
                    self.hub.after(Duration::from_millis(1200), Msg::LookAtPorts);
                }
                // Some change it with every step of a spinner.
                if self.shells.is_called_anew(id) && !std::mem::replace(&mut self.titles_wait, true) {
                    self.hub.after(Duration::from_millis(400), Msg::Titles);
                }
            }
            kind @ ("exited" | "failed") => {
                if kind == "failed" {
                    log!("could not start a terminal: {}", text_of(frame, "error"));
                }
                let (_, frames) = self.shells.exited(id, frame["code"].as_i64());
                self.send_all(frames);
                self.terminals_changed();
            }
            _ => {}
        }
    }

    fn terminals_changed(&self) {
        self.broadcast(&self.shells.wire());
        self.save_terminals();
    }

    fn save_terminals(&self) {
        let follows = |id: &str| self.sessions.values().any(|s| s.tasks.values().any(|shown| shown == id));
        self.shells.save(|id| follows(id) || self.left.shows(id));
    }

    /// They end with the agent that started them.
    fn end_tasks(&mut self, sid: &str) {
        let tasks = self.sessions.get_mut(sid).map(|session| std::mem::take(&mut session.tasks));
        for terminal in tasks.unwrap_or_default().into_values() {
            self.hub.send(Msg::FollowedEnded(terminal, "stopped".into()));
        }
    }

    /// The agent runs something in the background: it gets a terminal, where
    /// the user can watch and end it.
    fn task_started(&mut self, sid: &str, event: &Value) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        let (task, mut file) = (text_of(event, "task").to_owned(), text_of(event, "file").to_owned());
        if file.is_empty() {
            // One that tells what it prints has it written down here.
            let at = task_file(&self.config.state_dir, sid, &task);
            crate::config::private_folder(at.parent().unwrap_or(&at)).ok();
            write_private(&at, text_of(event, "text").as_bytes()).ok();
            file = at.to_string_lossy().into_owned();
        }
        let started = self.shells.follow(&session.cwd, &file, text_of(event, "name"), sid);
        match started {
            Ok(terminal) => {
                session.tasks.insert(task, terminal);
                self.terminals_changed();
            }
            Err(why) => log!("cannot show a task of {}: {why}", short(sid)),
        }
    }

    fn task_ended(&mut self, sid: &str, event: &Value) {
        let task = self.sessions.get_mut(sid).and_then(|session| session.tasks.remove(text_of(event, "task")));
        let Some(terminal) = task else { return };
        let (hub, how) = (self.hub.clone(), text_of(event, "how").to_owned());
        let file = task_file(&self.config.state_dir, sid, text_of(event, "task"));
        tokio::spawn(async move {
            // Its last lines may still be on their way.
            tokio::time::sleep(Duration::from_millis(500)).await;
            std::fs::remove_file(file).ok();
            hub.send(Msg::FollowedEnded(terminal, how));
        });
    }

    fn first_output(&mut self, sid: &str) {
        let Some(process) = self.sessions.get_mut(sid).and_then(|s| s.process.as_mut()) else { return };
        if !std::mem::replace(&mut process.ready, true) {
            process.agent.write(&json!({"type": "get_state", "id": boot_id(process.run)}));
        }
    }

    fn process_exited(&mut self, sid: &str, status: &str, complaint: &str) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        session.process = None;
        std::fs::remove_file(self.config.state_dir.join("live").join(format!("{sid}.json"))).ok();
        log!("{} {} exited ({status}) busy={} {}", session.kind.id, short(sid), session.busy, brief(complaint));
        let was_busy = std::mem::take(&mut session.busy);
        session.turn_active = false;
        session.note = None;
        session.dialog = Value::Null;
        session.tool_asks.clear();
        session.far.forget();
        session.outstanding.clear();
        self.unreached.over(sid);
        // With nothing live, the file is the truth again.
        session.loaded = !session.is_pi();
        self.end_tasks(sid);
        let Some(session) = self.sessions.get_mut(sid) else { return };
        for op in session.messages.apply(&json!({"type": "agent_settled"})) {
            self.emit(sid, op);
        }
        self.emit_meta(sid);
        if was_busy {
            let last = complaint.lines().rfind(|line| !line.trim().is_empty()).map(brief).unwrap_or_default();
            let why = if last.is_empty() { String::new() } else { format!(" ({last})") };
            self.toast(sid, &format!("The agent stopped unexpectedly{why}. Send your message again."));
        }
        self.broadcast_status(sid, was_busy);
        self.save_chat(sid);
        if was_busy {
            self.child_settled(sid);
        }
        self.schedule_scan();
        self.publish_health();
        self.go_on_waiting(sid);
    }

    fn queue_changed(&mut self, sid: &str) {
        let queue = self.sessions.get(sid).map(|s| s.queue.clone()).unwrap_or_default();
        if queue.is_empty() {
            self.queues.remove(sid);
        } else {
            self.queues.insert(sid.to_owned(), queue);
        }
        let body = json!(self.queues).to_string();
        if let Err(error) = write_private(&self.config.state_dir.join("queues.json"), body.as_bytes()) {
            log!("could not save waiting messages: {error}");
        }
        self.emit_meta(sid);
    }

    /// Sends a waiting prompt: the given one, or the oldest.
    fn send_queued(&mut self, sid: &str, id: Option<&str>) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        let at = id.map_or(Some(0), |id| session.queue.iter().position(|p| p["localId"] == id));
        let Some(at) = at.filter(|at| *at < session.queue.len()) else { return };
        let mut prompt = session.queue.remove(at);
        prompt["whenDone"] = false.into();
        self.queue_changed(sid);
        self.client_prompt(0, sid, &prompt);
    }

    /// Starts a chat that has everything up to a prompt of another.
    fn branch(&mut self, conn: u64, sid: &str, command: &Value) -> Result<(), String> {
        let Some(old) = self.sessions.get(sid) else { return Err("no such session".into()) };
        let messages = old.messages.all();
        let prompts_before = |at: usize| messages[..at].iter().filter(|m| m.role == Role::User).count();
        let keep = match string(command, "message") {
            Some(message) => {
                let at = messages.iter().position(|m| m.id == message).ok_or("no such message")?;
                // An edited prompt is left out; otherwise the turn is kept to its end.
                let edits = command["edit"] == true;
                prompts_before(at) + usize::from(!edits && messages[at].role == Role::User)
            }
            // All of it, but for a turn that still goes on.
            None => {
                let said = messages.iter().enumerate().filter(|(_, m)| m.role == Role::User && m.notice().is_none());
                let goes_on = old.busy.then(|| said.map(|(at, _)| at).nth(old.began_at)).flatten();
                match prompts_before(goes_on.unwrap_or(messages.len())) {
                    0 if old.busy => return Err("wait for its first answer, then branch".into()),
                    0 if !self.trusts(sid) => return Err("say first whether you trust its folder, then branch".into()),
                    0 => return Err("there is nothing in this chat to go on from".into()),
                    keep => keep,
                }
            }
        };
        let end = messages.iter().enumerate().filter(|(_, m)| m.role == Role::User).nth(keep);
        let end = end.map_or(messages.len(), |(ix, _)| ix);
        let kept = messages[..end].to_vec();
        let new = uuid::Uuid::new_v4().to_string();
        let mut session = Session::new(old.cwd.clone());
        session.kind = old.kind;
        session.model = old.model.clone();
        session.thinking = old.thinking.clone();
        session.access = old.access;
        session.name = old.title().map(brief);
        if old.is_pi() {
            if keep > 0 {
                let from = old.path.clone().filter(|path| path.exists()).ok_or("this chat is not saved yet")?;
                let stamp = chrono::Utc::now().format("%Y-%m-%dT%H-%M-%S-%3fZ");
                let to = from.with_file_name(format!("{stamp}_{new}.jsonl"));
                branch_session(&from, &to, &new, keep).map_err(|error| error.to_string())?;
                session.path = Some(to);
            }
            session.loaded = keep == 0;
        } else {
            (session.fork, session.carried) = back::goes_on_from(old, end);
            session.messages.replace(kept);
            session.loaded = true;
        }
        session.viewers.insert(conn);
        self.sessions.insert(new.clone(), session);
        if let Some(limit) = self.marks.limits.get(sid).cloned() {
            self.marks.limits.insert(new.clone(), limit);
            self.save_marks();
        }
        self.set_viewing(conn, Some(&new));
        let created = json!({"type": "created", "id": command["id"], "localId": command["localId"], "sid": new});
        self.send(conn, &created);
        self.save_chat(&new);
        // Answered once the copy is read.
        let open = json!({"type": "open", "sid": new, "limit": DEFAULT_PAGE});
        self.command(conn, open, false);
        self.schedule_scan();
        Ok(())
    }

    /// Work on the snapshots of a chat, one after the other: the end of a turn has to be
    /// written down before the next begins, and before anyone goes back.
    fn in_order(&mut self, sid: &str, work: impl FnOnce() + Send + 'static) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        let (done, next) = tokio::sync::oneshot::channel();
        let before = session.snapshots.replace(next);
        tokio::spawn(async move {
            if let Some(before) = before {
                before.await.ok();
            }
            tokio::task::spawn_blocking(work).await.ok();
            drop(done);
        });
    }

    /// Records how a turn finds the working tree. An agent that is quicker than that would
    /// have its first changes taken for ours, so it is told once this is done.
    fn turn_begins(&mut self, sid: &str) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        let prompts = session.messages.all().iter().filter(|m| m.role == Role::User && m.notice().is_none()).count();
        session.began_at = prompts.saturating_sub(1);
        let (hub, sid, cwd) = (self.hub.clone(), sid.to_owned(), session.cwd.clone());
        self.runs += 1;
        let turn = self.runs;
        session.recording = Some(turn);
        // In a repository so large, going back may miss something, but nobody waits for it.
        self.hub.after(RECORDING, Msg::TurnBegan { sid: sid.clone(), turn, tree: None });
        self.in_order(&sid.clone(), move || {
            let tree = Repo::find(&cwd).and_then(|repo| repo.snapshot().ok());
            hub.send(Msg::TurnBegan { sid, turn, tree });
        });
    }

    fn turn_recorded(&mut self, sid: &str, turn: u64, tree: Option<String>) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        if session.recording == Some(turn) {
            session.recording = None;
            session.began = tree;
        }
        // Also what a bridge before this one held back.
        if session.recording.is_none()
            && let Some(process) = session.process.as_mut().filter(|process| process.live)
        {
            for command in std::mem::take(&mut process.queued) {
                self.write(sid, command);
            }
        }
    }

    fn turn_ended(&mut self, sid: &str) {
        self.look_for_left(sid);
        let Some(session) = self.sessions.get_mut(sid) else { return };
        let (hub, sid, cwd, began) = (self.hub.clone(), sid.to_owned(), session.cwd.clone(), session.began.take());
        let at = session.began_at;
        self.in_order(&sid.clone(), move || {
            let Some(repo) = Repo::find(&cwd) else { return };
            if let Some(before) = began
                && let Ok(after) = repo.snapshot()
                && before != after
                && let Err(error) = repo.keep(&sid, &Turn { before, after }, at)
            {
                log!("could not keep a snapshot: {error}");
            }
            hub.send(Msg::Changed { sid, totals: repo.totals().unwrap_or_default() });
        });
    }

    /// pi only says how full its context is when asked.
    fn ask_usage(&mut self, sid: &str) {
        self.ask_limits(sid);
        let session = self.sessions.get(sid).filter(|s| s.speaks_pi());
        if let Some(process) = session.and_then(|s| s.process.as_ref()).filter(|p| p.live) {
            process.agent.write(&json!({"type": "get_session_stats", "id": "usage"}));
        }
    }

    /// For an agent that has a command for it. It takes seconds, so all its chats
    /// share the answer for a while.
    fn ask_limits(&mut self, sid: &str) {
        let kind = self.sessions.get(sid).map(|s| s.kind).filter(|kind| !kind.limits.is_empty());
        let Some((kind, program)) = kind.and_then(|kind| Some((kind, self.programs.get(kind.id)?.clone()))) else {
            return;
        };
        let known = self.plans.get(kind.id).cloned();
        if let Some((_, list)) = &known
            && let Some(session) = self.sessions.get_mut(sid)
            && session.limits != *list
        {
            session.limits = list.clone();
            self.emit_meta(sid);
        }
        if known.as_ref().is_some_and(|(asked, _)| asked.elapsed() < PLAN_AGE) {
            return;
        }
        self.plans.insert(kind.id, (Instant::now(), known.map(|(_, list)| list).unwrap_or_default()));
        let hub = self.hub.clone();
        tokio::spawn(async move {
            let mut command = tokio::process::Command::new(program);
            let asked = command.args(kind.limits).stdin(std::process::Stdio::null()).kill_on_drop(true).output();
            let Ok(Ok(said)) = tokio::time::timeout(Duration::from_secs(20), asked).await else { return };
            let said = serde_json::from_slice(&said.stdout).unwrap_or_default();
            hub.send(Msg::Limits { agent: kind.id, list: translate::limits_of_antigravity(&said) });
        });
    }

    /// The others say by themselves which levels their model has.
    fn ask_levels(&self, sid: &str) {
        let session = self.sessions.get(sid).filter(|s| s.speaks_pi());
        if let Some(process) = session.and_then(|s| s.process.as_ref()).filter(|p| p.live) {
            process.agent.write(&json!({"type": "get_available_thinking_levels", "id": "levels"}));
        }
    }

    fn count_changes(&self, sid: &str) {
        let Some(session) = self.sessions.get(sid).filter(|_| self.trusts(sid)) else { return };
        let (hub, sid, cwd) = (self.hub.clone(), sid.to_owned(), session.cwd.clone());
        tokio::task::spawn_blocking(move || {
            let totals = Repo::find(&cwd).and_then(|repo| repo.totals().ok()).unwrap_or_default();
            hub.send(Msg::Changed { sid, totals });
        });
    }

    /// The folder of a chat, or the project that a command names without one, and
    /// whether it is trusted.
    fn place_of(&mut self, sid: &str, command: &Value) -> Option<(PathBuf, bool)> {
        let folder = self.project_of(sid, command)?;
        let trusted = if sid.is_empty() { self.is_trusted(&folder) } else { self.trusts(sid) };
        Some((folder, trusted))
    }

    /// Work with git, outside the hub. Whatever changes something is answered
    /// with how things are afterwards.
    fn git_command(&mut self, conn: u64, sid: &str, command: Value) {
        let kind = text_of(&command, "type");
        let Some((cwd, trusted)) = self.place_of(sid, &command) else {
            let frame = json!({"type": "error", "cmd": kind, "id": command["id"], "sid": sid,
                "message": "no such session"});
            return self.send(conn, &frame);
        };
        if !trusted {
            self.ask_trust(sid);
            let frame = match kind {
                "changes" => json!({"type": "changes", "id": command["id"], "sid": sid, "scope": command["scope"],
                    "files": [], "isRepo": false}),
                _ => json!({"type": "error", "cmd": kind, "id": command["id"], "sid": sid,
                    "message": "say first whether you trust this folder"}),
            };
            return self.send(conn, &frame);
        }
        let (hub, sid, state) = (self.hub.clone(), sid.to_owned(), self.config.state_dir.clone());
        tokio::task::spawn_blocking(move || {
            let kind = text_of(&command, "type").to_owned();
            let id = command["id"].clone();
            // Whoever looks at the list sees it at once, and how the checks are a moment later.
            // One that waits for an answer by its number gets only the whole.
            if kind == "pulls"
                && id.is_null()
                && let Some(all) = Repo::find(&cwd).and_then(|repo| crate::pulls::list(repo.root(), false).ok())
            {
                let frame = json!({"type": "pulls", "sid": sid, "pulls": all, "soon": true});
                hub.send(Msg::Reply { conn, frame });
            }
            let outcome = match (kind.as_str(), Repo::find(&cwd)) {
                ("faces", Some(repo)) => {
                    Ok(crate::faces::of_history(repo.root(), &state, command["skip"].as_u64().unwrap_or(0)))
                }
                _ => run_git(&cwd, &sid, &kind, &command),
            };
            let frame = match outcome {
                Ok(mut frame) => {
                    for (key, value) in [("id", id), ("sid", json!(sid)), ("scope", command["scope"].clone())] {
                        frame[key] = value;
                    }
                    frame
                }
                Err(message) => json!({"type": "error", "cmd": kind, "id": id, "sid": sid, "message": message}),
            };
            hub.send(Msg::Reply { conn, frame });
            let totals = Repo::find(&cwd).and_then(|repo| repo.totals().ok()).unwrap_or_default();
            hub.send(Msg::Changed { sid, totals });
        });
    }

    /// Writes down a chat that its agent keeps where we cannot read it.
    fn save_chat(&mut self, sid: &str) {
        if let Some(session) = self.sessions.get_mut(sid) {
            let is_pi = session.is_pi();
            session.messages.forget_pictures(if is_pi { 6 } else { 40 }, !is_pi);
        }
        let Some(session) = self.sessions.get_mut(sid).filter(|s| !s.is_pi()) else { return };
        if session.messages.all().is_empty() {
            return;
        }
        if let Err(error) = self.chats.save(sid, session.head(), session.messages.all()) {
            log!("could not save chat {}: {error}", short(sid));
        }
        session.path = Some(self.chats.path(sid));
    }

    /// Has the agent tell a chat that so far is only known by name.
    fn fetch_chat(&mut self, sid: &str) {
        let listed = self.chats.get(sid).is_some_and(|head| head.is_listed_only);
        let Some(session) = self.sessions.get_mut(sid).filter(|s| listed && s.process.is_none()) else { return };
        session.note = Some(format!("Fetching this chat from {}…", session.kind.name));
        self.emit_meta(sid);
        if !self.ensure_process(sid) {
            self.fetched(sid);
        }
    }

    fn fetched(&mut self, sid: &str) {
        if let Some(session) = self.sessions.get_mut(sid).filter(|s| !s.busy) {
            session.note = None;
            self.emit_meta(sid);
            self.save_chat(sid);
        }
        self.go_on_waiting(sid);
    }

    /// Whether a command has to wait until the agent has told the chat, which it then does.
    fn needs_fetch(&mut self, sid: &str) -> bool {
        let listed = self.chats.get(sid).is_some_and(|head| head.is_listed_only);
        let Some(session) = self.sessions.get(sid).filter(|s| listed && s.messages.all().is_empty()) else {
            return false;
        };
        // One that runs is either at it, or had nothing to tell.
        session.process.is_none() && self.trusts(sid) || session.process.is_some() && session.note.is_some()
    }

    /// The agent told the chat, or ended before it did.
    fn go_on_waiting(&mut self, sid: &str) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        let (commands, others) = std::mem::take(&mut session.waiting)
            .into_iter()
            .partition::<Vec<_>, _>(|item| matches!(item, Waiting::Command { .. }));
        session.waiting = others;
        for item in commands {
            if let Waiting::Command { conn, mut command } = item {
                command["fetched"] = true.into();
                self.command(conn, command, true);
            }
        }
    }

    /// Hands a command to whatever runs the session, starting it if needed.
    fn write(&mut self, sid: &str, mut command: Value) -> bool {
        let is_prompt = string(&command, "type") == Some("prompt");
        if let Some(session) = self.sessions.get(sid)
            && let Some(terminal) = &session.terminal
        {
            if is_prompt {
                command["text"] = command["message"].take();
                // Otherwise `/commands`, skills and templates are only text.
                command["expandPromptTemplates"] = true.into();
                if session.turn_active {
                    command["mode"] = "steer".into();
                }
            }
            terminal.send(command);
            return true;
        }
        if !self.ensure_process(sid) {
            return false;
        }
        let Some(session) = self.sessions.get_mut(sid) else { return false };
        let Some(process) = &mut session.process else { return false };
        process.engaged = true;
        if !process.live || session.recording.is_some() {
            process.queued.push(command);
            return true;
        }
        if is_prompt && session.turn_active {
            command["streamingBehavior"] = "steer".into();
        } else if is_prompt {
            process.turn_watch += 1;
            let (run, watch) = (process.run, process.turn_watch);
            self.hub.after(TURN_START, Msg::TurnOverdue { sid: sid.to_owned(), run, watch, command: command.clone() });
        }
        process.agent.write(&command);
        true
    }

    fn turn_overdue(&mut self, sid: &str, run: u64, watch: u64, command: Value) {
        if self.process(sid, run).is_none_or(|p| p.turn_watch != watch) {
            return;
        }
        let Some(session) = self.sessions.get_mut(sid).filter(|s| s.busy && !s.turn_active) else { return };
        let retried = std::mem::replace(&mut session.turn_retried, true);
        self.kill(sid);
        if retried {
            log!("pi {}: turn never started after retry, giving up", short(sid));
            self.fail_turn(sid, "the agent did not start the turn");
        } else {
            log!("pi {}: turn did not start, retrying on a fresh process", short(sid));
            if !self.write(sid, command) {
                self.fail_turn(sid, "could not start the agent process");
            }
        }
    }

    fn fail_turn(&mut self, sid: &str, why: &str) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        session.busy = false;
        session.turn_active = false;
        session.note = None;
        session.outstanding.clear();
        session.problem = problems::explain(why);
        session.problem["title"] = "The message was not delivered".into();
        self.unreached.over(sid);
        self.toast(sid, &format!("Message not delivered: {why}. Try again."));
        self.emit_meta(sid);
        self.broadcast_status(sid, false);
        self.child_settled(sid);
    }

    fn agent_event(&mut self, sid: &str, event: Value) {
        let kind = string(&event, "type").unwrap_or_default();
        if kind == "response" {
            return self.agent_response(sid, &event);
        }
        let Some(session) = self.sessions.get_mut(sid) else { return };
        match kind {
            "ready" => return,
            "steps" => {
                session.steps = event["done"].as_u64().zip(event["all"].as_u64());
                return self.announce(sid);
            }
            "task_started" => return self.task_started(sid, &event),
            "task_output" => {
                use std::io::Write as _;
                let at = task_file(&self.config.state_dir, sid, text_of(&event, "task"));
                let file = std::fs::File::options().append(true).open(at);
                return drop(file.and_then(|mut file| file.write_all(text_of(&event, "text").as_bytes())));
            }
            "task_ended" => return self.task_ended(sid, &event),
            "agent_failed" => {
                let error = text_of(&event, "error").to_owned();
                log!("{} {}: {}", session.kind.id, short(sid), brief(&error));
                self.kill(sid);
                return self.fail_turn(sid, &error);
            }
            "can" => {
                self.catalogs.entry(session.kind.id).or_default().cannot = cannot(&event);
                return;
            }
            "limits" => {
                if let Some(plan) = string(&event, "plan") {
                    let catalog = self.catalogs.entry(session.kind.id).or_default();
                    if catalog.plan.as_deref() != Some(plan) {
                        catalog.plan = Some(plan.to_owned());
                        self.save_catalogs();
                    }
                }
                let Some(session) = self.sessions.get_mut(sid) else { return };
                session.limits = event["list"].as_array().cloned().unwrap_or_default();
                let limits = session.limits.clone();
                let Some(session) = self.sessions.get(sid) else { return };
                let (payer, name) = self.payer(session);
                self.limits_said(&payer, &name, &limits);
                return self.emit_meta(sid);
            }
            "usage" => {
                if let Some(cost) = event["cost"].as_f64() {
                    self.used.cost(session.kind.id, session.usage["cost"].as_f64(), cost);
                }
                // Agents tell the parts at different times.
                for key in ["used", "size", "cost"].into_iter().filter(|key| !event[*key].is_null()) {
                    session.usage[key] = event[key].clone();
                }
                return self.emit_meta(sid);
            }
            "state_changed" => {
                let data = &event["data"];
                session.native = string(data, "native").map(str::to_owned).or(session.native.take());
                if let Some(level) = data.get("thinkingLevel") {
                    session.thinking = level.as_str().map(str::to_owned);
                }
                session.model = model_choice(&data["model"], session.kind.id).unwrap_or(session.model.take());
                return self.emit_meta(sid);
            }
            "past_prompt" => {
                let mut prompt = ChatMessage::new(format!("h{}", session.messages.all().len()), Role::User);
                prompt.text = tive_proto::typed(text_of(&event, "text")).to_owned();
                session.preview = session.preview.take().or_else(|| owned(&brief(&prompt.text)));
                let op = session.messages.upsert(prompt);
                return self.emit(sid, op);
            }
            "dialog_closed" => {
                // One of several questions has the number of it behind that.
                let shown = text_of(&session.dialog, "id");
                if shown.split('#').next() == event["id"].as_str() {
                    session.dialog = Value::Null;
                    self.emit_meta(sid);
                    self.announce(sid);
                }
                return;
            }
            "agent_start" => {
                session.turn_retried = false;
                session.turn_active = true;
                session.was_stopped = false;
                session.steps = None;
                session.busy = true;
                session.note = None;
                session.problem = Value::Null;
                session.mtime = now_ms();
                self.emit_meta(sid);
                if self.marks.cut_off.remove(sid) {
                    self.save_marks();
                }
                return self.broadcast_status(sid, false);
            }
            "agent_settled" => {
                session.fork = None;
                session.turn_active = false;
                session.busy = false;
                session.note = None;
                session.dialog = Value::Null;
                session.outstanding.clear();
                session.mtime = now_ms();
                session.used = Instant::now();
                for op in session.messages.apply(&event) {
                    self.emit(sid, op);
                }
                if let Some(session) = self.sessions.get_mut(sid).filter(|s| s.preview.is_none()) {
                    session.preview = session.messages.first_prompt();
                }
                if self.sessions.get(sid).is_some_and(|s| s.outdated) {
                    self.kill(sid);
                }
                self.emit_meta(sid);
                self.turn_ended(sid);
                // Whoever hears that it is done may rely on it being kept.
                self.save_chat(sid);
                // The mark of it comes a moment later; until then the last one says busy.
                if self.live_file(sid).exists() {
                    std::fs::write(self.live_file(sid).with_extension("done"), "").ok();
                }
                self.broadcast_status(sid, true);
                self.ask_usage(sid);
                self.schedule_scan();
                self.child_settled(sid);
                if self.sessions.get(sid).is_some_and(|s| !s.queue_held) {
                    self.send_queued(sid, None);
                }
                return;
            }
            "session_info_changed" => {
                // The one that started it gave it a name for the user.
                if self.marks.children.contains_key(sid) && session.name.is_some() {
                    return;
                }
                session.name = string(&event, "name").map(str::to_owned).or(session.name.take());
                self.emit_meta(sid);
                self.save_chat(sid);
                return self.schedule_scan();
            }
            "extension_ui_request" => return self.dialog(sid, &event),
            // A provider can back off for a long time. A toast is missed by
            // anyone not looking, and "busy with no output" reads as broken.
            "auto_retry_start" => {
                let error = string(&event, "errorMessage").unwrap_or("provider error");
                let error: String = error.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(140).collect();
                let attempt = event["attempt"].as_u64().filter(|a| *a > 0).map(|attempt| {
                    let of = event["maxAttempts"].as_u64().map_or_else(|| "?".into(), |m| m.to_string());
                    format!(" ({attempt}/{of})")
                });
                let wait = (event["delayMs"].as_f64().unwrap_or(0.) / 1000.).round();
                let wait = if wait > 0. { format!(" in {wait}s") } else { String::new() };
                session.note = Some(format!("Provider busy, retrying{}{wait}: {error}", attempt.unwrap_or_default()));
                self.emit_meta(sid);
            }
            "compaction_start" => {
                session.busy = true;
                session.note = Some("Compacting the conversation…".into());
                self.emit_meta(sid);
                self.broadcast_status(sid, false);
            }
            "compaction_end" => {
                session.busy = session.turn_active;
                session.note = None;
                self.emit_meta(sid);
                self.broadcast_status(sid, false);
            }
            // Of a message that failed, nothing else would be seen. The agent may try
            // again, which the next message shows.
            "message_end" if failure(&event["message"]).is_some() => {
                session.problem = problems::explain(failure(&event["message"]).unwrap_or_default());
                session.note = Some(format!("{}. Trying again…", text_of(&session.problem, "title")));
                self.emit_meta(sid);
            }
            "auto_retry_end" if event["success"] != true => {
                session.problem = problems::explain(string(&event, "finalError").unwrap_or("provider error"));
                session.note = None;
                self.emit_meta(sid);
            }
            "message_end" if string(&event["message"], "role") == Some("assistant") => session.problem = Value::Null,
            "auto_retry_end" | "message_start" | "message_update" if session.note.is_some() => {
                session.note = None;
                self.emit_meta(sid);
            }
            _ => {}
        }
        let Some(session) = self.sessions.get_mut(sid) else { return };
        for op in session.messages.apply(&event) {
            self.emit(sid, op);
        }
        self.announce(sid);
    }

    fn agent_response(&mut self, sid: &str, event: &Value) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        let agent = session.kind.id;
        let Some(process) = &mut session.process else { return };
        let id = string(event, "id").unwrap_or_default();
        let ok = event["success"] == true;
        let error = string(event, "error").unwrap_or("unknown error").to_owned();
        let data = &event["data"];
        if string(event, "command") == Some("get_state") {
            if ok {
                match string(data, "sessionFile") {
                    Some(file) if session.moved => session.native = Some(file.to_owned()),
                    file => session.path = file.map(PathBuf::from).or(session.path.take()),
                }
                session.native = string(data, "native").map(str::to_owned).or(session.native.take());
                session.name = string(data, "sessionName").and_then(owned).or(session.name.take());
                // Nothing is an answer too: this agent has no levels.
                if let Some(level) = data.get("thinkingLevel") {
                    session.thinking = level.as_str().map(str::to_owned);
                }
                if let Some(model) = model_choice(&data["model"], agent) {
                    let catalog = self.catalogs.entry(agent).or_default();
                    if catalog.default_model.is_null() {
                        catalog.default_model = model.clone();
                    }
                    session.model = model;
                }
            }
            if id == boot_id(process.run) && !std::mem::replace(&mut process.live, true) {
                if self.catalogs.get(agent).is_none_or(|c| c.models.is_empty()) {
                    for command in CATALOG_COMMANDS {
                        process.agent.write(&json!({"type": command, "id": command}));
                    }
                }
                // Rather not at all than without the limits it was given.
                if session.speaks_pi() && session.access(sid, &self.marks) != Access::Full && !session.asks_first() {
                    self.kill(sid);
                    return self.fail_turn(sid, "pi did not start in a way that lets it ask before it does something");
                }
                let Some(process) = self.sessions.get_mut(sid).and_then(|s| s.process.as_mut()) else { return };
                let queued = std::mem::take(&mut process.queued);
                if self.chats.get(sid).is_some_and(|head| head.is_listed_only) {
                    self.fetched(sid);
                }
                self.emit_meta(sid);
                for command in queued {
                    self.write(sid, command);
                }
                self.ask_levels(sid);
                return self.ask_usage(sid);
            }
            return self.emit_meta(sid);
        }
        match string(event, "command").unwrap_or_default() {
            "prompt" => {
                let command = session.outstanding.remove(id);
                if ok {
                    // An extension command did its work without starting a turn;
                    // waiting for one would end in running it again.
                    if data["disposition"] == "handled" && !session.turn_active {
                        process.turn_watch += 1;
                        session.busy = false;
                        self.emit_meta(sid);
                        self.broadcast_status(sid, false);
                    }
                    return;
                }
                let steered = command.as_ref().is_some_and(|c| c.get("streamingBehavior").is_some());
                if let Some(mut command) = command.filter(|_| !steered && error.to_lowercase().contains("stream")) {
                    // Raced a turn that started between our check and pi's.
                    command["streamingBehavior"] = "steer".into();
                    session.outstanding.insert(id.to_owned(), command.clone());
                    process.agent.write(&command);
                } else if session.turn_active {
                    self.toast(sid, &format!("The agent rejected the message: {error}"));
                } else {
                    self.fail_turn(sid, &error);
                }
            }
            "set_model" => {
                let change = process.model_changes.remove(id);
                if ok {
                    // Authoritative: the boot answer may have reported the old
                    // default while this change was still queued.
                    session.model = model_choice(data, agent).unwrap_or_else(|| session.model.take());
                } else {
                    if let Some((before, _)) = change.filter(|(_, requested)| *requested == session.model) {
                        session.model = before;
                    }
                    self.toast(sid, &format!("Model change failed: {error}"));
                }
                self.emit_meta(sid);
                if ok {
                    // Another model can have other levels, and then takes the nearest.
                    self.ask_levels(sid);
                    self.write(sid, json!({"type": "get_state", "id": "thinking"}));
                }
            }
            "get_session_stats" if ok => {
                let context = &data["contextUsage"];
                let used = context["tokens"].as_u64().filter(|used| *used > 0);
                if let Some(cost) = data["cost"].as_f64().filter(|_| session.usage["cost"].is_number()) {
                    self.used.cost(session.kind.id, session.usage["cost"].as_f64(), cost);
                }
                session.usage = json!({"used": used, "size": context["contextWindow"], "cost": data["cost"]});
                self.emit_meta(sid);
            }
            "get_session_stats" => {}
            "compact" if !ok => self.toast(sid, &format!("Could not compact: {error}")),
            "set_thinking_level" => {
                if !ok {
                    self.toast(sid, &format!("Thinking level change failed: {error}"));
                }
                // It settles for the nearest level its model has, without saying so.
                self.write(sid, json!({"type": "get_state", "id": "thinking"}));
            }
            "get_available_thinking_levels" if ok => {
                session.thinking_levels = data["levels"].as_array().cloned();
                self.emit_meta(sid);
                // Those of all its chats are the ones of its default model.
                if self.catalogs.get(agent).is_none_or(|c| c.thinking_levels.is_empty())
                    && self.absorb_catalog(agent, event)
                {
                    self.save_catalogs();
                    self.broadcast(&self.catalog_frame());
                }
            }
            _ => {
                if self.absorb_catalog(agent, event) {
                    self.save_catalogs();
                    self.broadcast(&self.catalog_frame());
                }
            }
        }
    }

    /// What an agent is told of Tive, and of the others it can ask. One that
    /// another agent started asks nobody: they would pass a task around.
    fn guide(&self, sid: &str) -> String {
        let Some(kind) = self.sessions.get(sid).map(|session| session.kind) else { return String::new() };
        if self.marks.parent(sid).is_some() {
            return format!("{} {}", crate::cli::GUIDE, crate::cli::ALONE);
        }
        let is_ready = |other: &&'static Kind| {
            let problem = self.catalogs.get(other.id).is_some_and(|catalog| catalog.problem.is_some());
            other.id != kind.id && self.programs.contains_key(other.id) && !problem
        };
        let others = kinds().into_iter().filter(is_ready).map(|other| match self.can(other) {
            "" => other.id.to_owned(),
            can => format!("{} ({can})", other.id),
        });
        let others: Vec<_> = others.collect();
        let can = match self.can(kind) {
            "" => String::new(),
            can => format!("; you are {}, which {can} itself", kind.id),
        };
        if others.is_empty() {
            return crate::cli::GUIDE.to_owned();
        }
        format!("{} {}{}{}{can}.", crate::cli::GUIDE, crate::cli::AGENTS, crate::cli::OTHERS, others.join(", "))
    }

    /// Codex says that it makes pictures on any plan, but has nothing to do it
    /// with on the one that is free.
    fn can(&self, kind: &Kind) -> &'static str {
        let is_free = self.catalogs.get(kind.id).is_some_and(|catalog| catalog.plan.as_deref() == Some("free"));
        if is_free { "" } else { kind.can }
    }

    /// Every chat of pi says what it is about to do. What the user allowed is
    /// answered right here.
    fn pi_asks(&mut self, sid: &str, id: &str, wanted: &Value) {
        const ONCE: &str = "Allow once";
        let Some(session) = self.sessions.get_mut(sid) else { return };
        let (tool, path, command) = (text_of(wanted, "tool"), string(wanted, "path"), string(wanted, "command"));
        let is_edit = wanted["isOfPi"] == true && matches!(tool, "edit" | "write");
        let launch = Launch {
            cwd: session.cwd.to_string_lossy().into_owned(),
            access: session.access(sid, &self.marks),
            ..Launch::default()
        };
        let files: Vec<_> = path.into_iter().filter(|_| is_edit).collect();
        let is_ours = tool == "bash" && command.is_some_and(translate::is_ours);
        if is_ours || launch.allows(false, &files) {
            if let Some(process) = &session.process {
                process.agent.write(&json!({"type": "extension_ui_response", "id": id, "value": ONCE}));
            }
            return;
        }
        let title = match tool {
            _ if is_edit => "Change this file?".to_owned(),
            "bash" => "Run this command?".to_owned(),
            _ => format!("Use {tool}?"),
        };
        session.dialog = json!({"id": id, "method": "select", "title": title, "prefill": "",
            "message": command.or(path).unwrap_or(tool), "options": [ONCE, "Don't allow"]});
        self.emit_meta(sid);
        self.announce(sid);
    }

    /// Only chats of pi are kept here; others have it with them.
    fn limit(&mut self, sid: &str, access: Access) {
        match access {
            Access::Full => drop(self.marks.limits.remove(sid)),
            _ => drop(self.marks.limits.insert(sid.to_owned(), access.name().to_owned())),
        }
        self.save_marks();
    }

    fn dialog(&mut self, sid: &str, event: &Value) {
        let method = string(event, "method").unwrap_or_default();
        let message = text_of(event, "message");
        let (method, title) = match method {
            "select" => ("select", "Choose"),
            "confirm" => ("confirm", "Confirm"),
            "input" | "editor" => ("input", "Input"),
            "notify" if !message.is_empty() => return self.toast(sid, message),
            "setStatus" if event["statusKey"] == "tive-asks" => {
                if let Some(process) = self.sessions.get_mut(sid).and_then(|s| s.process.as_mut()) {
                    process.asks = true;
                }
                return;
            }
            _ => return,
        };
        let title = string(event, "title").unwrap_or(title);
        let id = event["id"].as_str().map_or_else(|| event["id"].to_string(), str::to_owned);
        if let Some(wanted) = title.strip_prefix("tive-asks ") {
            return self.pi_asks(sid, &id, &serde_json::from_str(wanted).unwrap_or_default());
        }
        let options: Vec<_> =
            event["options"].as_array().into_iter().flatten().filter(|o| o.is_string()).cloned().collect();
        let Some(session) = self.sessions.get_mut(sid) else { return };
        session.dialog = json!({"id": id, "method": method, "title": title, "message": message,
            "options": options, "prefill": text_of(event, "prefill")});
        self.emit_meta(sid);
        self.announce(sid);
    }

    fn sweep(&mut self) {
        let mut idle = Vec::new();
        let mut abandoned = Vec::new();
        for (sid, session) in &mut self.sessions {
            let unused = session.used.elapsed();
            let resting = session.viewers.is_empty() && !session.busy;
            if resting
                && session.is_draft()
                && session.queue.is_empty()
                && session.origin.is_null()
                && session.created.elapsed() > DRAFT_TTL
            {
                abandoned.push(sid.clone());
            } else if !session.busy
                // They would end with it.
                && session.tasks.is_empty()
                && unused > self.config.process_idle
                && session.process.as_ref().is_some_and(|p| p.queued.is_empty())
            {
                idle.push(sid.clone());
            } else if resting && session.process.is_none() && session.terminal.is_none() && unused > TRANSCRIPT_TTL {
                session.messages.replace(Vec::new());
                session.loaded = false;
            }
        }
        for sid in idle {
            log!("sweeper: idle pi {}", short(&sid));
            self.kill(&sid);
        }
        if !abandoned.is_empty() {
            self.sessions.retain(|sid, _| !abandoned.contains(sid));
            self.publish_health();
            self.schedule_scan();
        }
    }

    // --- model catalog ---

    /// Asks agents what they offer, one after the other, with a throwaway
    /// process each. pi every time; the others keep a list of chats that this
    /// would add to, so only when what we know is old, or on request.
    fn probe_catalogs(&mut self, all: bool) {
        self.to_probe = kinds()
            .into_iter()
            .rev()
            .filter(|kind| self.programs.contains_key(kind.id))
            .filter(|kind| {
                let asked = self.catalogs.get(kind.id).map_or(0, |c| if c.problem.is_some() { 0 } else { c.asked });
                all || kind.id == "pi" || now_ms() - asked > CATALOG_AGE
            })
            .map(|kind| kind.id)
            .collect();
        self.probe_next();
    }

    fn probe_next(&mut self) {
        // It lists models and chats, for which any folder does.
        let trusted = self.is_trusted(&self.config.cwd);
        let folder = if trusted { self.config.cwd.clone() } else { self.config.state_dir.clone() };
        if self.probe.is_some() {
            return;
        }
        let Some(agent) = self.to_probe.pop() else { return };
        let Some(program) = self.programs.get(agent).cloned() else { return self.probe_next() };
        let hub = self.hub.clone();
        let launch = Launch {
            kind: translate::kind(agent),
            sid: uuid::Uuid::new_v4().to_string(),
            cwd: folder.to_string_lossy().into_owned(),
            was_answered: false,
            native: None,
            model: None,
            thinking: None,
            access: Access::default(),
            replay: false,
            tools: json!([]),
            fork: None,
            guide: String::new(),
        };
        let is_pi = launch.kind.protocol == Protocol::Pi;
        let args = if is_pi { ["--mode", "rpc", "--no-session"].map(String::from).to_vec() } else { launch.args() };
        let spawn = Spawn {
            program: &program,
            args: &args,
            env: launch.env(),
            cwd: &folder,
            state: &self.config.state_dir,
            translator: launch.translator(),
        };
        match Agent::spawn(spawn, move |output| hub.send(Msg::CatalogProbe { agent, output })) {
            Ok(process) => {
                for command in CATALOG_COMMANDS.into_iter().filter(|_| is_pi).chain(["get_state"]) {
                    process.write(&json!({"type": command, "id": command}));
                }
                self.probe = Some((agent, process));
                self.hub.after(PROBE_TIME, Msg::ProbeOverdue(agent));
            }
            Err(error) => {
                log!("cannot run {}: {error}", program.display());
                self.probe_next();
            }
        }
    }

    fn probed(&mut self, agent: &'static str) {
        self.probe = None;
        self.catalogs.entry(agent).or_default().asked = now_ms();
        self.save_catalogs();
        self.broadcast(&self.catalog_frame());
        self.probe_next();
    }

    /// Lists chats that were had with an agent elsewhere.
    fn found_chats(&mut self, agent: &str, found: Vec<Value>) {
        for chat in found {
            let Some(native) = string(&chat, "native")
                .filter(|native| !self.chats.knows(agent, native) && !self.marks.left.contains(*native))
            else {
                continue;
            };
            let (cwd, mtime) = (text_of(&chat, "cwd"), chat["mtime"].as_i64().unwrap_or(0));
            let title = brief(text_of(&chat, "title"));
            // OpenCode calls a chat this until something is said in it.
            let is_empty = title.is_empty() || title.starts_with("New session - ");
            if cwd.is_empty() || is_empty || now_ms() - mtime > FOUND_AGE {
                continue;
            }
            let head = Head {
                agent: agent.into(),
                native: Some(native.into()),
                // The same folder by one name, however it was reached.
                cwd: crate::config::real(Path::new(cwd)).unwrap_or_else(|_| cwd.into()),
                preview: Some(title),
                mtime,
                is_listed_only: true,
                ..Head::default()
            };
            let sid = uuid::Uuid::new_v4().to_string();
            if let Err(error) = self.chats.save(&sid, head, &[]) {
                log!("could not save a chat of {agent}: {error}");
            }
        }
        self.broadcast_list();
    }

    fn save_catalogs(&self) {
        let body = json!(self.catalogs).to_string();
        if let Err(error) = write_private(&self.config.state_dir.join("catalogs.json"), body.as_bytes()) {
            log!("could not save the model lists: {error}");
        }
    }

    fn absorb_catalog(&mut self, agent: &'static str, event: &Value) -> bool {
        if event["success"] != true {
            return false;
        }
        let catalog = self.catalogs.entry(agent).or_default();
        let list = |key: &str| event["data"][key].as_array().cloned();
        match string(event, "command") {
            Some("get_available_models") => {
                let Some(models) = list("models").or_else(|| list("available")) else { return false };
                let models = models.iter().filter_map(|m| model_choice(m, agent)).filter(|m| !is_blocked(m)).collect();
                if catalog.models == models {
                    return false;
                }
                catalog.models = models;
            }
            Some("get_available_thinking_levels") => {
                let Some(levels) = list("levels") else { return false };
                catalog.thinking_levels = levels.into_iter().filter(Value::is_string).collect();
            }
            Some("get_commands") => {
                let Some(commands) = list("commands") else { return false };
                let mut commands: Vec<_> = commands
                    .iter()
                    .filter_map(|c| {
                        Some((string(c, "name")?.to_owned(), text_of(c, "description"), string(c, "source")))
                    })
                    .collect();
                commands.sort();
                catalog.commands = commands
                    .into_iter()
                    .map(|(name, description, source)| {
                        json!({"name": name, "description": description, "source": source.unwrap_or("command")})
                    })
                    .collect();
                // Its own, which it does not list.
                let reload = "Load extensions, skills and settings again";
                catalog.commands.push(json!({"name": "reload", "description": reload, "source": "command"}));
            }
            _ => return false,
        }
        true
    }

    // --- terminal attachments ---

    fn attach(&mut self, sid: String, id: u64, hello: &Value, terminal: crate::attach::Terminal) {
        let pid = hello["pid"].as_i64();
        let reject = |code: Option<&str>, reason: String| {
            // Dropping the sender afterwards hangs up.
            terminal.send(json!({"type": "attach_rejected", "code": code, "reason": reason})).ok();
        };
        if !self.ensure_session(&sid) {
            self.sessions.insert(sid.clone(), Session::new(self.config.cwd.clone()));
        }
        // An agent started only because someone looked at the chat steps aside.
        // After a restart of the bridge it often comes before the terminal.
        if self.sessions.get(&sid).and_then(|s| s.process.as_ref()).is_some_and(|p| !p.engaged) {
            log!("attach {}: the terminal takes over from an unused pi", short(&sid));
            self.kill(&sid);
        }
        let Some(session) = self.sessions.get_mut(&sid) else { return };
        if session.process.is_some() {
            return reject(None, "bridge already runs an agent process for this session".into());
        }
        if let Some(holder) = &session.terminal {
            // Two terminals can have the same session open; the first keeps it.
            // Replacing it would have them evict each other forever.
            if let Some(held) = holder.pid.filter(|held| Some(*held) != pid && crate::lock::process_exists(*held)) {
                return reject(
                    Some("already_attached"),
                    format!("another terminal (pid {held}) is attached to this session"),
                );
            }
            log!("attach {}: replacing stale attachment", short(&sid));
        }
        session.path = session.path.take().or_else(|| string(hello, "path").and_then(owned).map(PathBuf::from));
        if let Some(cwd) = string(hello, "cwd").filter(|c| !c.is_empty()) {
            session.cwd = cwd.into();
        }
        session.busy = hello["busy"] == true;
        session.turn_active = session.busy;
        session.note = None;
        session.terminal = Some(Terminal { id, pid, sender: terminal });
        session.waiting.push(Waiting::Attached(id));
        if !session.loading {
            self.load(&sid);
        }
    }

    fn attached(&mut self, sid: &str, id: u64) {
        let Some(terminal) = self.sessions.get(sid).and_then(|s| s.terminal.as_ref()).filter(|t| t.id == id) else {
            return;
        };
        terminal.send(json!({"type": "attached"}));
        log!("attach {}: terminal session attached (pid {})", short(sid), terminal.pid.unwrap_or_default());
        self.emit_meta(sid);
        self.broadcast_status(sid, false);
        self.schedule_scan();
    }

    fn terminal_message(&mut self, sid: &str, id: u64, message: Value) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        if session.terminal.as_ref().is_none_or(|t| t.id != id) {
            return;
        }
        if session.loading {
            return session.waiting.push(Waiting::Terminal { id, message });
        }
        match string(&message, "type") {
            Some("event") if string(&message["event"], "type") == Some("terminal_user_message") => {
                let event = &message["event"];
                let images = event["images"].as_array().into_iter().flatten();
                let mut prompt = ChatMessage::new(format!("t{:x}_{}", now_ms(), session.seq), Role::User);
                prompt.text = text_of(event, "text").trim().to_owned();
                prompt.attachments = images.filter_map(|i| inline(i, "image", text_of(i, "mimeType"), false)).collect();
                if !prompt.text.is_empty() || !prompt.attachments.is_empty() {
                    self.turn_begins(sid);
                    self.show_prompt(sid, prompt);
                    self.schedule_scan();
                }
            }
            Some("event") => {
                if let Some(event) = message.get("event") {
                    self.agent_event(sid, event.clone());
                }
            }
            Some("ack") if message["ok"] == false => {
                let error = string(&message, "error").unwrap_or("unknown error");
                self.toast(sid, &format!("The terminal did not take it: {error}"));
                self.no_turn(sid, &message);
            }
            // A command did its work without a turn.
            Some("ack") if message["handled"] == true => self.no_turn(sid, &message),
            _ => {}
        }
    }

    /// The chat looked busy from the moment something was sent; nothing follows.
    fn no_turn(&mut self, sid: &str, ack: &Value) {
        let was_prompt = text_of(ack, "id").starts_with("p_");
        if let Some(session) = self.sessions.get_mut(sid).filter(|s| was_prompt && s.busy && !s.turn_active) {
            session.busy = false;
            self.emit_meta(sid);
            self.broadcast_status(sid, false);
        }
    }

    fn detached(&mut self, sid: &str, id: u64) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        if session.terminal.take_if(|t| t.id == id).is_none() {
            return;
        }
        let was_busy = std::mem::take(&mut session.busy);
        session.turn_active = false;
        session.note = Some(
            "TiveCode disconnected from the terminal session; reopen this chat to reconnect if pi is still running."
                .into(),
        );
        // The terminal may keep writing the file; the next open reads it again.
        session.loaded = false;
        self.emit_meta(sid);
        if was_busy {
            self.broadcast_status(sid, false);
        }
        self.schedule_scan();
        log!("attach {}: terminal session detached", short(sid));
    }

    /// Shows a prompt to every viewer, before the agent has seen it.
    fn show_prompt(&mut self, sid: &str, prompt: ChatMessage) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        session.preview = session.preview.take().or_else(|| owned(&prompt.text).map(|t| t.chars().take(120).collect()));
        session.mtime = now_ms();
        session.used = Instant::now();
        let op = session.messages.upsert(prompt);
        self.emit(sid, op);
    }

    // --- schedules ---

    /// `more` is what it was waiting for, to be told below its prompt.
    fn run_schedule(&mut self, id: &str, reason: Reason, more: Option<&str>) -> Value {
        let sessions = &self.sessions;
        let busy = |sid: &str| sessions.get(sid).is_some_and(|s| s.busy);
        if let Some(why) = self.schedules.refusal(id, reason, busy) {
            if reason != Reason::Manual {
                self.broadcast_schedules();
            }
            return json!({"skipped": why});
        }
        let Some(mut schedule) = self.schedules.get(id).cloned() else { return Value::Null };
        if let Some(more) = more {
            schedule.prompt += &format!("\n\n{more}");
        }
        let sid = uuid::Uuid::new_v4().to_string();
        let folder = schedule.cwd.as_ref().map_or_else(|| self.config.cwd.clone(), PathBuf::from);
        let trusted = self.is_trusted(&folder);
        let started = trusted && self.start_scheduled(&sid, &schedule);
        log!("schedule \"{}\": {}", schedule.name, if started { "started" } else { "could not start" });
        let why = if trusted {
            "could not start the agent process"
        } else {
            "its folder is not trusted; open a chat in it first"
        };
        let error = (!started).then(|| why.to_owned());
        let status = if started { "ok" } else { "failed" };
        self.schedules.record(id, status, started.then(|| sid.clone()), error.clone());
        self.broadcast_schedules();
        json!({"sid": started.then_some(sid), "error": error})
    }

    fn start_scheduled(&mut self, sid: &str, schedule: &Schedule) -> bool {
        let cwd = schedule.cwd.as_ref().map(PathBuf::from).filter(|c| c.is_dir());
        let mut session = Session::new(cwd.unwrap_or_else(|| self.config.cwd.clone()));
        let agent = schedule.model.as_ref().and_then(|model| string(model, "agent")).unwrap_or("pi");
        session.kind = translate::kind(agent);
        session.model = schedule.model.clone().unwrap_or_else(|| self.default_model(agent));
        session.thinking = schedule.thinking_level.clone();
        session.origin = json!({"kind": "schedule", "id": schedule.id, "name": schedule.name});
        session.name = Some(schedule.name.clone());
        session.loaded = true;
        session.busy = true;
        self.sessions.insert(sid.to_owned(), session);
        // Named in pi too, so the chat keeps its name on disk.
        self.write(sid, json!({"type": "set_session_name", "name": schedule.name, "id": "name"}));
        let mut prompt = ChatMessage::new(format!("u_{}", short(sid)), Role::User);
        prompt.text = schedule.prompt.clone();
        self.show_prompt(sid, prompt);
        self.turn_begins(sid);
        if !self.prompt(sid, "p_schedule", &schedule.prompt, Vec::new()) {
            self.sessions.remove(sid);
            return false;
        }
        self.broadcast_status(sid, false);
        self.schedule_scan();
        true
    }

    fn broadcast_schedules(&self) {
        self.broadcast(&json!({"type": "schedules", "schedules": self.schedules.wire(self.config.port)}));
    }

    fn prompt(&mut self, sid: &str, id: &str, message: &str, images: Vec<Value>) -> bool {
        let mut command = json!({"type": "prompt", "id": id, "message": message});
        if !images.is_empty() {
            command["images"] = images.into();
        }
        if let Some(session) = self.sessions.get_mut(sid) {
            if let Some(carried) = session.carried.take() {
                // The translators know whether their agent needs it.
                match session.speaks_pi() {
                    true => command["message"] = format!("{carried}\n\n{message}").into(),
                    false => command["carried"] = carried.into(),
                }
            }
            session.outstanding.insert(id.to_owned(), command.clone());
        }
        self.write(sid, command)
    }

    fn save_marks(&mut self) {
        let body = json!(self.marks).to_string();
        if let Err(error) = write_private(&self.config.state_dir.join("marks.json"), body.as_bytes()) {
            log!("could not save pinned chats: {error}");
        }
        self.broadcast_list();
    }

    /// Every listed chat with its file, latest first.
    fn sources(&self) -> Vec<search::Source> {
        let files = self.index.iter().map(|(sid, info)| (info.mtime, (sid.clone(), info.path.clone(), true)));
        let chats = self.chats.iter().filter(|(_, head)| !head.is_listed_only);
        let chats = chats.map(|(sid, head)| (head.mtime, (sid.clone(), self.chats.path(sid), false)));
        // Too new for the index.
        let open = self.sessions.iter().filter(|(sid, s)| s.is_pi() && !self.index.contains_key(*sid));
        let open = open.filter_map(|(sid, s)| Some((s.mtime, (sid.clone(), s.path.clone()?, true))));
        let mut all: Vec<_> =
            files.chain(chats).chain(open).filter(|(_, (sid, ..))| !self.hidden.contains(sid)).collect();
        all.sort_by_key(|(mtime, _)| std::cmp::Reverse(*mtime));
        all.into_iter().map(|(_, source)| source).collect()
    }

    fn default_model(&self, agent: &str) -> Value {
        self.catalogs.get(agent).map(|c| c.default_model.clone()).unwrap_or_default()
    }

    // --- client commands ---

    /// `replayed` marks a command that waited for its transcript to load.
    fn command(&mut self, conn: u64, mut command: Value, replayed: bool) {
        // First of all, so that nothing else ever has it in hand.
        if command["type"] == "secret_give" {
            return self.secret_given(conn, command);
        }
        if let Some(native) = command["native"].as_str().filter(|_| text_of(&command, "sid").is_empty()) {
            let Some(sid) = self.chat_of(native, Path::new(text_of(&command, "cwd"))) else {
                let why = "cannot tell which chat this is; run it from the folder of the project";
                let kind = &command["type"];
                return self.send(conn, &json!({"type": "error", "cmd": kind, "id": command["id"], "message": why}));
            };
            command["sid"] = sid.into();
        }
        // One id, also for whoever calls a block what a layout does.
        if !text_of(&command, "type").starts_with("layout") && command["block"].is_string() {
            command["block"] = kinds::bare(text_of(&command, "block")).into();
        }
        let kind = text_of(&command, "type");
        let id = command["id"].clone();
        let sid = text_of(&command, "sid").to_owned();
        // The layout is about a project, not a chat, and works with no app open.
        if matches!(kind, "layouts" | "layout" | "layout_set" | "layout_op" | "tab_to") {
            return self.layout_command(conn, &sid, &command);
        }
        // What is about a chat that another asks for needs that one.
        let about = text_of(&command, "block").to_owned();
        let is_other = self.shells.has(&about)
            || self.board.has(&about)
            || self.quiets.has(&about)
            || self.pages.has(&about)
            || self.plugins.has(&about)
            || kind == "block_call";
        let about = if !about.is_empty() && !is_other { about } else { sid.clone() };
        let error = |message: &str| {
            json!({"type": "error", "cmd": kind, "id": id, "sid": command["sid"],
                "localId": command["localId"], "message": message})
        };
        if self.api_command(conn, &command)
            || self.client_command(conn, &command)
            || self.returns_command(conn, &command)
            || self.costs_command(conn, &command)
            || self.quiet_command(conn, &command)
            || self.prompt_command(conn, &command)
            || self.comment_command(conn, &command)
            || self.watch_command(conn, &command)
            || self.compare_command(conn, &command)
            || self.update_command(conn, &command)
            || self.kit_command(conn, &command)
            || self.look_command(conn, &command)
            || self.scratch_command(conn, &command)
            || self.moving_command(conn, &command)
            || self.settings_command(conn, &command)
            || self.secret_command(conn, &command)
            || self.roster_command(conn, &command)
            || self.used_command(conn, &command)
            || self.account_command(conn, &command)
        {
            return;
        }
        if self.far_asked(conn, &sid, &command)
            || self.holds_tool(conn, &sid, &command)
            || self.board_command(conn, &command)
            || self.saved_command(conn, &command)
            || self.app_command(conn, &command)
        {
            return;
        }
        let needs_session = matches!(
            kind,
            "set_cwd"
                | "prompt"
                | "compact"
                | "set_model"
                | "set_thinking"
                | "set_access"
                | "set_session_name"
                | "notice_answer"
                | "history"
                | "blob"
                | "hand_over"
                | "start_beside"
                | "unqueue"
                | "send_queued"
                | "branch"
                | "find"
                | "merge"
                | "remove_worktree"
                | "set_worktree"
                | "discard"
                | "undo_turn"
                | "going_back"
                | "go_back"
                | "bring_back"
                | "version"
                | "commit"
                | "push"
                | "pull_request"
                | "pull"
                | "pull_merge"
                | "pull_task"
                | "conflict_task"
        ) || GIT_PARTS.contains(&kind);
        let is_block = !text_of(&command, "block").is_empty();
        if (needs_session || is_block && about != sid) && !self.ensure_session(&about) {
            return self.send(conn, &error("no such session"));
        }
        let needs_transcript = matches!(
            kind,
            "prompt"
                | "history"
                | "hand_over"
                | "branch"
                | "send_queued"
                | "find"
                | "start_beside"
                | "going_back"
                | "go_back"
                | "bring_back"
                | "version"
                | "pull_task"
        ) || (matches!(kind, "block_text" | "block_tell") && about != sid)
            || (kind == "open" && !sid.is_empty());
        if needs_transcript {
            if kind == "open" {
                let limit = command["limit"].as_u64();
                if let Some(connection) = self.connections.get_mut(&conn) {
                    // The user moved on while we read the file.
                    if replayed && connection.viewing.as_deref() != Some(&*sid) {
                        return;
                    }
                    connection.paged = limit.is_some();
                }
                self.set_viewing(conn, Some(&sid));
                if !self.ensure_session(&sid) {
                    self.set_viewing(conn, None);
                    return self.send(conn, &error("no such session"));
                }
            }
            if self.needs_load(&about) {
                if let Some(session) = self.sessions.get_mut(&about) {
                    session.waiting.push(Waiting::Command { conn, command });
                }
                return;
            }
        }
        if self.block_command(conn, &sid, &command) {
            return;
        }
        if self.back_command(conn, &sid, &command) {
            return;
        }
        match kind {
            "ping" => self.send(conn, &json!({"type": "pong", "id": id})),
            "layouts" => self.send(conn, &self.layouts.wire()),
            "open" if sid.is_empty() => self.set_viewing(conn, None),
            "open" => {
                // Before this client counts as a viewer: the snapshot already has it.
                self.flush(&sid);
                let Some(session) = self.sessions.get_mut(&sid) else { return };
                session.viewers.insert(conn);
                session.used = Instant::now();
                // Reading it here is reading it everywhere.
                self.read(&sid);
                let limit = command["limit"].as_u64().map(|l| l as usize);
                let snapshot = self.snapshot(&sid, limit);
                self.send(conn, &snapshot);
                self.send(conn, &self.comments.wire(&sid));
                if self.trusts(&sid) {
                    self.fetch_chat(&sid);
                    self.count_changes(&sid);
                } else {
                    self.ask_trust(&sid);
                }
            }
            // Someone is typing: have the agent up by the time they are done.
            // Not before, as each one takes about 150 MB.
            "warm" => {
                if self.sessions.get(&sid).is_some_and(|s| s.process.is_none() && s.has_file()) {
                    self.ensure_process(&sid);
                }
            }
            "history" => {
                let all = self.sessions.get(&sid).map(|s| s.messages.all()).unwrap_or_default();
                let end = command["before"].as_u64().map_or(all.len(), |b| all.len().min(b as usize));
                let start = end.saturating_sub(command["limit"].as_u64().map_or(DEFAULT_PAGE, |l| l as usize));
                let page = json!({"type": "history", "id": id, "sid": sid, "start": start, "total": all.len(),
                    "messages": all[start..end].iter().map(light).collect::<Value>()});
                self.send(conn, &page);
            }
            "blob" => {
                let blob = text_of(&command, "blob").to_owned();
                let Some(session) = self.sessions.get(&sid) else { return self.send(conn, &error("no such session")) };
                let known = blob.rsplit_once('/').and_then(|(message, _)| session.messages.get(message));
                let known = known.and_then(|message| message.attachments.iter().find(|a| a.blob == blob)).cloned();
                let (hub, cwd, path) = (self.hub.clone(), session.cwd.clone(), session.path.clone());
                let is_pi = session.is_pi();
                let most = command["most"].as_u64().map(|most| most.clamp(64, 8000) as u32);
                tokio::task::spawn_blocking(move || {
                    let found = match blob.strip_prefix("picture/").and_then(|rest| rest.split_once('/')) {
                        Some((_, named)) => {
                            let home = named.strip_prefix("~/").zip(std::env::home_dir());
                            let at = home.map_or_else(|| cwd.join(named), |(rest, home)| home.join(rest));
                            crate::files::any_picture(&at).map(|(mime, data)| (mime.to_owned(), data))
                        }
                        None => known.and_then(|known| {
                            let data = Some(known.data.clone()).filter(|data| !data.is_empty());
                            let data = data.or_else(|| read_picture(path.as_deref()?, &known, is_pi))?;
                            Some((known.mime_type, data))
                        }),
                    };
                    // Without data, it is not there any more.
                    let (mime, data) = found.unwrap_or_default();
                    let small = most.and_then(|most| crate::files::shrunk(&mime, &data, most));
                    let (mime, data) = small.unwrap_or((mime, data));
                    let frame =
                        json!({"type": "blob", "id": id, "sid": sid, "blob": blob, "mimeType": mime, "data": data});
                    hub.send(Msg::Reply { conn, frame });
                });
            }
            "new" => {
                let requested = self.folder_for(text_of(&command, "cwd")).unwrap_or_default();
                let cwd = if requested.is_dir() { requested } else { self.config.cwd.clone() };
                let sid = uuid::Uuid::new_v4().to_string();
                let mut session = Session::new(cwd);
                let agent = string(&command, "agent").filter(|id| self.programs.contains_key(id));
                let first = || kinds().into_iter().map(|kind| kind.id).find(|id| self.programs.contains_key(id));
                let agent = agent.or_else(first).unwrap_or("pi");
                session.kind = translate::kind(agent);
                let model = command.get("model").filter(|m| m["modelId"].is_string()).cloned();
                session.model = model.unwrap_or_else(|| self.default_model(agent));
                session.access = string(&command, "access").and_then(Access::parse).unwrap_or_default();
                session.thinking = string(&command, "thinking").map(str::to_owned);
                session.wants_copy = command["worktree"] == true;
                session.loaded = true;
                session.viewers.insert(conn);
                let limit = string(&command, "access").and_then(Access::parse).filter(|_| session.speaks_pi());
                self.sessions.insert(sid.clone(), session);
                if let Some(limit) = limit.filter(|limit| *limit != Access::Full) {
                    self.limit(&sid, limit);
                }
                self.set_viewing(conn, Some(&sid));
                self.send(conn, &json!({"type": "created", "id": id, "localId": command["localId"], "sid": sid}));
                let snapshot = self.snapshot(&sid, None);
                self.send(conn, &snapshot);
                self.count_changes(&sid);
                // Booting now makes the first message instant.
                self.ensure_process(&sid);
                self.schedule_scan();
            }
            "set_cwd" => {
                let wanted = text_of(&command, "cwd");
                let requested = match self.folder_for(wanted) {
                    Ok(folder) => folder,
                    Err(why) => return self.send(conn, &error(&why)),
                };
                let Some(session) = self.sessions.get_mut(&sid) else { return };
                let cwd = session.cwd.join(requested);
                if wanted.is_empty() || !cwd.is_dir() {
                    return self.send(conn, &error(&format!("not a directory: {wanted}")));
                }
                if !session.is_draft() {
                    let why = "a chat's folder is fixed once it has messages; start a new chat";
                    return self.send(conn, &error(why));
                }
                if session.cwd != cwd {
                    // The agent binds its folder at start.
                    session.cwd = cwd;
                    if session.asks(TRUST) {
                        session.dialog = Value::Null;
                    }
                    self.kill(&sid);
                    self.count_changes(&sid);
                    self.ensure_process(&sid);
                    self.schedule_scan();
                }
                self.emit_meta(&sid);
            }
            "prompt" => self.client_prompt(conn, &sid, &command),
            "abort" => {
                let mut busy = false;
                if let Some(session) = self.sessions.get_mut(&sid) {
                    self.unreached.over(&sid);
                    session.outstanding.clear();
                    session.queue_held = true;
                    session.was_stopped = session.busy;
                    if let Some(terminal) = &session.terminal {
                        terminal.send(json!({"type": "abort", "id": id}));
                    } else {
                        if let Some(process) = &mut session.process {
                            process.queued.retain(|c| string(c, "type") != Some("prompt"));
                            process.turn_watch += 1;
                            if process.live {
                                process.agent.write(&json!({"type": "abort"}));
                            }
                        }
                        if !session.turn_active {
                            session.busy = false;
                            self.emit_meta(&sid);
                            self.broadcast_status(&sid, false);
                        }
                    }
                    busy = self.sessions.get(&sid).is_some_and(|s| s.busy);
                }
                self.send(conn, &json!({"type": "aborted", "id": id, "sid": command["sid"], "busy": busy}));
            }
            "set_model" => {
                let (provider, model) = (text_of(&command, "provider"), text_of(&command, "modelId"));
                let label = string(&command, "label").filter(|l| !l.is_empty()).unwrap_or(model);
                let Some(session) = self.sessions.get_mut(&sid) else { return };
                let agent = string(&command, "agent").unwrap_or(session.kind.id);
                if agent != session.kind.id {
                    if !self.programs.contains_key(agent) {
                        return self.send(conn, &error("that agent is not installed"));
                    }
                    if !session.is_draft() {
                        let done = self.change_agent(&sid, translate::kind(agent));
                        if let Err(why) = done {
                            return self.send(conn, &error(&why));
                        }
                    }
                    let Some(session) = self.sessions.get_mut(&sid) else { return };
                    session.kind = translate::kind(agent);
                    session.native = None;
                    session.thinking = None;
                    self.kill(&sid);
                }
                let agent = translate::kind(agent).id;
                let mut choice = json!({"agent": agent, "provider": provider, "modelId": model, "label": label});
                if model.is_empty() || is_blocked(&choice) {
                    return;
                }
                let empty = Vec::new();
                let models = self.catalogs.get(agent).map_or(&empty, |c| &c.models);
                let known = models.iter().find(|m| m["modelId"] == model && m["provider"] == provider).cloned();
                if known.is_none() && !models.is_empty() {
                    self.send(conn, &error(&format!("Model is no longer available: {provider}/{model}")));
                    // Corrects a client that already shows its choice.
                    return self.emit_meta(&sid);
                }
                choice = known.unwrap_or(choice);
                let Some(session) = self.sessions.get_mut(&sid) else { return };
                if session.terminal.is_some() {
                    return self.send(conn, &error("change the model in the terminal running this session"));
                }
                let before = std::mem::replace(&mut session.model, choice.clone());
                if let Some(process) = &mut session.process {
                    let change = format!("model_{}", now_ms());
                    process.model_changes.insert(change.clone(), (before, choice));
                    self.write(
                        &sid,
                        json!({"type": "set_model", "provider": provider, "modelId": model, "id": change}),
                    );
                } else {
                    session.pending_model = Some(model_argument(provider, model));
                }
                self.emit_meta(&sid);
            }
            "set_thinking" => {
                let Some(level) = string(&command, "level") else { return };
                let Some(session) = self.sessions.get_mut(&sid) else { return };
                if session.terminal.is_some() {
                    return self.send(conn, &error("change the thinking level in the terminal running this session"));
                }
                session.thinking = Some(level.to_owned());
                if session.kind.protocol == Protocol::Claude {
                    // It only takes this on when it starts.
                    session.outdated = session.process.is_some();
                    if session.outdated && !session.busy {
                        self.kill(&sid);
                    }
                } else if session.process.is_some() {
                    self.write(&sid, json!({"type": "set_thinking_level", "level": level, "id": "thinking"}));
                } else {
                    session.pending_thinking = Some(level.to_owned());
                }
                self.emit_meta(&sid);
            }
            "unqueue" => {
                if let Some(session) = self.sessions.get_mut(&sid) {
                    session.queue.retain(|prompt| prompt["localId"] != command["message"]);
                    self.queue_changed(&sid);
                }
            }
            "set_worktree" => {
                let Some(session) = self.sessions.get_mut(&sid).filter(|s| s.is_draft()) else { return };
                session.wants_copy = command["on"] == true;
                self.emit_meta(&sid);
            }
            // The copy a chat worked in is no longer needed.
            "remove_worktree" => {
                let Some(session) = self.sessions.get(&sid) else { return };
                if session.busy {
                    return self.send(conn, &error("stop the agent first"));
                }
                let cwd = session.cwd.clone();
                self.kill(&sid);
                match self.worktrees.remove(&cwd) {
                    Ok(()) => {
                        self.marks.archived.insert(sid.clone());
                        self.save_marks();
                        self.toast(&sid, "Removed the copy and put the chat away");
                    }
                    Err(message) => self.send(conn, &error(&format!("Kept the copy: {message}"))),
                }
            }
            "merge" => {
                let Some(session) = self.sessions.get(&sid) else { return };
                let Some(tree) = self.worktrees.get(&session.cwd).cloned() else {
                    return self.send(conn, &error("this chat works in the project itself"));
                };
                let hub = self.hub.clone();
                tokio::task::spawn_blocking(move || {
                    let merged = Repo::find(&tree.project).ok_or_else(|| "the project is gone".to_owned());
                    let frame = match merged.and_then(|repo| repo.merge(&tree.branch)) {
                        Ok(into) => json!({"type": "merged", "id": id, "sid": sid, "into": into}),
                        Err(message) => json!({"type": "error", "cmd": "merge", "id": id, "sid": sid,
                            "message": format!("Could not merge: {message}")}),
                    };
                    hub.send(Msg::Reply { conn, frame });
                });
            }
            // Now, even in the middle of a turn.
            "send_queued" => self.send_queued(&sid, string(&command, "message")),
            "branch" if command["fetched"] != true && self.needs_fetch(&sid) => {
                if let Some(session) = self.sessions.get_mut(&sid) {
                    session.waiting.push(Waiting::Command { conn, command });
                }
                self.fetch_chat(&sid);
            }
            "branch" => {
                if let Err(message) = self.branch(conn, &sid, &command) {
                    self.send(conn, &error(&message));
                }
            }
            "files" => {
                let Some((cwd, trusted)) = self.place_of(&sid, &command) else {
                    return self.send(conn, &error("no such session"));
                };
                let (hub, query) = (self.hub.clone(), text_of(&command, "query").to_owned());
                tokio::task::spawn_blocking(move || {
                    let files = crate::files::find(&cwd, &query, trusted);
                    let frame = json!({"type": "files", "id": id, "sid": sid, "query": query, "files": files});
                    hub.send(Msg::Reply { conn, frame });
                });
            }
            "list_files" | "read_file" | "fetch_file" | "write_file" => {
                let Some((cwd, trusted)) = self.place_of(&sid, &command) else {
                    return self.send(conn, &error("no such session"));
                };
                let hub = self.hub.clone();
                let kind = kind.to_owned();
                tokio::task::spawn_blocking(move || {
                    let path = text_of(&command, "path");
                    let done = match &*kind {
                        "list_files" => crate::files::entries(&cwd, path, trusted),
                        "read_file" => crate::files::read(&cwd, path, command["byAddress"] == true),
                        "fetch_file" => crate::files::part(&cwd, path, command["from"].as_u64().unwrap_or(0)),
                        _ => {
                            let read_at =
                                (command["anyway"] != true).then(|| command["modified"].as_u64().unwrap_or(0));
                            crate::files::write(&cwd, path, text_of(&command, "text"), read_at)
                        }
                    };
                    let mut frame = done.unwrap_or_else(|why| json!({"path": path, "problem": why.to_string()}));
                    frame["type"] = match &*kind {
                        "list_files" => "folder",
                        "read_file" => "file",
                        "fetch_file" => "file_part",
                        _ => "file_saved",
                    }
                    .into();
                    frame["id"] = id;
                    frame["sid"] = sid.into();
                    hub.send(Msg::Reply { conn, frame });
                });
            }
            "servers" => {
                let Some(cwd) = self.project_of(&sid, &command).or_else(|| Some(self.config.cwd.clone())) else {
                    return;
                };
                let (hub, id) = (self.hub.clone(), id.clone());
                tokio::task::spawn_blocking(move || {
                    let mut frame = crate::servers::list(&cwd);
                    // Apps take only what is about the chat they show.
                    (frame["id"], frame["sid"]) = (id, sid.into());
                    hub.send(Msg::Reply { conn, frame });
                });
            }
            "terminals" => self.send(conn, &self.shells.wire()),
            "project" => {
                let folder = self.project_of(&sid, &command);
                self.send(conn, &json!({"type": "project", "id": id, "folder": folder}));
            }
            // What someone looks at in an app, for agents of that project that ask.
            "looking_at" => {
                if let Some(folder) = self.project_of(&sid, &command) {
                    self.looked_at.insert(folder, json!({"path": command["path"], "lines": command["lines"]}));
                }
            }
            "selected" => {
                let folder = self.project_of(&sid, &command);
                let mut frame = folder.as_ref().and_then(|folder| self.looked_at.get(folder)).cloned();
                let frame = frame.get_or_insert_with(|| json!({"path": null, "lines": null}));
                (frame["type"], frame["id"], frame["folder"]) = ("selected".into(), id, json!(folder));
                let frame = frame.take();
                self.send(conn, &frame);
            }
            // Where the browser finds a page of a project, which it does not get as a file.
            "page_file" => {
                let project = self
                    .project_of(&sid, &command)
                    .filter(|_| self.connections.get(&conn).is_some_and(|connection| connection.local));
                let found = match project {
                    Some(project) => self.sites.address(&project, Path::new(text_of(&command, "path"))),
                    None => Err(anyhow::anyhow!("only on the computer itself, in a project")),
                };
                let answer = match found {
                    Ok(address) => json!({"type": "page_file", "id": id, "address": address}),
                    Err(why) => json!({"type": "error", "cmd": "page_file", "id": id, "message": format!("{why:#}")}),
                };
                self.send(conn, &answer);
            }
            // An app that has a browser, and lets agents use it or not.
            "browser_host" => {
                let on = command["on"] == true;
                let Some(connection) = self.connections.get_mut(&conn).filter(|connection| connection.local) else {
                    return;
                };
                connection.has_browser = on;
                connection.draws = command["draws"] == true;
                // An app without a browser of its own still says what is wanted.
                let allowed = command["allowed"].as_bool().unwrap_or(on);
                if self.marks.no_browsing == allowed {
                    self.marks.no_browsing = !allowed;
                    self.save_marks();
                }
            }
            // From `tive`, for the app; and its answer.
            "browser" => {
                let is_local = self.connections.get(&conn).is_some_and(|connection| connection.local);
                let host = self.connections.iter().filter(|(_, c)| c.has_browser).map(|(id, _)| *id).max();
                if !is_local {
                    return self.send(conn, &error("only on the computer itself"));
                }
                if self.marks.no_browsing {
                    return self.send(conn, &error("the settings of Tive do not let agents use the browser"));
                }
                self.show_on_phone(&command);
                let folder = self.project_of(&sid, &command);
                let Some(host) = host else {
                    // No app has one: ours does it.
                    let folder = folder.map(|folder| folder.to_string_lossy().into_owned());
                    let by = Some(sid.clone()).filter(|sid| !sid.is_empty());
                    return self.pages.ask(crate::pages::Ask { conn, folder, by, command });
                };
                let mut ask = command.clone();
                (ask["type"], ask["from"], ask["folder"]) = ("browser_ask".into(), conn.into(), json!(folder));
                self.send(host, &ask);
            }
            "browser_answer" => {
                let asked = self.connections.get(&conn).is_some_and(|connection| connection.has_browser);
                if let Some(from) = command["from"].as_u64().filter(|_| asked) {
                    self.send(from, &command);
                }
            }
            // Whether the pages of a project share the sign-ins of all others.
            "page_profile" => {
                if let Some(folder) = self.project_of(&sid, &command) {
                    self.pages.set_own(&folder.to_string_lossy(), command["own"] == true);
                }
            }
            "pages" => {
                let mut wire = self.pages.wire();
                wire["id"] = id;
                self.send(conn, &wire);
            }
            "page_open" | "page_view" | "page_got" | "page_leave" | "page_go" | "page_input" | "page_close"
            | "page_point" | "page_answer" => {
                let folder = (kind == "page_open").then(|| self.project_of(&sid, &command)).flatten();
                let folder = folder.map(|folder| folder.to_string_lossy().into_owned());
                self.pages.ask(crate::pages::Ask { conn, folder, by: None, command });
            }
            "plugin_picture" => {
                let folder = self.project_of(&sid, &command);
                let is_trusted = folder.as_ref().is_some_and(|folder| self.is_trusted(folder));
                let folder = folder.map(|folder| folder.to_string_lossy().into_owned());
                let mut command = command;
                command["host"] = json!(self.connections.iter().filter(|(_, c)| c.draws).map(|(id, _)| *id).max());
                let by = Some(sid.clone()).filter(|sid| !sid.is_empty());
                self.plugins.ask(crate::plugins::Ask { conn, folder, is_trusted, by, command });
            }
            "plugins" | "views" | "plugin_set" | "plugin_restart" | "plugin_remove" | "plugin_get" | "plugin_new"
            | "plugin_add" | "plugin_update" | "plugin_back" | "plugin_pack" | "plugin_list" | "plugin_log"
            | "plugin_gallery" | "plugin_call" | "opener_set" | "view_open" | "open_file" | "plugin_shared"
            | "plugin_share" | "plugin_undo" | "picture_answer" | "plugin_health" | "plugin_check" | "view_undo"
            | "view_look" | "view_leave" | "view_close" | "view_reopen" | "view_text" | "view_event" | "view_rows" => {
                let folder = self.project_of(&sid, &command);
                let is_trusted = folder.as_ref().is_some_and(|folder| self.is_trusted(folder));
                let folder = folder.map(|folder| folder.to_string_lossy().into_owned());
                let by = Some(sid.clone()).filter(|sid| !sid.is_empty());
                self.plugins.ask(crate::plugins::Ask { conn, folder, is_trusted, by, command });
            }
            "terminal_new" => {
                let Some(cwd) = self.project_of(&sid, &command) else {
                    return self.send(conn, &error("no such project"));
                };
                match self.shells.start(&cwd, &command, &sid) {
                    Ok(terminal) => {
                        self.terminals_changed();
                        self.send(
                            conn,
                            &json!({"type": "terminal_started", "id": id, "sid": sid, "terminal": terminal}),
                        );
                    }
                    Err(why) => self.send(conn, &error(&format!("Could not start a terminal: {why}"))),
                }
            }
            "terminal_image" => {
                let picture = self.shells.picture(text_of(&command, "terminal"), text_of(&command, "picture"));
                // Without `data`, it is gone.
                self.send(
                    conn,
                    &json!({"type": "terminal_image", "id": id, "terminal": command["terminal"], "picture": command["picture"],
                        "data": picture.map(|picture| base64::Engine::encode(&base64::prelude::BASE64_STANDARD, picture))}),
                );
            }
            "terminal_says" | "terminal_notice" => {
                if let Err(why) = self.program_command(conn, &command) {
                    self.send(conn, &error(&why));
                }
            }
            "terminal_picture" => {
                let (folder, hub) = (self.config.state_dir.join("pasted"), self.hub.clone());
                tokio::task::spawn_blocking(move || {
                    let path = crate::files::keep_picture(&folder, &command).map_err(|why| why.to_string());
                    hub.send(Msg::Pasted {
                        conn,
                        command: json!({"id": command["id"], "terminal": command["terminal"],
                        "marked": command["marked"]}),
                        path,
                    });
                });
            }
            "terminal_view" | "terminal_take" | "terminal_leave" | "terminal_got" | "terminal_input"
            | "terminal_resize" | "terminal_close" | "terminal_reopen" | "terminal_split" | "terminal_rename"
            | "terminal_text" | "terminal_type" | "terminal_clear" => {
                let terminal = text_of(&command, "terminal");
                let mut frames = Vec::new();
                match kind {
                    "terminal_view" => {
                        let shown = self.shells.view(terminal, conn);
                        // One that only glances at it leaves it as large as it is.
                        frames = match command["columns"].is_u64() {
                            true => self.shells.resize(terminal, conn, &command),
                            false => self.shells.size_for(terminal, conn),
                        };
                        frames.extend(shown);
                    }
                    "terminal_leave" => frames = self.shells.leave(terminal, conn),
                    "terminal_got" => frames = self.shells.got(terminal, conn),
                    "terminal_take" => frames = self.shells.take_over(terminal, conn),
                    "terminal_input" => {
                        frames = self.shells.take_over(terminal, conn);
                        self.shells.input(terminal, text_of(&command, "data"));
                        if self.shells.heard(terminal) {
                            self.broadcast(&self.shells.wire());
                        }
                    }
                    "terminal_resize" => frames = self.shells.resize(terminal, conn, &command),
                    "terminal_split" => {
                        let split = command["split"].as_u64().unwrap_or_default() as usize;
                        self.shells.resize_split(split, command["ratio"].as_f64().unwrap_or(0.5));
                        return self.terminals_changed();
                    }
                    "terminal_rename" => {
                        self.shells.rename(terminal, text_of(&command, "name"));
                        return self.terminals_changed();
                    }
                    "terminal_text" => {
                        let Some(text) = self.shells.render(terminal, &command) else {
                            return self.send(conn, &error("there is no such terminal"));
                        };
                        return self.send(conn, &json!({"type": "terminal_text", "id": id, "text": text}));
                    }
                    "terminal_clear" => {
                        let Some(shown) = self.shells.clear(terminal, command["reset"] == true) else {
                            return self.send(conn, &error("there is no such terminal"));
                        };
                        self.send(conn, &json!({"type": "terminal_cleared", "id": id, "terminal": terminal}));
                        frames = shown;
                    }
                    "terminal_type" => {
                        if !self.shells.write(terminal, text_of(&command, "text").as_bytes()) {
                            return self.send(conn, &error("there is no such terminal"));
                        }
                        return self.send(conn, &json!({"type": "typed", "id": id}));
                    }
                    "terminal_reopen" => {
                        if !self.shells.reopen(terminal) {
                            return self.send(conn, &error("that terminal has ended"));
                        }
                        self.terminals_changed();
                        return self.send(conn, &json!({"type": "terminal_started", "id": id, "terminal": terminal}));
                    }
                    // Someone closed it by hand, and may not have meant to. What an agent
                    // follows there is ended by the agent, and does not come back.
                    "terminal_close"
                        if command["undo"] == true
                            && !self.left.shows(terminal)
                            && !self.sessions.values().any(|s| s.tasks.values().any(|shown| shown == terminal)) =>
                    {
                        let Some(name) = self.shells.put_away(terminal) else { return };
                        self.terminals_changed();
                        self.send(
                            conn,
                            &json!({"type": "terminal_closed", "id": id, "terminal": terminal, "name": name}),
                        );
                        let hub = self.hub.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(crate::shells::undo_time() + Duration::from_millis(50)).await;
                            hub.send(Msg::ClosedOver);
                        });
                    }
                    _ => {
                        // The agent hears of it, and ends what is shown there.
                        for (sid, session) in &mut self.sessions {
                            let task = session.tasks.iter().find(|(_, shown)| *shown == terminal);
                            if let Some(task) = task.map(|(task, _)| task.clone()) {
                                session.tasks.remove(&task);
                                std::fs::remove_file(task_file(&self.config.state_dir, sid, &task)).ok();
                                if let Some(process) = &session.process {
                                    process.agent.write(&json!({"type": "stop_task", "task": task}));
                                }
                            }
                        }
                        self.end_left(terminal);
                        if self.shells.close(terminal) {
                            self.terminals_changed();
                        }
                        // `tive` waits for the word that it is done.
                        self.send(conn, &json!({"type": "terminal_closed", "id": id, "terminal": terminal}));
                    }
                }
                self.send_sizes(frames);
            }
            _ if GIT_PARTS.contains(&kind) => self.git_command(conn, &sid, command),
            "changes" | "diff" | "discard" | "undo_turn" | "commit" | "push" | "pull_request" | "pull"
            | "pull_merge" | "issues" => {
                self.git_command(conn, &sid, command);
            }
            // Agents that could be added, and adding one by its entry there or by a command.
            "agent_registry" => {
                let hub = self.hub.clone();
                tokio::spawn(async move {
                    let frame = match crate::added::registry().await {
                        Ok(agents) => json!({"type": "agent_registry", "id": id, "agents": agents}),
                        Err(why) => json!({"type": "agent_registry", "id": id, "agents": [], "problem": why}),
                    };
                    hub.send(Msg::Reply { conn, frame });
                });
            }
            "agent_add" => {
                let state = &self.config.state_dir;
                let made = match string(&command, "command") {
                    Some(line) => crate::added::add_command(state, line, text_of(&command, "name")),
                    None => crate::added::add_listed(state, &command["entry"]),
                };
                let kind = match made {
                    Ok(kind) => kind,
                    Err(why) => return self.send(conn, &error(&why)),
                };
                self.programs.extend(program(&self.config, kind).map(|path| (kind.id, path)));
                self.catalogs.insert(kind.id, Catalog::default());
                self.send(conn, &json!({"type": "agent_added", "id": id, "agent": kind.id, "name": kind.name}));
                self.broadcast(&self.catalog_frame());
                self.to_probe.push(kind.id);
                self.probe_next();
            }
            "agent_remove" => {
                let agent = text_of(&command, "agent");
                if let Err(why) = crate::added::remove(&self.config.state_dir, agent) {
                    return self.send(conn, &error(&why));
                }
                self.broadcast(&self.catalog_frame());
            }
            // What is wrong with a pull request, for the agent to see to.
            "pull_task" => {
                let text = crate::pulls::task(&command["pull"], text_of(&command, "about"));
                let local = uuid::Uuid::new_v4().to_string();
                let prompt = json!({"type": "prompt", "sid": sid, "text": text, "localId": local, "whenDone": true,
                    "from": command["from"]});
                self.client_prompt(conn, &sid, &prompt);
            }
            // The same for what does not fit together.
            "conflict_task" => {
                let Some(session) = self.sessions.get(&sid).filter(|_| self.trusts(&sid)) else { return };
                let (hub, cwd, from) = (self.hub.clone(), session.cwd.clone(), command["from"].clone());
                tokio::task::spawn_blocking(move || {
                    let task = Repo::find(&cwd).ok_or("this folder is not a git repository".to_owned());
                    let message = match task.and_then(|repo| repo.conflict_task()) {
                        Ok(text) => {
                            let local = uuid::Uuid::new_v4().to_string();
                            let command = json!({"type": "prompt", "sid": sid, "text": text, "localId": local,
                                "whenDone": true, "from": from});
                            return hub.send(Msg::Command { conn, command });
                        }
                        Err(why) => why,
                    };
                    let frame =
                        json!({"type": "error", "cmd": "conflict_task", "id": id, "sid": sid, "message": message});
                    hub.send(Msg::Reply { conn, frame });
                });
            }
            "set_access" => {
                let Some(access) = Access::parse(text_of(&command, "access")) else { return };
                let Some(session) = self.sessions.get_mut(&sid) else { return };
                if session.speaks_pi() {
                    // One that a bridge before this one started does not ask yet.
                    session.outdated |= session.process.is_some() && !session.asks_first();
                    let starts_over = session.outdated && !session.busy;
                    self.limit(&sid, access);
                    if starts_over {
                        self.kill(&sid);
                    }
                    return self.emit_meta(&sid);
                }
                session.access = access;
                if let Some(process) = &session.process {
                    process.agent.write(&json!({"type": "set_access", "access": access.name()}));
                }
                self.emit_meta(&sid);
                self.save_chat(&sid);
            }
            // Goes on with another agent, which is told what happened so far.
            "hand_over" => {
                let agent = text_of(&command, "agent");
                if !self.programs.contains_key(agent) {
                    return self.send(conn, &error("that agent is not installed"));
                }
                let Some(old) = self.sessions.get(&sid) else { return };
                let mut session = Session::new(old.cwd.clone());
                session.kind = translate::kind(agent);
                let model = command.get("model").filter(|m| m["modelId"].is_string()).cloned();
                session.model = model.unwrap_or_else(|| self.default_model(agent));
                session.carried = Some(retell(old.kind, old.messages.all(), Place::Other));
                session.carried_from = Some(old.title().map_or_else(|| "another chat".into(), brief));
                session.name = old.title().map(brief);
                // The limits of the old one go on; a pi without any has none to pass on.
                let access = old.access(&sid, &self.marks);
                let has_limits = !old.speaks_pi() || access != Access::Full;
                session.access = if has_limits { access } else { Access::default() };
                let limit = (has_limits && session.speaks_pi() && access != Access::Full).then_some(access);
                session.loaded = true;
                session.viewers.insert(conn);
                let sid = uuid::Uuid::new_v4().to_string();
                self.sessions.insert(sid.clone(), session);
                if let Some(limit) = limit {
                    self.limit(&sid, limit);
                }
                self.set_viewing(conn, Some(&sid));
                self.send(conn, &json!({"type": "created", "id": id, "localId": command["localId"], "sid": sid}));
                let snapshot = self.snapshot(&sid, None);
                self.send(conn, &snapshot);
                self.schedule_scan();
            }
            "compact" => {
                let Some(session) = self.sessions.get(&sid) else { return };
                if session.busy {
                    return self.send(conn, &error("wait for the agent to finish, or stop it first"));
                }
                let mut compact = json!({"type": "compact", "id": "compact"});
                if let Some(focus) = string(&command, "instructions").filter(|i| !i.is_empty()) {
                    compact["customInstructions"] = focus.into();
                }
                self.write(&sid, compact);
            }
            "notice_answer" => self.notice_answer(conn, &sid, &command),
            "ui_response" if self.answered(&sid, &command) => {}
            "ui_response" => {
                let Some(session) = self.sessions.get_mut(&sid) else { return };
                let dialog = if id.is_null() { session.dialog["id"].clone() } else { id.clone() };
                let mut response = json!({"type": "extension_ui_response", "id": dialog});
                if command["confirmed"].is_boolean() && command["cancelled"] != true {
                    response["confirmed"] = command["confirmed"].clone();
                } else if command["value"].is_string() && command["cancelled"] != true {
                    response["value"] = command["value"].clone();
                } else {
                    response["cancelled"] = true.into();
                }
                if let Some(process) = session.process.as_ref().filter(|p| p.live) {
                    process.agent.write(&response);
                }
                if session.dialog["id"] == dialog {
                    session.dialog = Value::Null;
                    self.emit_meta(&sid);
                    self.announce(&sid);
                }
            }
            "set_session_name" => {
                let name: String = text_of(&command, "name").trim().chars().take(80).collect();
                if name.is_empty() {
                    return self.send(conn, &error("name required"));
                }
                self.name_chat(&sid, name);
            }
            "delete_session" => {
                if self.sessions.get(&sid).is_some_and(|s| s.busy) {
                    return self.send(conn, &error("stop the agent before closing this chat"));
                }
                for conn in self.sessions.get(&sid).map(|s| s.viewers.clone()).unwrap_or_default() {
                    self.set_viewing(conn, None);
                }
                let session = self.sessions.remove(&sid);
                self.comments.forget(&sid);
                self.unreached.over(&sid);
                if session.is_none_or(|s| s.has_file()) {
                    self.hide(&sid);
                }
                self.publish_health();
                self.send(conn, &json!({"type": "session_deleted", "id": id, "sid": sid}));
                self.schedule_scan();
            }
            // Who may come in is decided on this machine, not by a phone.
            "devices" | "pair" | "unpair" | "remove_device" | "device_rights"
                if !self.connections.get(&conn).is_some_and(|c| c.local) =>
            {
                self.send(conn, &error("only on the computer itself"));
            }
            "devices" => {
                let mut wire = self.remote.wire();
                wire["id"] = id;
                self.send(conn, &wire);
            }
            "pair" => {
                let (hub, remote) = (self.hub.clone(), self.remote.clone());
                tokio::spawn(async move {
                    let frame = match remote.offer().await {
                        Ok(link) => json!({"type": "pairing", "id": id, "link": link}),
                        Err(why) => json!({"type": "error", "cmd": "pair", "id": id,
                            "message": format!("Phones cannot connect: {why}")}),
                    };
                    hub.send(Msg::Reply { conn, frame });
                });
            }
            "unpair" => {
                self.remote.withdraw();
                if !id.is_null() {
                    self.send(conn, &json!({"type": "unpaired", "id": id}));
                }
            }
            "device_rights" => {
                let rights = serde_json::from_value(command["rights"].clone());
                match rights.map_err(|_| "say looks, chats or null for everything".to_owned()).and_then(|rights| {
                    self.remote.set_rights(text_of(&command, "device"), rights).map_err(str::to_owned)
                }) {
                    Ok(()) => self.hub.send(Msg::Devices),
                    Err(why) => return self.send(conn, &error(&why)),
                }
                if !id.is_null() {
                    self.send(conn, &json!({"type": "device_changed", "id": id}));
                }
            }
            "remove_device" => {
                self.remote.remove(text_of(&command, "device"));
                self.hub.send(Msg::Devices);
                if !id.is_null() {
                    self.send(conn, &json!({"type": "device_removed", "id": id}));
                }
            }
            "mark" => {
                if let Some(pinned) = command["pinned"].as_bool() {
                    self.marks.pinned.retain(|other| *other != sid);
                    if pinned {
                        self.marks.pinned.insert(0, sid.clone());
                    }
                }
                match command["archived"].as_bool() {
                    Some(true) => drop(self.marks.archived.insert(sid.clone())),
                    Some(false) => drop(self.marks.archived.remove(&sid)),
                    None => {}
                }
                self.mark_kept(&sid, &command);
                self.save_marks();
            }
            "search" => {
                let query = text_of(&command, "query").to_owned();
                let (hub, folder, sources) = (self.hub.clone(), self.config.state_dir.join("search"), self.sources());
                tokio::task::spawn_blocking(move || {
                    let answer = |found: Vec<Value>, complete: bool| {
                        let frame = json!({"type": "found", "id": id, "query": query, "chats": found,
                            "complete": complete});
                        hub.send(Msg::Reply { conn, frame });
                    };
                    // What is known at once, then what is new since.
                    answer(search::find(&folder, &sources, &query), false);
                    search::refresh(&folder, &sources);
                    answer(search::find(&folder, &sources, &query), true);
                });
            }
            // Where something is said in the open chat, by message number.
            "find" => {
                let query = text_of(&command, "query").to_lowercase();
                let all = self.sessions.get(&sid).map(|s| s.messages.all()).unwrap_or_default();
                let said = all.iter().enumerate().filter(|(_, m)| m.role != Role::Tool && !query.is_empty());
                let at: Vec<_> = said
                    .filter(|(_, message)| message.text.to_lowercase().contains(&query))
                    .map(|(ix, _)| ix)
                    .collect();
                self.send(conn, &json!({"type": "matches", "id": id, "sid": sid, "query": command["query"], "at": at}));
            }
            "list_sessions" => {
                let mut list = self.session_list();
                list["id"] = id;
                self.send(conn, &list);
            }
            "list_schedules" => {
                self.send(
                    conn,
                    &json!({"type": "schedules", "id": id, "schedules": self.schedules.wire(self.config.port)}),
                );
            }
            "save_schedule" => {
                let input = command.get("schedule").unwrap_or(&command);
                match self.schedules.put(input) {
                    Ok(schedule) => {
                        self.broadcast_schedules();
                        self.watch_triggers();
                        self.send(conn, &json!({"type": "schedule_saved", "id": id, "schedule": schedule}));
                    }
                    Err(problem) => self.send(conn, &error(&problem.to_string())),
                }
            }
            "delete_schedule" => {
                let schedule = string(&command, "scheduleId").unwrap_or(text_of(&command, "id"));
                let ok = self.schedules.remove(schedule);
                if ok {
                    self.broadcast_schedules();
                }
                self.send(conn, &json!({"type": "schedule_deleted", "id": id, "scheduleId": schedule, "ok": ok}));
            }
            "run_schedule" => {
                let schedule = text_of(&command, "scheduleId");
                if self.schedules.get(schedule).is_none() {
                    return self.send(conn, &error("no such schedule"));
                }
                let mut ran = self.run_schedule(schedule, Reason::Manual, None);
                ran["type"] = "schedule_ran".into();
                ran["id"] = id.clone();
                ran["scheduleId"] = schedule.into();
                self.send(conn, &ran);
            }
            "models" => {
                let mut catalog = self.catalog_frame();
                catalog["id"] = id.clone();
                self.send(conn, &catalog);
                if command["refresh"] == true {
                    let installed =
                        kinds().into_iter().filter_map(|kind| Some((kind.id, program(&self.config, kind)?)));
                    self.programs = installed.collect();
                    return self.probe_catalogs(true);
                }
                // Picks up providers configured since.
                let live = self.sessions.values().filter(|s| s.is_pi());
                let live = live.filter_map(|s| s.process.as_ref()).find(|p| p.live);
                if let Some(process) = live {
                    for command in CATALOG_COMMANDS {
                        process.agent.write(&json!({"type": command, "id": command}));
                    }
                }
            }
            "list_dir" => {
                let base = self.sessions.get(&sid).map_or(&self.config.cwd, |s| &s.cwd);
                let (hub, folder) = (self.hub.clone(), base.join(text_of(&command, "path")));
                // A Mac may ask its user first, and a far disk takes its time.
                tokio::task::spawn_blocking(move || hub.send(Msg::Reply { conn, frame: list_dir(&folder, &id) }));
            }
            "make_dir" => {
                let hub = self.hub.clone();
                tokio::task::spawn_blocking(move || {
                    let frame = match make_dir(Path::new(text_of(&command, "path")), text_of(&command, "name")) {
                        Ok(made) => {
                            let mut frame = list_dir(&made, &id);
                            frame["made"] = true.into();
                            frame
                        }
                        Err(why) => json!({"type": "dir_listing", "id": id, "problem": why}),
                    };
                    hub.send(Msg::Reply { conn, frame });
                });
            }
            "speech" | "speech_set" | "speech_download" | "speech_stop" | "speech_remove" | "speech_warm" => {
                tokio::spawn(self.speech.clone().command(conn, command));
            }
            // It lasts, and nobody waits for it here.
            "transcribe" => {
                let trusted = self.sessions.contains_key(&sid) && self.trusts(&sid);
                let project = self.sessions.get(&sid).map(|session| (session.cwd.clone(), trusted));
                let (hub, speech) = (self.hub.clone(), self.speech.clone());
                tokio::spawn(async move {
                    let mut frame = json!({"type": "transcribed", "id": id});
                    match speech.transcribe(&command, project).await {
                        Ok(text) => frame["text"] = text.into(),
                        Err(error) => frame["problem"] = format!("{error:#}").into(),
                    }
                    hub.send(Msg::Reply { conn, frame });
                });
            }
            // Sent by app versions from before the bridge owned chat state.
            "get_state"
            | "get_messages"
            | "switch_session"
            | "new_session"
            | "get_available_models"
            | "get_available_thinking_levels"
            | "get_commands"
            | "resume"
            | "park_session"
            | "restart_pi"
            | "transcribe_audio" => {}
            _ => self.send(conn, &error("unknown command")),
        }
    }

    fn client_prompt(&mut self, conn: u64, sid: &str, command: &Value) {
        let text = text_of(command, "text");
        let files: Vec<_> =
            command["attachments"].as_array().into_iter().flatten().filter(|a| a["data"].is_string()).collect();
        if text.trim().is_empty() && files.is_empty() {
            return;
        }
        // Text files are folded into the prompt; images go along natively.
        let mut message = text.to_owned();
        let mut images = Vec::new();
        for file in &files {
            let data = text_of(file, "data");
            if file["isText"] == true {
                let gap = if message.is_empty() { "" } else { "\n\n" };
                let name = string(file, "name").unwrap_or("file");
                message.push_str(&format!("{gap}--- {name} ---\n```\n{data}\n```"));
            } else {
                let mime = string(file, "mimeType").filter(|m| !m.is_empty()).unwrap_or("image/png");
                images.push(json!({"type": "image", "data": data, "mimeType": mime}));
            }
        }
        let is_blind = !images.is_empty() && self.sessions.get(sid).is_some_and(|s| s.model["blind"] == true);
        if is_blind {
            match string(command, "seen") {
                Some(seen) => message.push_str(&format!("\n\n{}{seen}", tive_proto::NOTICE)),
                // Another one looks first, and then this comes here again.
                None if self.look_first(conn, sid, command) => return,
                None => self.toast(sid, "This model cannot see pictures, and no other agent here can look for it"),
            }
            images.clear();
        }
        if let Some(note) = self.place_note(conn, sid, command) {
            message.push_str(&format!("\n\n{}{note}", tive_proto::NOTICE));
        }
        // The client's own id, so its optimistic copy and ours are the same row.
        let id = string(command, "localId").and_then(owned).unwrap_or_else(|| format!("u{:x}", now_ms()));
        let ack = json!({"type": "ack", "id": command["id"], "localId": command["localId"], "sid": sid});
        let is_known = self.sessions.get(sid).is_some_and(|s| s.messages.get(&id).is_some());
        if is_known && command["again"] != true {
            // Resent by a client that lost its connection before our answer.
            return self.send(conn, &ack);
        }
        let trusted = self.trusts(sid);
        if let Some(session) = self.sessions.get_mut(sid)
            && (!trusted || command["whenDone"] == true && session.busy)
        {
            if !session.queue.iter().any(|prompt| prompt["localId"] == *id) {
                let mut prompt = command.clone();
                prompt["localId"] = id.into();
                session.queue.push(prompt);
                session.queue_held = !trusted;
                self.queue_changed(sid);
            }
            if !trusted {
                self.ask_trust(sid);
                self.announce(sid);
            }
            return self.send(conn, &ack);
        }
        if let Some(session) = self.sessions.get_mut(sid)
            && std::mem::take(&mut session.wants_copy)
        {
            session.busy = true;
            session.note = Some("Making a copy of the project…".into());
            let (hub, project) = (self.hub.clone(), session.cwd.clone());
            let (folder, sid) = (self.worktrees.folder().to_owned(), sid.to_owned());
            self.emit_meta(&sid);
            let mut prompt = command.clone();
            prompt["localId"] = id.into();
            tokio::task::spawn_blocking(move || {
                let copy = worktrees::create(&folder, &project);
                hub.send(Msg::Copied { conn, sid, prompt, copy });
            });
            return;
        }
        // A terminal does it by itself; ours start over with the next message.
        if text.trim() == "/reload" && self.sessions.get(sid).is_some_and(|s| s.terminal.is_none()) {
            if self.sessions.get(sid).is_some_and(|s| s.busy) {
                self.toast(sid, "Wait for the agent to finish, or stop it first");
            } else {
                self.kill(sid);
                // The next message starts a new process, whoever still uses the old one.
                for kind in translate::KINDS.iter().filter(|kind| kind.is_shared()) {
                    crate::shared::renew(&self.config.state_dir, kind.id);
                }
                self.toast(sid, "Reloaded");
            }
            return self.send(conn, &ack);
        }
        if !is_known {
            self.show_prompt(sid, shown(&id, command));
        }
        if let Some(session) = self.sessions.get_mut(sid) {
            // What is said meanwhile does not start it anew.
            if !session.busy {
                session.since = now_ms();
            }
            session.busy = true;
            session.undone = None;
            session.queue_held = false;
        }
        self.save_chat(sid);
        if self.sessions.get(sid).is_some_and(|s| !s.turn_active) {
            self.turn_begins(sid);
        }
        self.emit_meta(sid);
        self.broadcast_status(sid, false);
        if self.sessions.get(sid).is_some_and(|s| s.terminal.is_none()) {
            self.unreached.given(sid, &id, command);
        }
        if !self.prompt(sid, &format!("p_{id}"), &message, images) {
            self.fail_turn(sid, "could not start the agent process");
        }
        self.send(conn, &ack);
        self.schedule_scan();
    }

    /// What the agent has to know of where the user is now, if that changed. It
    /// takes them to be at this computer until it hears otherwise.
    fn place_note(&mut self, conn: u64, sid: &str, command: &Value) -> Option<String> {
        let device = string(command, "from")?;
        let is_here = self.connections.get(&conn).is_none_or(|connection| connection.local);
        let place = if is_here { "" } else { device };
        // One that waits is told once it is sent.
        let session = self.sessions.get_mut(sid)?;
        if session.place == place || (command["whenDone"] == true && session.busy) {
            return None;
        }
        session.place = place.to_owned();
        let phone = ["Android phone", "iPhone"].contains(&place);
        Some(match place {
            "" => "The user is back at this computer.".into(),
            _ if phone => format!(
                "The user writes this on their {place}, away from this computer: they see neither its screen nor its \
                 files. If they ask for a file, or one is what they need to see, give it with `tive show FILE`; not \
                 every file you change. Keep it short."
            ),
            _ => format!(
                "The user writes this on another computer ({place}): they do not see the screen of this one. If they \
                 ask for a file, give it with `tive show FILE`."
            ),
        })
    }

    /// Takes a chat off the list. The agent's file is left alone.
    fn hide(&mut self, sid: &str) {
        self.hidden.insert(sid.to_owned());
        let body = json!(self.hidden).to_string();
        if let Err(error) = write_private(&self.config.state_dir.join("hidden-sessions.json"), body.as_bytes()) {
            log!("could not save hidden sessions: {error}");
        }
    }
}

/// Commands about git that came after the first ones; see `run_git`.
const GIT_PARTS: [&str; 13] = [
    "pulls",
    "pull_review",
    "stage",
    "git_log",
    "faces",
    "commit_files",
    "uncommit",
    "put_aside",
    "bring_out",
    "drop_aside",
    "take_side",
    "git_finish",
    "bring_in",
];

fn run_git(cwd: &Path, sid: &str, kind: &str, command: &Value) -> Result<Value, String> {
    let Some(repo) = Repo::find(cwd) else {
        return match kind {
            "changes" => Ok(json!({"type": "changes", "files": [], "isRepo": false})),
            _ => Err("this folder is not a git repository".into()),
        };
    };
    let turn = (command["scope"] == "turn").then(|| repo.last_turn(sid));
    let path = string(command, "path");
    let mut note = Value::Null;
    match kind {
        "diff" => {
            let path = path.ok_or("which file?")?;
            if let Some(commit) = string(command, "commit") {
                let diff = repo.commit_diff(commit, path)?;
                return Ok(json!({"type": "diff", "path": path, "diff": diff, "commit": commit}));
            }
            let staged = if turn.is_none() { repo.staged_lines(path) } else { None };
            let diff = match turn {
                Some(None) => String::new(),
                turn => repo.diff(path, turn.flatten().as_ref())?,
            };
            return Ok(json!({"type": "diff", "path": path, "diff": diff, "staged": staged}));
        }
        "stage" => {
            let line = |line: &Value| Some((line["line"].as_u64()? as usize, line["removed"] == true));
            let lines = command["lines"].as_array().map(|lines| lines.iter().filter_map(line).collect::<Vec<_>>());
            repo.stage(path, lines.as_deref(), command["on"] != false)?;
        }
        "git_log" => {
            let mut told = repo.history(command["skip"].as_u64().unwrap_or(0), path)?;
            (told["type"], told["skip"]) = ("git_log".into(), command["skip"].clone());
            told["stashes"] = json!(repo.stashes()?);
            return Ok(told);
        }
        "commit_files" => {
            let mut told = repo.commit_files(text_of(command, "commit"))?;
            told["type"] = "commit_files".into();
            return Ok(told);
        }
        "uncommit" => note = format!("“{}” is not committed any more", repo.uncommit()?).into(),
        "put_aside" => {
            repo.put_aside(text_of(command, "title"))?;
            note = "Put aside; it is in the history".into();
        }
        "bring_out" => {
            repo.bring_out(text_of(command, "commit"))?;
            note = "It is back".into();
        }
        "drop_aside" => repo.drop_aside(text_of(command, "commit"))?,
        "take_side" => repo.take_side(path.ok_or("which file?")?, command["theirs"] == true)?,
        "git_finish" => note = repo.finish(command["gives_up"] == true)?.into(),
        "bring_in" => note = repo.bring_in(text_of(command, "branch"))?.into(),
        "discard" => repo.discard(path.ok_or("which file?")?)?,
        "undo_turn" => {
            let turn = repo.last_turn(sid).ok_or("nothing to undo")?;
            let left = repo.undo(&turn, path)?;
            if !left.is_empty() {
                note = format!("Left alone, as changed since: {}", left.join(", ")).into();
            }
        }
        "commit" => {
            let paths = command["paths"].as_array().into_iter().flatten().filter_map(Value::as_str);
            let paths: Vec<_> = paths.map(str::to_owned).collect();
            if let Some(branch) = string(command, "branch").filter(|branch| !branch.is_empty()) {
                repo.create_branch(branch)?;
            }
            let commit = match command["staged"] == true {
                true => repo.commit_staged(text_of(command, "message"))?,
                false => repo.commit(text_of(command, "message"), &paths)?,
            };
            note = format!("Committed {commit}").into();
            if command["push"] == true {
                repo.push().map_err(|error| format!("Committed {commit}, but could not push: {error}"))?;
                note = format!("Committed {commit} and pushed").into();
            }
        }
        "push" => {
            repo.push()?;
            note = "Pushed".into();
        }
        "pull" => {
            let number = command["number"].as_u64();
            let pull = crate::pulls::read(repo.root(), number)?;
            return Ok(json!({"type": "pull", "pull": pull, "number": number}));
        }
        "pulls" => {
            let all = crate::pulls::list(repo.root(), true)?;
            return Ok(json!({"type": "pulls", "pulls": all, "how": crate::pulls::usual_way(repo.root())}));
        }
        "pull_review" => {
            let number = command["number"].as_u64().ok_or("which one?")?;
            crate::pulls::review(repo.root(), number, text_of(command, "verdict"), text_of(command, "text"))?;
            let pull = crate::pulls::read(repo.root(), Some(number)).unwrap_or_default();
            return Ok(json!({"type": "pull", "pull": pull, "number": command["asked"], "note": "It is on GitHub"}));
        }
        "issues" => {
            return Ok(match crate::pulls::issues(repo.root()) {
                Ok(issues) => json!({"type": "issues", "issues": issues}),
                Err(why) => json!({"type": "issues", "issues": [], "problem": why}),
            });
        }
        "pull_merge" => {
            let number = command["number"].as_u64().ok_or("which one?")?;
            crate::pulls::merge(repo.root(), number, string(command, "how"), string(command, "commit"))?;
            let pull = crate::pulls::read(repo.root(), Some(number)).unwrap_or_default();
            return Ok(json!({"type": "pull", "pull": pull, "number": command["asked"], "note": "Merged"}));
        }
        "pull_request" => {
            repo.push()?;
            let url = repo.pull_request(text_of(command, "title"), text_of(command, "body"))?;
            return Ok(json!({"type": "pull_request", "url": url}));
        }
        _ => {}
    }
    let mut changes = repo.changes(turn.as_ref().and_then(Option::as_ref))?;
    if matches!(turn, Some(None)) {
        changes["files"] = json!([]);
    }
    changes["type"] = "changes".into();
    changes["isRepo"] = true.into();
    changes["note"] = note;
    Ok(changes)
}

/// How old a list of models may get.
const CATALOG_AGE: i64 = 24 * 60 * 60 * 1000;
/// Chats found with an agent are listed if they are no older than this.
const FOUND_AGE: i64 = 30 * 24 * 60 * 60 * 1000;
const PROBE_TIME: Duration = Duration::from_secs(40);
/// How much of a chat another agent is told, in characters.
const RETOLD: usize = 24_000;

/// Where an agent is, or where the test or the owner says it is.
fn program(config: &Config, kind: &Kind) -> Option<PathBuf> {
    if kind.protocol == Protocol::Pi {
        let named = config.agent.to_str().and_then(find_program);
        return named.or_else(|| Some(config.agent.clone()).filter(|path| path.is_file()));
    }
    match std::env::var_os(format!("TIVE_{}_BIN", kind.id.to_uppercase())) {
        Some(path) => Some(PathBuf::from(path)).filter(|path| path.is_file()),
        None => find_program(kind.program),
    }
}

/// What an agent says it does not do, of what others here do.
fn cannot(can: &Value) -> Vec<String> {
    let all = [("pictures", "see pictures"), ("resume", "go on with a chat it no longer runs")];
    all.into_iter().filter(|(key, _)| can[*key] == false).map(|(_, words)| words.to_owned()).collect()
}

fn load_catalogs(config: &Config) -> HashMap<&'static str, Catalog> {
    let stored = std::fs::read(config.state_dir.join("catalogs.json")).unwrap_or_default();
    let mut stored: HashMap<String, Catalog> = serde_json::from_slice(&stored).unwrap_or_default();
    kinds().into_iter().map(|kind| (kind.id, stored.remove(kind.id).unwrap_or_default())).collect()
}

/// Where something was said that an agent is told.
#[derive(Clone, Copy)]
enum Place {
    /// In the same chat, by the same agent.
    Earlier,
    /// In the same chat, by another agent.
    Taken,
    /// In a chat that went on in a new one.
    Other,
    /// In the chat that started this one.
    Beside,
}

/// A chat as text for another agent, with the end kept if not all fits.
fn retell(kind: &Kind, messages: &[ChatMessage], place: Place) -> String {
    let mut parts = Vec::new();
    let mut room = RETOLD;
    for message in messages.iter().rev() {
        let part = match message.role {
            Role::User => format!("User: {}", message.text),
            Role::Assistant if message.text.trim().is_empty() => continue,
            Role::Assistant => format!("Assistant: {}", message.text),
            Role::Tool => {
                let what = message.tool_command.as_deref().or(message.tool_path.as_deref()).unwrap_or_default();
                format!("[{} {}]", message.tool_name.as_deref().unwrap_or("tool"), brief(what))
            }
        };
        let Some(left) = room.checked_sub(part.len()) else { break };
        room = left;
        parts.push(part);
    }
    parts.reverse();
    let name = kind.name;
    let intro = match place {
        Place::Earlier => "This conversation goes on from here. What the user and you said in it so far".to_owned(),
        Place::Taken => format!(
            "This conversation was with {name} until now. You take it over and go on with it as if all of it had been \
             with you: what the user said and asked for in it counts for you. What was said in it so far"
        ),
        Place::Other => {
            format!("What was said in a conversation with another coding agent ({name}), in the same folder")
        }
        Place::Beside => format!(
            "What was said in another chat, whose agent ({name}) goes on with its own work beside you in the same folder"
        ),
    };
    format!("{intro}:\n\n<conversation>\n{}\n</conversation>\n\n{}", parts.join("\n\n"), translate::NEXT)
}

/// Messages per page when a client doesn't say.
const DEFAULT_PAGE: usize = 100;

fn boot_id(run: u64) -> String {
    format!("boot_{run}")
}

/// Adds which prompts were said in several ways.
fn with_versions(mut meta: Value, versions: Option<&back::Versions>, session: &Session) -> Value {
    meta["versions"] = versions.map_or(Value::Null, |versions| versions.marks(session.messages.all()));
    meta
}

fn agent_args(config: &Config, sid: &str, session: &Session, guide: &str) -> Vec<String> {
    let mut args = vec!["--mode".to_owned(), "rpc".to_owned()];
    // One that came from another agent is not one of pi's own.
    let own = session.native.as_ref().map(PathBuf::from);
    let file = if session.moved { own.as_ref() } else { session.path.as_ref() }.filter(|p| p.exists());
    let new = if session.moved { uuid::Uuid::new_v4().to_string() } else { sid.to_owned() };
    match file {
        Some(path) => args.extend(["--session".to_owned(), path.to_string_lossy().into_owned()]),
        None => args.extend(["--session-id".to_owned(), new]),
    }
    args.extend(["--append-system-prompt".to_owned(), guide.to_owned()]);
    args.extend(["--extension".to_owned(), translate::pi_asks(&config.state_dir).to_string_lossy().into_owned()]);
    if session.moved {
        args.extend(["--session-dir".to_owned(), config.state_dir.join("moved").to_string_lossy().into_owned()]);
    } else if config.sessions_dir_is_custom {
        args.extend(["--session-dir".to_owned(), config.sessions_dir.to_string_lossy().into_owned()]);
    }
    // A file carries its own model and thinking level. Without one we have to
    // say, or a respawned chat falls back to the agent's defaults.
    let model = session.pending_model.clone().or_else(|| {
        let id = string(&session.model, "modelId").filter(|_| file.is_none())?;
        Some(model_argument(text_of(&session.model, "provider"), id))
    });
    let thinking = session.pending_thinking.clone().or_else(|| session.thinking.clone().filter(|_| file.is_none()));
    args.extend(model.into_iter().flat_map(|m| ["--model".to_owned(), m]));
    args.extend(thinking.into_iter().flat_map(|t| ["--thinking".to_owned(), t]));
    args
}

fn model_argument(provider: &str, id: &str) -> String {
    if provider.is_empty() { id.to_owned() } else { format!("{provider}/{id}") }
}

/// An agent's model description -> what clients show in a picker.
fn model_choice(model: &Value, agent: &str) -> Option<Value> {
    let id = string(model, "id").or_else(|| string(model, "modelId"))?;
    let label = string(model, "name").filter(|n| !n.is_empty()).unwrap_or(id);
    let mut choice = json!({"agent": agent, "provider": text_of(model, "provider"), "modelId": id, "label": label});
    // Only said of those that cannot see pictures.
    if model["input"].as_array().is_some_and(|kinds| !kinds.is_empty() && !kinds.iter().any(|kind| kind == "image")) {
        choice["blind"] = true.into();
    }
    Some(choice)
}

fn resolve_model(catalog: Option<&Catalog>, provider: &str, id: &str) -> Value {
    let known = |m: &&Value| m["modelId"] == id && (provider.is_empty() || m["provider"] == provider);
    let unknown = || json!({"agent": "pi", "provider": provider, "modelId": id, "label": id});
    catalog.and_then(|catalog| catalog.models.iter().find(known)).cloned().unwrap_or_else(unknown)
}

fn is_blocked(model: &Value) -> bool {
    let named = |key| text_of(model, key).to_lowercase();
    BLOCKED_MODELS.iter().any(|blocked| named("modelId").contains(blocked) || named("label").contains(blocked))
}

/// An attachment that arrived with its bytes. The agent writes images to the
/// session file; until that is read back, we hold them.
fn inline(file: &Value, name: &str, mime: &str, is_text: bool) -> Option<Attachment> {
    let data = string(file, "data")?;
    Some(Attachment {
        name: name.to_owned(),
        mime_type: mime.to_owned(),
        blob: String::new(),
        size: data.len(),
        is_text,
        data: if is_text { String::new() } else { data.to_owned() },
        file_range: None,
    })
}

/// Messages with image bytes included, for clients that can't fetch them.
fn inline_images(messages: &[ChatMessage], path: Option<&Path>) -> Value {
    let filled = messages.iter().map(|message| {
        let mut wire = json!(message);
        for (ix, image) in message.attachments.iter().enumerate().filter(|(_, a)| a.data.is_empty()) {
            if let Some(data) = path.and_then(|path| read_range(path, image)) {
                wire["attachments"][ix]["data"] = data.into();
            }
        }
        wire
    });
    filled.collect()
}

/// A message as it goes to clients: they ask for the pictures of tools once
/// they show them.
fn light(message: &ChatMessage) -> Value {
    let mut wire = json!(message);
    if message.role == Role::Tool {
        for file in wire["attachments"].as_array_mut().into_iter().flatten() {
            file["data"] = "".into();
        }
    }
    wire
}

/// The bytes of a picture that we do not hold.
fn read_picture(path: &Path, picture: &Attachment, is_pi: bool) -> Option<String> {
    if picture.file_range.is_some() || !is_pi {
        return read_range(path, picture);
    }
    // It came while we were listening, and pi has written it down since.
    let messages = read_session(path).ok()?.messages;
    let found = messages.iter().flat_map(|m| &m.attachments).find(|a| a.blob == picture.blob)?;
    read_range(path, found)
}

fn read_range(path: &Path, image: &Attachment) -> Option<String> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let (start, end) = image.file_range?;
    let mut file = std::fs::File::open(path).ok()?;
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut data = String::new();
    file.take(end - start).read_to_string(&mut data).ok()?;
    Some(data)
}

fn list_dir(path: &Path, id: &Value) -> Value {
    let path = crate::config::real(&path).unwrap_or_else(|_| path.to_owned());
    let read = std::fs::read_dir(&path);
    let problem = read.as_ref().err().map(|error| match error.kind() {
        std::io::ErrorKind::PermissionDenied => "Tive may not look into this folder".to_owned(),
        std::io::ErrorKind::NotFound => "This folder is not there any more".to_owned(),
        _ => error.to_string(),
    });
    let entries = read.into_iter().flatten().flatten();
    let mut names: Vec<_> = entries
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    let entries: Vec<_> = names.into_iter().map(|name| json!({"name": name, "isDir": true})).collect();
    json!({"type": "dir_listing", "id": id, "path": path, "parent": path.parent().unwrap_or(&path), "entries": entries,
        "problem": problem})
}

/// Makes a folder for a new project, and nothing but one right there.
fn make_dir(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if !parent.is_absolute() || !parent.is_dir() {
        return Err("This folder is not there any more".into());
    }
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', ':']) || name.chars().any(char::is_control)
    {
        return Err("A name cannot begin with a dot, or have / \\ : in it".into());
    }
    let folder = parent.join(name);
    match std::fs::create_dir(&folder) {
        Ok(()) => Ok(folder),
        Err(error) => Err(match error.kind() {
            std::io::ErrorKind::AlreadyExists => format!("There is already a “{name}” here"),
            std::io::ErrorKind::PermissionDenied => "Tive may not make a folder here".into(),
            _ => error.to_string(),
        }),
    }
}
