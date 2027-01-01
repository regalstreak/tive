//! The client's copy of what the bridge knows.
//!
//! The bridge decides; this only applies what it says, and turns each frame
//! into the smallest [`Change`] a UI has to redraw. The one thing shown before
//! the bridge confirms it is the prompt just sent, under an id the bridge
//! adopts, so the two can never become different messages.

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tive_proto::{ChatMessage, Role};

use crate::client::Event;
use crate::look::Look;
use crate::parts::{OpenView, Plugin, Seen};

pub const PAGE: usize = 80;

/// Messages of the open chat that are kept for the next start.
const KEPT: usize = 30;
/// How the ids of views begin that are there only for a picture of them.
pub const POSES: &str = "pose-";

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Connection state, models or folders.
    Status,
    Sessions,
    Meta,
    /// The open transcript is a different one.
    Reset,
    Inserted {
        at: usize,
        count: usize,
    },
    Updated(usize),
    Removed(usize),
    Toast(String),
    Schedules,
    /// An answer about git: `changes`, `diff`, `pull_request`, or an error.
    Git(Value),
    /// Every project's layout, as the bridge keeps it: `{folder, rev, layout}`.
    Layouts,
    /// One project's layout, changed here or on another device.
    Layout(Value),
    /// What would come back after a restart of the computer.
    Returns,
    /// Who is connected, or may be.
    Clients,
    /// Someone asks this device to do something: `do` is show, open or tell.
    Asked(Value),
    /// All of a project was closed, by its folder and name. `undo` with that folder brings it back.
    ProjectClosed(String, String),
    /// Blocks came, went or are different, for an app that follows the board.
    Board,
    /// Chats in which `query` was said; more may come unless `complete`.
    Found {
        query: String,
        chats: Vec<Found>,
        complete: bool,
    },
    /// Messages of the open chat that say `query`, by their number.
    Matches {
        query: String,
        at: Vec<usize>,
    },
    /// Files that fit what follows an `@`.
    Files {
        query: String,
        files: Vec<String>,
    },
    /// The list of terminals.
    Terminals,
    /// Pages of the bridge's own browser came, went or moved on.
    Pages,
    /// `page_picture` or `page_opened`.
    Page(Value),
    /// An agent wants something of the browser.
    BrowserAsk(Value),
    /// Something to do in the window, by its name.
    AppAsk(Value),
    /// A picture of a view is wanted, for the agent that makes it.
    PictureAsk(Value),
    /// Agents that could be added, or why that is not known.
    Registry(Vec<Listed>, Option<String>),
    /// One was added, of this name.
    AgentAdded(String),
    /// The chat is back at before a prompt, which this said.
    WentBack(String),
    /// `terminal_started`, `terminal_output` or `terminal_size`.
    Terminal(Value),
    /// Where a page of the project is, that was asked for.
    Site(String),
    /// A program in a terminal has something to tell: `terminal_notice`.
    TerminalNotice(Value),
    /// This device closed a terminal, by id and name. `terminal_reopen` brings it back.
    TerminalClosed(String, String),
    /// What serves something on the machine of the bridge.
    Servers(Value),
    /// What can write down what is said, or how it stands with that.
    Speech,
    /// `transcribed`: what was said, or why it is not known.
    Transcribed(Value),
    /// `dir_listing`: the folders in a folder.
    Listing(Value),
    /// `folder`, `file` or `file_saved`, for the open chat.
    File(Value),
    /// Which plugins there are, how they stand, and what can be got.
    Plugins,
    /// Which views of plugins are open, and how they stand.
    Views,
    /// Another look of one that is looked at, or rows of it.
    View(String),
    /// Something about plugins that asks for something to be done: `view_opened`,
    /// `file_opened`, `view_says`.
    Plugin(Value),
    /// The saved prompts.
    Prompts,
    /// The comments on changed lines that wait to be sent.
    Comments,
    /// What is left of the plans, or what the chats cost.
    Usage,
    /// How the updates of agents go.
    Updates,
    /// Which colors there are for terminals.
    Looks,
    /// The tabs that were saved to be used again.
    SavedTabs,
    /// What helps to find out what is wrong, as text.
    Report(String),
    /// Which MCP servers and skills the agents have.
    Kit,
    Accounts,
    /// Open issues of the project, or why that is not known.
    Issues(Vec<Issue>, Option<String>),
    /// What the user chose for all devices.
    Settings,
    /// The bridge stored the schedule just sent.
    ScheduleSaved,
    /// An attachment asked for with `blob` arrived: its id, type and base64.
    Blob {
        blob: String,
        mime: String,
        data: String,
    },
    /// An agent waits for an answer of the user, from now on.
    Needs {
        sid: String,
        title: String,
        what: String,
        /// What can be answered without opening the chat.
        asks: Option<Dialog>,
    },
    /// A turn finished somewhere: chat id, title, last words.
    Done {
        sid: String,
        title: String,
        snippet: String,
    },
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionRow {
    pub sid: String,
    pub name: Option<String>,
    pub preview: Option<String>,
    pub mtime: f64,
    pub cwd: Option<String>,
    pub busy: bool,
    /// It waits for an answer from the user.
    pub blocked: bool,
    /// What it is doing or asking, in a few words.
    pub activity: String,
    /// The id of the agent that runs it.
    pub agent: String,
    pub pinned: bool,
    pub archived: bool,
    /// Something was said in it that nobody read, on any device.
    pub unread: bool,
    /// It makes no noise.
    pub muted: bool,
    /// Put away until then.
    pub later: Option<Later>,
    /// The project it belongs to, and its branch, if it works in a copy.
    pub project: Option<String>,
    pub worktree: Option<String>,
    /// The chat that started it.
    pub by: Option<String>,
    /// How it ended, if that was not well, and in a few words.
    pub failed: bool,
    pub outcome: String,
    /// Of one that another started: what it asks, since when it works, in
    /// milliseconds, and the pictures it made, as files next to the bridge.
    pub dialog: Option<Dialog>,
    pub since: i64,
    pub made: Vec<String>,
    /// Others do the same task, of which one is kept; and what it changed so far.
    pub group: Option<String>,
    pub changes: Option<Totals>,
    /// How many that it started work right now. Set by `nested`.
    pub helpers: usize,
}

/// The folder to ask for if a chat is to have no project.
pub const NO_PROJECT: &str = "scratch:";

/// An open issue of the project.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Issue {
    pub number: u64,
    pub title: String,
    pub by: String,
    pub labels: Vec<String>,
    /// When something last happened to it, in milliseconds.
    pub at: Option<i64>,
    pub url: String,
    /// What to ask an agent for.
    pub task: String,
}

/// On a changed line, until it is sent to the agent.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct LineComment {
    pub id: String,
    pub path: String,
    /// In the new file, or in the old one if `removed`.
    pub line: u32,
    pub removed: bool,
    pub code: String,
    pub text: String,
}

/// One to be used again. What is `{{like this}}` in it is asked for.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct SavedPrompt {
    pub id: String,
    pub name: String,
    pub text: String,
}

/// When a chat comes back that was put away: at a time, in milliseconds, or else once it is done.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Later {
    pub until: Option<i64>,
}

/// A chat in which something was said.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Found {
    pub sid: String,
    pub snippet: String,
}

/// Chats that matter now, whichever project they are of: those that need the user or broke off,
/// those that work, those that are done and were not read, and those that were put away.
pub fn roster(rows: &[SessionRow]) -> [Vec<&SessionRow>; 4] {
    roster_of(rows.iter().map(|row| ((), row))).map(|column| column.into_iter().map(|((), row)| row).collect())
}

/// The same for those of several places, each with where it is.
pub fn roster_of<'a, T>(rows: impl IntoIterator<Item = (T, &'a SessionRow)>) -> [Vec<(T, &'a SessionRow)>; 4] {
    let mut columns: [Vec<(T, &SessionRow)>; 4] = Default::default();
    for (place, row) in rows.into_iter().filter(|(_, row)| !row.archived) {
        let at = match () {
            () if row.blocked => 0,
            () if row.busy => 1,
            () if row.later.is_some() => 3,
            () if row.unread => usize::from(!row.failed) * 2,
            () => continue,
        };
        columns[at].push((place, row));
    }
    // Whoever waits longest comes first, and what is newest where nobody waits.
    columns[0].sort_by(|(_, a), (_, b)| a.mtime.total_cmp(&b.mtime));
    columns[1].sort_by_key(|(_, row)| std::cmp::Reverse(row.since));
    columns[2].sort_by(|(_, a), (_, b)| b.mtime.total_cmp(&a.mtime));
    columns
}

/// Puts each chat that was started from another one below that, in the order
/// they were started. One whose parent is not here stands for itself.
pub fn nested(rows: Vec<SessionRow>) -> Vec<SessionRow> {
    let order: Vec<_> = rows.iter().map(|row| row.sid.clone()).collect();
    let here: std::collections::HashSet<_> = order.iter().cloned().collect();
    let (mut children, mut top) = (Vec::new(), Vec::new());
    for mut row in rows {
        row.by = row.by.filter(|parent| here.contains(parent) && *parent != row.sid);
        if row.by.is_some() { children.push(row) } else { top.push(row) }
    }
    fn place(row: SessionRow, children: &mut Vec<SessionRow>, all: &mut Vec<SessionRow>) {
        let sid = row.sid.clone();
        all.push(row);
        while let Some(at) = children.iter().rposition(|child| child.by.as_ref() == Some(&sid)) {
            let child = children.remove(at);
            place(child, children, all);
        }
    }
    // What a child does moves its parent up.
    let above: HashMap<_, _> = children.iter().map(|row| (row.sid.clone(), row.by.clone())).collect();
    let root = |sid: &str| {
        let up = std::iter::successors(Some(sid.to_owned()), |sid| above.get(sid).cloned().flatten());
        up.take(above.len() + 1).last().unwrap_or_default()
    };
    let mut latest: HashMap<String, usize> = HashMap::new();
    for (at, sid) in order.iter().enumerate() {
        latest.entry(root(sid)).or_insert(at);
    }
    top.sort_by_key(|row| latest.get(&row.sid).copied());
    let mut all = Vec::new();
    top.into_iter().for_each(|row| place(row, &mut children, &mut all));
    // Only what goes around in circles is left.
    all.extend(children);
    // Lists show only the ones on top, which speak for those below.
    let mut top = 0;
    for at in 0..all.len() {
        if all[at].by.is_none() {
            top = at;
            continue;
        }
        let (busy, asks) = (all[at].busy, all[at].blocked.then(|| all[at].activity.clone()));
        if let Some(row) = all.get_mut(top).filter(|row| row.by.is_none()) {
            row.helpers += usize::from(busy);
            if let Some(asks) = asks.filter(|_| !row.blocked) {
                (row.blocked, row.activity) = (true, asks);
            }
        }
    }
    all
}

impl SessionRow {
    pub fn title(&self) -> &str {
        let title = self.name.as_deref().or(self.preview.as_deref()).unwrap_or_default();
        title.lines().next().filter(|t| !t.trim().is_empty()).unwrap_or("New chat")
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Model {
    /// The id of the agent that offers it.
    pub agent: String,
    pub provider: String,
    pub model_id: String,
    pub label: String,
}

/// What this app runs on, for the agent to know what the user can see.
pub const DEVICE: &str = match () {
    () if cfg!(target_os = "android") => "Android phone",
    () if cfg!(target_os = "ios") => "iPhone",
    () if cfg!(target_os = "macos") => "Mac",
    () if cfg!(windows) => "Windows computer",
    () => "Linux computer",
};

/// An agent installed next to the bridge, and what it offers.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub models: Vec<Model>,
    pub thinking_levels: Vec<String>,
    pub commands: Vec<SlashCommand>,
    pub default_model: Option<Model>,
    /// Why it cannot be used, such as not being signed in.
    pub problem: Option<String>,
    /// What signs in, in a terminal.
    pub login: String,
    /// What it says it cannot do, in words.
    pub cannot: Vec<String>,
    /// By the user, who can remove it again.
    pub added: bool,
}

/// An agent that could be added.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub about: String,
    pub license: Option<String>,
    pub site: Option<String>,
    /// The command that runs it, unless it needs something first.
    pub runs: Option<String>,
    pub needs: Option<String>,
    pub added: bool,
    /// There is a newer one than was added.
    pub newer: bool,
    /// As the bridge wants it back.
    pub entry: Value,
}

/// A message for when the agent is done with what it is doing.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Queued {
    pub id: String,
    pub text: String,
    /// How many files go along.
    pub attachments: usize,
}

/// What is not committed where a chat works.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Totals {
    pub files: u32,
    pub additions: u32,
    pub deletions: u32,
}

/// How full the context is, and what the chat has cost.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Usage {
    pub used: Option<u64>,
    pub size: Option<u64>,
    pub cost: Option<f64>,
}

/// The pull request of a branch, as the bridge tells it.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub url: String,
    /// `open`, `draft`, `merged` or `closed`.
    pub state: String,
    pub base: String,
    pub head: String,
    pub additions: u32,
    pub deletions: u32,
    pub files: u32,
    pub checks: Vec<Check>,
    pub failed: usize,
    pub running: usize,
    /// `approved`, `changes`, `waiting` or `none`.
    pub review: String,
    pub comments: Vec<Comment>,
    /// Older comments that are only on GitHub.
    pub earlier: usize,
    /// Why it cannot be merged.
    pub blocks: Option<String>,
    pub conflicts: bool,
    pub by: String,
    /// The last commit in it, as it was looked at.
    pub commit: String,
}

/// An open pull request of the project, in a list.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct PullRow {
    pub number: u64,
    pub title: String,
    pub by: String,
    pub head: String,
    pub draft: bool,
    /// `failed`, `running`, `passed`, or nothing.
    pub checks: String,
    pub review: String,
    pub at: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Check {
    pub name: String,
    /// The workflow it is of.
    pub of: Option<String>,
    /// `failed`, `running`, `passed` or `skipped`.
    pub state: String,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Comment {
    pub by: String,
    pub text: String,
    pub at: Option<i64>,
    pub path: Option<String>,
    pub line: Option<u64>,
    pub url: Option<String>,
}

impl Pull {
    /// "3 passed, 1 failed"
    pub fn checks_say(&self) -> String {
        let count = |state: &str| self.checks.iter().filter(|check| check.state == state).count();
        let parts = [("failed", "failed"), ("running", "running"), ("passed", "passed"), ("skipped", "skipped")];
        let parts = parts.into_iter().map(|(state, word)| (count(state), word)).filter(|(many, _)| *many > 0);
        parts.map(|(many, word)| format!("{many} {word}")).collect::<Vec<_>>().join(", ")
    }

    pub fn review_says(&self) -> &'static str {
        match &*self.review {
            "approved" => "Approved",
            "changes" => "Changes were asked for",
            "waiting" => "Waiting for a review",
            _ => "No review yet",
        }
    }
}

/// How much went back: messages, and files.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Undone {
    pub messages: usize,
    pub files: usize,
}

/// What going back to before a message would do.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Going {
    pub message: String,
    pub messages: usize,
    /// Files the agent changed since, and those it would leave alone.
    pub files: Vec<String>,
    pub left: Vec<String>,
}

fn count(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

impl Undone {
    /// "Put aside: 4 messages, 5 files"
    pub fn says(&self) -> String {
        let parts = [(self.messages, "message"), (self.files, "file")];
        let parts = parts.into_iter().filter(|(many, _)| *many > 0).map(|(many, one)| count(many, one));
        format!("Put aside: {}", parts.collect::<Vec<_>>().join(", "))
    }
}

impl Going {
    /// "4 messages are put aside. 5 files were changed since."
    pub fn says(&self) -> String {
        let are = |many: usize| if many == 1 { "is" } else { "are" };
        let were = |many: usize| if many == 1 { "was" } else { "were" };
        let mut said = format!("{} {} put aside.", count(self.messages, "message"), are(self.messages));
        if !self.files.is_empty() {
            said += &format!(" {} {} changed since.", count(self.files.len(), "file"), were(self.files.len()));
        }
        said
    }

    /// "notes.txt stays as it is, because it was changed again."
    pub fn stays(&self) -> Option<String> {
        let name = |path: &String| path.rsplit('/').next().unwrap_or(path).to_owned();
        let names: Vec<_> = self.left.iter().map(name).collect();
        match &names[..] {
            [] => None,
            [one] => Some(format!("{one} stays as it is, because it was changed again.")),
            [one, more @ ..] => {
                Some(format!("{one} and {} more stay as they are, because they were changed again.", more.len()))
            }
        }
    }
}

/// How much of a plan is used, from 0 to 1.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Limit {
    pub name: String,
    pub used: f32,
    /// When it starts over, in milliseconds.
    pub resets_at: Option<i64>,
}

/// The MCP servers and skills of all agents.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Kit {
    pub servers: Vec<ToolServer>,
    pub skills: Vec<Skill>,
    /// Agents whose servers can be changed.
    pub can: Vec<String>,
    /// And those that skills can be given to.
    #[serde(rename = "canSkills")]
    pub can_skills: Vec<String>,
    /// Why those of others cannot, by agent.
    pub problems: std::collections::BTreeMap<String, String>,
    /// For which agents the last change did not work, and why.
    pub failed: Option<std::collections::BTreeMap<String, String>>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct ToolServer {
    pub name: String,
    /// Where it is, without its keys.
    pub says: String,
    pub agents: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Skill {
    pub name: String,
    pub about: String,
    pub agents: Vec<String>,
    /// In the folder that several agents read.
    pub shared: bool,
}

/// The last update of an agent.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Update {
    pub agent: String,
    pub name: String,
    /// `running`, `updated`, `current`, `failed` or `by hand`.
    pub state: String,
    /// The same as a sentence.
    pub says: String,
}

/// Whether a time, in minutes after midnight, is one to say nothing. It may go over midnight.
pub fn is_quiet(quiet: Option<[u16; 2]>, now: u16) -> bool {
    quiet.is_some_and(|[from, to]| if from <= to { (from..to).contains(&now) } else { now >= from || now < to })
}

/// A tab that was saved to be used again.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct SavedTab {
    pub name: String,
    /// The commands it starts.
    pub runs: Vec<String>,
}

/// The plan of an agent, as it last said.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Plan {
    pub agent: String,
    pub name: String,
    pub limits: Vec<Limit>,
}

/// One of several accounts of an agent.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Account {
    pub id: String,
    pub agent: String,
    pub name: String,
}

impl Plan {
    /// "62% left", of what is closest to its end.
    pub fn left(&self, now: i64) -> Option<String> {
        let most = self.limits.iter().map(|limit| limit.now(now)).max_by(f32::total_cmp)?;
        Some(format!("{}% left", ((1. - most) * 100.).round().max(0.)))
    }
}

impl Limit {
    /// How much is used by now: nothing again, once it started over.
    pub fn now(&self, now: i64) -> f32 {
        if self.resets_at.is_some_and(|at| at <= now) { 0. } else { self.used }
    }

    /// How much of its time has passed, if its name says how long it is.
    fn passed(&self, now: i64) -> Option<f32> {
        let name = self.name.to_lowercase();
        let hours = match () {
            () if name.contains("5 hours") || name.contains("5h") => 5.,
            () if name.contains("week") => 7. * 24.,
            () if name.contains("month") => 30. * 24.,
            () => return None,
        };
        let left = (self.resets_at? - now) as f64 / 3_600_000.;
        (0. ..=hours).contains(&left).then(|| (1. - left / hours) as f32)
    }

    /// Whether it lasts until it starts over, if it goes on like this. Early on, nobody can tell.
    pub fn pace(&self, now: i64) -> Option<&'static str> {
        let passed = self.passed(now).filter(|passed| *passed > 0.1 && self.used > 0.05)?;
        Some(if self.used / passed > 1.05 { "will not last" } else { "will last" })
    }

    /// "starts over in 3 days"
    pub fn starts_over(&self, now: i64) -> Option<String> {
        let minutes = (self.resets_at? - now).max(0) / 60_000;
        let (count, unit) = match minutes {
            0..60 => (minutes.max(1), "minute"),
            60..2_880 => ((minutes + 30) / 60, "hour"),
            _ => ((minutes + 720) / 1_440, "day"),
        };
        let pace = self.pace(now).map(|pace| format!(", {pace}")).unwrap_or_default();
        Some(format!("starts over in {count} {unit}{}{pace}", if count == 1 { "" } else { "s" }))
    }
}

/// Something `/name` can run: an extension command, prompt template or skill.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
    pub source: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Schedule {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub cron: String,
    pub cadence_label: String,
    /// Where it can be started from, if it waits for that.
    pub address: Option<String>,
    pub cwd: Option<String>,
    pub model: Option<Model>,
    pub enabled: bool,
    pub next_run_at: Option<f64>,
    pub last_run_at: Option<f64>,
    pub last_status: Option<String>,
    pub last_sid: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Dialog {
    pub id: String,
    pub method: String,
    pub title: String,
    pub message: String,
    pub options: Vec<String>,
    pub prefill: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Meta {
    pub cwd: Option<String>,
    pub name: Option<String>,
    pub preview: Option<String>,
    pub model: Option<Model>,
    pub thinking_level: Option<String>,
    /// Those its model has, once the agent has said so.
    pub thinking_levels: Option<Vec<String>>,
    pub busy: bool,
    pub note: Option<String>,
    /// Why the last turn ended early.
    pub problem: Option<Problem>,
    pub dialog: Option<Dialog>,
    /// A terminal runs this chat; the bridge only relays to it.
    pub attached: bool,
    pub agent: String,
    /// `ask`, `edits` or `full`; nothing for an agent that never asks.
    pub access: Option<String>,
    /// Of its agent, if not the usual one.
    pub account: Option<String>,
    pub usage: Option<Usage>,
    /// Of the plan of its agent; empty if that does not say.
    pub limits: Vec<Limit>,
    /// The last step back, as long as it can be taken back.
    pub undone: Option<Undone>,
    /// Its agent is told what happens to the pull request.
    pub watches_pull: bool,
    /// By the id of a prompt that was said in several ways: which of how many.
    pub versions: Option<HashMap<String, [usize; 2]>>,
    /// Nothing outside of a git repository.
    pub changes: Option<Totals>,
    pub queue: Vec<Queued>,
    pub worktree: Option<Worktree>,
    /// The chat this one goes on from, until its agent has been told.
    pub carried_from: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Problem {
    pub title: String,
    pub advice: String,
    /// What the agent said.
    pub detail: String,
}

/// A phone that may connect to the bridge.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub seen_at: f64,
    pub online: bool,
    /// `computer`, or empty for a phone.
    pub kind: String,
    /// `chats` or `looks` if it may do no more than that.
    pub rights: String,
}

/// Something that macOS allows the bridge, and what runs in it, or not.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Permit {
    pub what: String,
    /// Nothing if nobody asked yet.
    pub allowed: Option<bool>,
}

/// How the bridge writes down what is said.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Speech {
    /// The id of the model in use, if one is chosen and there.
    pub model: Option<String>,
    /// To be said once: which one it is, as the user did not choose it.
    pub news: Option<String>,
    pub tidy: bool,
    /// Of the user, to be spelled this way.
    pub words: Vec<String>,
    pub models: Vec<SpeechModel>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeechModel {
    pub id: String,
    pub name: String,
    pub detail: String,
    /// Who runs it.
    pub place: String,
    /// `ready`, or what it lacks: `key`, `absent`, `loading`.
    pub state: String,
    pub recommended: bool,
    /// It has a key that was given to Tive.
    pub own_key: bool,
    /// In bytes, of one to download, and how many of them are there.
    pub size: u64,
    #[serde(deserialize_with = "or_none")]
    pub done: u64,
}

fn or_none<'de, D: serde::Deserializer<'de>>(from: D) -> Result<u64, D::Error> {
    Ok(Option::deserialize(from)?.unwrap_or_default())
}

/// The copy of a project that a chat works in.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Worktree {
    /// None until the first message makes the copy.
    pub branch: Option<String>,
    pub project: String,
}

/// What a new chat starts with. Anything left out is the agent's default.
#[derive(Clone, Debug, Default)]
pub struct Start {
    pub cwd: Option<String>,
    pub agent: String,
    pub model: Option<Model>,
    pub thinking: Option<String>,
    pub access: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum BlockKind {
    Chat,
    Terminal,
    Page,
    /// Of a plugin.
    View,
}

/// A device or program that is connected.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Connected {
    pub device: String,
    pub name: String,
    /// computer, phone, tablet, command or app.
    pub kind: String,
    pub version: String,
    pub since: i64,
    pub windows: usize,
    pub does: Vec<String>,
    /// What it is too old for, in words.
    pub lacks: Vec<String>,
}

/// What comes back after a restart of the computer, as the user wants it and as it is now.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Returns {
    /// `all`, `still` or `none`.
    pub how: String,
    pub agents: bool,
    pub programs: Vec<String>,
    pub terminals: Vec<Fate>,
}

/// What will become of one terminal.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Fate {
    pub id: String,
    pub name: String,
    pub folder: String,
    /// `program`, `shell`, `text` or `gone`.
    pub comes: String,
    pub command: Option<String>,
    pub why: String,
}

/// An app of others that the user lets in.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Guest {
    pub id: String,
    pub name: String,
    /// Of a web page, where it may come from.
    pub page: Option<String>,
    pub acts: bool,
}

/// A page in the browser that belongs to the bridge.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Page {
    pub id: String,
    pub folder: String,
    /// The chat whose agent opened it.
    pub by: Option<String>,
    pub address: String,
    pub title: String,
    pub loading: bool,
    /// Why it did not load.
    pub problem: Option<String>,
    pub back: bool,
    pub forward: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum BlockState {
    Working,
    /// For an answer of the user.
    Waiting,
    Done,
    Failed,
    /// There to be used, with nothing to wait for.
    Open,
}

/// How all of them stand, in as few words as it takes. Agents work, need the user
/// or fail; a command only runs, so the two are never one number.
pub fn summary(blocks: &[Block]) -> String {
    use BlockState::{Done, Failed, Open, Waiting, Working};
    let count = |is_it: &dyn Fn(&Block) -> bool| blocks.iter().filter(|block| is_it(block)).count();
    let chats = |state| count(&|block| block.kind == BlockKind::Chat && block.state == state);
    let shells = |state| count(&|block| block.kind == BlockKind::Terminal && block.state == state);
    let others =
        |state| count(&|block| !matches!(block.kind, BlockKind::Chat | BlockKind::Terminal) && block.state == state);
    let needs = chats(Waiting) + others(Waiting);
    let several = |count: usize| if count == 1 { "command" } else { "commands" };
    let said = [
        (needs, if needs == 1 { "needs you" } else { "need you" }.to_owned()),
        (chats(Working), "working".to_owned()),
        (chats(Failed), "failed".to_owned()),
        (shells(Working), format!("{} running", several(shells(Working)))),
        (shells(Failed), format!("{} failed", several(shells(Failed)))),
        (others(Working), "loading".to_owned()),
        (others(Failed), "not loaded".to_owned()),
        (others(Open), "open".to_owned()),
        (chats(Done) + others(Done), "done".to_owned()),
        (shells(Done), format!("{} done", several(shells(Done)))),
    ];
    let said = said.into_iter().filter(|(count, _)| *count > 0).take(3);
    said.map(|(count, words)| format!("{count} {words}")).collect::<Vec<_>>().join(" · ")
}

/// Whatever runs, as one kind of thing: what it is, how it stands and who
/// started it. Apps show all of them the same way.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Block {
    pub id: String,
    pub kind: BlockKind,
    pub title: String,
    /// What it does, asks or came to.
    pub detail: String,
    pub state: BlockState,
    /// The agent of a chat.
    pub agent: String,
    /// It works in a copy of the project, on this branch.
    pub branch: Option<String>,
    /// What a chat asks, since when it works, and the pictures it made.
    pub dialog: Option<Dialog>,
    pub since: i64,
    pub made: Vec<String>,
    /// It did the same as others in a copy, so the user can keep what it did, and how much that is.
    pub keeps: bool,
    pub changes: Option<Totals>,
    /// All of it as a sentence about an agent, the same in every app: "Codex",
    /// "is working on", "“Sunset picture”".
    pub name: String,
    pub verb: String,
    pub about: String,
}

impl Block {
    /// What a chat does, for the one that started it.
    fn say(mut self, name: &str) -> Self {
        let title = format!("“{}”", self.title.trim());
        let asked = self.dialog.as_ref().map(|dialog| (dialog.title.clone(), dialog.message.clone()));
        let (verb, about) = match (self.state, asked) {
            (BlockState::Waiting, Some((title, message))) if title.starts_with("Run this") => ("wants to run", message),
            (BlockState::Waiting, Some((title, message))) if title.starts_with("Change this") => {
                ("wants to change", message)
            }
            (BlockState::Waiting, Some((title, message))) => {
                self.detail = message;
                ("asks:", title)
            }
            (BlockState::Waiting | BlockState::Working, _) => ("is working on", title),
            (BlockState::Failed, _) => ("could not finish", title),
            _ => ("finished", title),
        };
        (self.name, self.verb, self.about) = (name.to_owned(), verb.to_owned(), about);
        self
    }

    fn of_chat(row: &SessionRow) -> Self {
        let state = match () {
            () if row.blocked => BlockState::Waiting,
            () if row.busy => BlockState::Working,
            () if row.failed => BlockState::Failed,
            () => BlockState::Done,
        };
        let detail = if row.busy || row.blocked { &row.activity } else { &row.outcome };
        // One line of what was written for a page.
        let detail = detail.replace(['`', '*', '#'], "");
        Self {
            id: row.sid.clone(),
            kind: BlockKind::Chat,
            title: row.title().to_owned(),
            detail,
            state,
            agent: row.agent.clone(),
            branch: row.worktree.clone(),
            dialog: row.dialog.clone(),
            since: row.since,
            made: row.made.clone(),
            keeps: row.group.is_some() && state == BlockState::Done,
            changes: row.changes.filter(|_| row.worktree.is_some()),
            name: String::new(),
            verb: String::new(),
            about: String::new(),
        }
    }

    fn of_page(page: &Page) -> Self {
        let state = match () {
            () if page.loading => BlockState::Working,
            () if page.problem.is_some() => BlockState::Failed,
            () => BlockState::Open,
        };
        let address = page.address.split_once("://").map_or(&*page.address, |(_, rest)| rest).trim_end_matches('/');
        let title = if page.title.is_empty() { address } else { &page.title };
        Self {
            id: page.id.clone(),
            kind: BlockKind::Page,
            title: title.to_owned(),
            detail: page.problem.clone().unwrap_or_else(|| address.to_owned()),
            state,
            agent: String::new(),
            branch: None,
            dialog: None,
            since: 0,
            made: Vec::new(),
            keeps: false,
            changes: None,
            name: String::new(),
            verb: String::new(),
            about: String::new(),
        }
    }

    fn of_view(view: &OpenView) -> Self {
        let state = match &*view.state {
            "working" => BlockState::Working,
            "waiting" => BlockState::Waiting,
            "failed" => BlockState::Failed,
            _ => BlockState::Done,
        };
        Self {
            id: view.id.clone(),
            kind: BlockKind::View,
            title: view.title.clone(),
            detail: view.note.clone(),
            state,
            agent: String::new(),
            branch: None,
            dialog: None,
            since: 0,
            made: Vec::new(),
            keeps: false,
            changes: None,
            name: String::new(),
            verb: String::new(),
            about: String::new(),
        }
    }

    pub fn of_shell(shell: &Shell) -> Self {
        let state = match &shell.job {
            Some(job) if !job.has_ended => match shell.says.as_ref().map(|says| &*says.stand) {
                Some("waiting") => BlockState::Waiting,
                Some("failed") => BlockState::Failed,
                Some("done") => BlockState::Done,
                _ => BlockState::Working,
            },
            Some(job) if job.code == Some(0) => BlockState::Done,
            _ => BlockState::Failed,
        };
        Self {
            id: shell.id.clone(),
            kind: BlockKind::Terminal,
            title: shell.said(),
            detail: shell.says.as_ref().and_then(|says| says.message.clone()).unwrap_or_default(),
            state,
            agent: String::new(),
            branch: None,
            dialog: None,
            since: 0,
            made: Vec::new(),
            keeps: false,
            changes: None,
            name: String::new(),
            verb: String::new(),
            about: String::new(),
        }
    }

    pub fn runs(&self) -> bool {
        matches!(self.state, BlockState::Working | BlockState::Waiting)
    }
}

/// A terminal of a project, by the folder it was started in.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Shell {
    pub id: String,
    pub folder: String,
    pub number: usize,
    pub name: Option<String>,
    /// What it runs, if that is not a shell for the user.
    pub job: Option<Job>,
    /// What the program in it calls itself.
    #[serde(rename = "title")]
    pub called: Option<String>,
    /// It rang, and nobody typed there since.
    pub rang: bool,
    /// Where its shell is, if that is not where it began.
    pub at: Option<String>,
    /// Where what runs in it can be reached.
    pub ports: Vec<u16>,
    /// How its program stands, if it says so.
    pub says: Option<Says>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Says {
    /// `working`, `waiting`, `done` or `failed`.
    pub stand: String,
    /// Of a hundred.
    pub progress: Option<u8>,
    pub message: Option<String>,
}

/// How the user wants new terminals.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct UsualTerminal {
    /// The shell and its options. Empty is that of the account.
    pub program: String,
    pub env: Vec<(String, String)>,
    /// They begin where the last one is, rather than in the project.
    pub follows: bool,
    /// Pages that programs open lead to Tive.
    pub opens: bool,
}

impl UsualTerminal {
    /// `A=1 B='two words'`, as one would type it.
    pub fn env_line(&self) -> String {
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_./:@%+,~".contains(c);
        let one = |(name, value): &(String, String)| match value.chars().all(is_plain) {
            true => format!("{name}={value}"),
            false => format!("{name}='{}'", value.replace('\'', r"'\''")),
        };
        self.env.iter().map(one).collect::<Vec<_>>().join(" ")
    }
}

/// A command with a terminal of its own.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Job {
    pub command: String,
    /// The chat that started it.
    pub by: Option<String>,
    pub has_ended: bool,
    /// None if something ended it.
    pub code: Option<i64>,
    /// The kind of block that it is, if it is not just a command.
    pub kind: Option<JobKind>,
}

/// A program that someone made a block of its own.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct JobKind {
    pub id: String,
    pub icon: String,
}

impl Job {
    /// Whether the chat still has to show it: it runs, or it went wrong.
    pub fn matters(&self) -> bool {
        !self.has_ended || self.code != Some(0)
    }
}

impl Shell {
    /// Its name, and how it ended if that was not well.
    pub fn said(&self) -> String {
        match &self.job {
            Some(Job { has_ended: true, code: Some(code), .. }) if *code != 0 => {
                format!("{} failed ({code})", self.title())
            }
            Some(Job { has_ended: true, code: None, .. }) => format!("{} was stopped", self.title()),
            _ => self.title(),
        }
    }

    /// How it stands, where it can be reached, and its title: "40% :3000 server". A long one is cut off at its end.
    pub fn label(&self) -> String {
        let label = self.ports.iter().take(2).rfold(self.title(), |label, port| format!(":{port} {label}"));
        let says = self.says.as_ref().filter(|_| self.job.as_ref().is_none_or(|job| !job.has_ended));
        match says.map(|says| (&*says.stand, says.progress)) {
            Some(("working", Some(progress))) => format!("{progress}% {label}"),
            Some(("failed", _)) => format!("! {label}"),
            Some(("done", _)) => format!("✓ {label}"),
            Some(("waiting", _)) => format!("• {label}"),
            _ if self.rang => format!("• {label}"),
            _ => label,
        }
    }

    /// The icon of its kind, or that of any terminal.
    pub fn icon(&self) -> &str {
        self.job.as_ref().and_then(|job| job.kind.as_ref()).map_or("terminal", |kind| &kind.icon)
    }

    pub fn title(&self) -> String {
        match &self.name {
            Some(name) => name.clone(),
            None if self.called.is_some() => self.called.clone().unwrap_or_default(),
            None if self.at.is_some() => {
                let at = self.at.as_deref().unwrap_or_default().trim_end_matches('/');
                at.rsplit('/').next().unwrap_or(at).to_owned()
            }
            None if self.number < 2 => "Terminal".into(),
            None => format!("Terminal {}", self.number),
        }
    }
}

/// How the terminals of one tab share its room.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Pane {
    Shell {
        terminal: String,
    },
    /// Side by side, or with `column` one above the other. The first part gets
    /// `ratio` of the room.
    Split {
        split: usize,
        column: bool,
        ratio: f32,
        parts: Vec<Pane>,
    },
}

impl Pane {
    fn resize(&mut self, wanted: usize, to: f32) {
        if let Pane::Split { split, ratio, parts, .. } = self {
            if *split == wanted {
                *ratio = to;
            }
            parts.iter_mut().for_each(|part| part.resize(wanted, to));
        }
    }

    pub fn shells(&self) -> Vec<&str> {
        match self {
            Pane::Shell { terminal } => vec![terminal],
            Pane::Split { parts, .. } => parts.iter().flat_map(Pane::shells).collect(),
        }
    }
}

#[derive(Default)]
pub struct Replica {
    pub connected: bool,
    pub sessions: Vec<SessionRow>,
    /// What going back would do, once it was asked.
    pub going: Option<Going>,
    pub agents: Vec<Agent>,
    /// Agents that Tive knows but this machine does not have.
    pub missing: Vec<Agent>,
    /// None until it was asked for.
    pub speech: Option<Speech>,
    pub devices: Vec<Device>,
    pub permits: Vec<Permit>,
    /// What is shown is from before, and may be gone.
    pub was_kept: bool,
    /// What a phone has to scan, while one is being paired.
    pub pairing: Option<String>,
    pub schedules: Vec<Schedule>,
    pub prompts: Vec<SavedPrompt>,
    /// On changed lines, of the open chat.
    pub comments: Vec<LineComment>,
    /// What is left for each agent, and what all chats cost in the last 30 days, in dollars.
    pub plans: Vec<Plan>,
    /// Further accounts, and the agents that can have some.
    pub accounts: Vec<Account>,
    pub with_accounts: Vec<String>,
    pub saved_tabs: Vec<SavedTab>,
    pub updates: Vec<Update>,
    /// None until it was asked for.
    pub kit: Option<Kit>,
    pub month: f64,
    /// What is said while the agent works waits until it is done, instead of steering it.
    pub waits: bool,
    /// The colors of terminals in the dark and in the light, if not the usual ones.
    pub look_dark: Option<Look>,
    pub look_light: Option<Look>,
    /// The user does not want to be told that an agent is done, or that one needs them, and nothing in the quiet.
    pub mutes_done: bool,
    /// Which devices tell of it: all, computers, phones or none.
    pub done_on: String,
    pub needs_on: String,
    /// Every device makes a noise, also those the user is not at.
    pub all_devices: bool,
    pub mutes_needs: bool,
    pub quiet: Option<[u16; 2]>,
    /// Whether programs in terminals may send notices. None until the user has said so.
    pub programs_tell: Option<bool>,
    /// How new terminals start.
    pub usual_terminal: UsualTerminal,
    /// How long what was closed can be brought back, in seconds.
    pub undo_for: Option<u64>,
    /// Those there are. None until they were asked for.
    pub looks: Option<Vec<Look>>,
    pub terminals: Vec<Shell>,
    /// Every project's layout, as the bridge keeps it: `{folder, rev, layout}`.
    pub layouts: Vec<Value>,
    /// The bridge keeps layouts, so the app follows it instead of its own settings.
    pub layouts_known: bool,
    /// None until it was asked for.
    pub returns: Option<Returns>,
    /// Who is connected to the bridge.
    pub clients: Vec<Connected>,
    /// Apps of others that may come in, and the key of one that was just made.
    pub guests: Vec<Guest>,
    pub guest_key: Option<(Guest, String, u64)>,
    /// What this app says of itself on every connection.
    introduction: Option<Value>,
    /// Every block there is, once `follows_board` was set before connecting.
    pub board: crate::board::Board,
    follows_board: bool,
    /// What the bridge says it knows, as an older one does not.
    can: Vec<String>,
    pub pages: Vec<Page>,
    pub plugins: Vec<Plugin>,
    /// Those of ours that are not there yet.
    pub gallery: Vec<Plugin>,
    /// Which plugin shows files of an ending. The app shows all others itself.
    pub openers: HashMap<String, String>,
    pub views: Vec<OpenView>,
    /// Those that are looked at, by id.
    pub seen: HashMap<String, Seen>,
    /// The views looked at, and which of them have much room.
    wide: HashMap<String, bool>,
    pub terminal_tabs: Vec<Pane>,
    pub default_cwd: String,
    pub open: Option<String>,
    pub meta: Meta,
    pub messages: Vec<ChatMessage>,
    /// Messages before the first one we hold.
    pub earlier: usize,
    by_id: HashMap<String, usize>,
    seq: u64,
    /// The snapshot of the open chat hasn't arrived.
    loading: bool,
    loading_earlier: bool,
    /// `new` was sent; its id answers with `created`.
    creating: Option<String>,
    /// Prompts the bridge has not acknowledged, oldest first.
    unsent: VecDeque<Value>,
    outbox: Vec<Value>,
}

impl Replica {
    /// One that wants to know of every block, also of those that are not in sight.
    pub fn following() -> Self {
        Self { follows_board: true, ..Self::default() }
    }

    /// What this device is, for the bridge and all others: its id and name, what
    /// kind it is, and what it can be asked to do besides what every app knows.
    pub fn introduce(&mut self, device: &str, name: &str, kind: &str, does: &[&str]) {
        self.introduction = Some(Self::introduction(device, name, kind, does));
    }

    /// The same as a frame, for a connection that has no use for the rest that comes with it.
    pub fn introduction(device: &str, name: &str, kind: &str, does: &[&str]) -> Value {
        let features = tive_proto::features::names().map(str::to_owned);
        let can: Vec<_> = features.chain(does.iter().map(|does| format!("do:{does}"))).collect();
        json!({"type": "introduce", "device": device, "name": name, "kind": kind, "version": env!("CARGO_PKG_VERSION"),
            "can": can})
    }

    /// What the bridge does not know that this app could use, in words.
    pub fn lacks(&self) -> Vec<&'static str> {
        tive_proto::features::lacking(self.can.iter().map(String::as_str))
    }

    /// Whether the bridge knows something that older ones do not.
    pub fn can(&self, what: &str) -> bool {
        self.can.iter().any(|one| one == what)
    }

    /// Commands to put on the wire. Only taken while connected.
    pub fn take_outbox(&mut self) -> Vec<Value> {
        if self.connected { std::mem::take(&mut self.outbox) } else { Vec::new() }
    }

    /// How much was said in the open chat that the bridge has not confirmed.
    pub fn unsent(&self) -> usize {
        self.unsent.iter().filter(|prompt| prompt["sid"].as_str() == self.open.as_deref()).count()
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// A new chat was asked for and has no id yet.
    pub fn is_creating(&self) -> bool {
        self.creating.is_some()
    }

    /// What to show the next time, until the bridge answers.
    pub fn keep(&self) -> Value {
        let mut kept = self.keep_chat();
        for (key, value) in [
            ("agents", json!(self.agents)),
            ("missing", json!(self.missing)),
            ("defaultCwd", json!(self.default_cwd)),
            ("sessions", json!(self.sessions)),
            ("schedules", json!(self.schedules)),
            // Said without a connection, and still to be sent.
            ("unsent", json!(self.unsent.iter().filter(|prompt| prompt["sid"].is_string()).collect::<Vec<_>>())),
        ] {
            kept[key] = value;
        }
        kept
    }

    /// The end of the open chat, to be shown until the bridge has answered.
    pub fn keep_chat(&self) -> Value {
        let from = self.messages.len().saturating_sub(KEPT);
        let mut messages = self.messages[from..].to_vec();
        messages.iter_mut().flat_map(|message| &mut message.attachments).for_each(|file| file.data.clear());
        json!({"sid": self.open, "meta": self.meta, "start": self.earlier + from, "messages": messages})
    }

    /// Shows what was kept of the open chat, while the real one is on its way.
    pub fn show_kept(&mut self, kept: Value) -> Vec<Change> {
        let is_wanted = self.loading && self.messages.is_empty() && kept["sid"].as_str() == self.open.as_deref();
        if !is_wanted || self.open.is_none() {
            return Vec::new();
        }
        let changes = self.snapshot(kept);
        (self.loading, self.seq) = (true, 0);
        self.at_rest();
        changes
    }

    /// Nothing of what was kept is happening any more.
    fn at_rest(&mut self) {
        self.meta = Meta { busy: false, dialog: None, queue: Vec::new(), ..std::mem::take(&mut self.meta) };
        self.messages.iter_mut().for_each(|message| message.is_streaming = false);
    }

    /// Takes back what was kept. Nothing in it is happening any more.
    pub fn restore(&mut self, kept: Value) {
        self.was_kept = true;
        self.agents = parse(&kept["agents"]);
        self.missing = parse(&kept["missing"]);
        self.default_cwd = parse(&kept["defaultCwd"]);
        self.sessions = parse(&kept["sessions"]);
        self.sessions.iter_mut().for_each(|session| session.busy = false);
        self.schedules = parse(&kept["schedules"]);
        self.open = parse(&kept["sid"]);
        self.unsent = parse::<Vec<Value>>(&kept["unsent"]).into();
        self.snapshot(kept);
        self.at_rest();
    }

    // --- what the user does ---

    pub fn open(&mut self, sid: &str) -> Vec<Change> {
        if self.open.as_deref() == Some(sid) {
            return Vec::new();
        }
        self.open = Some(sid.to_owned());
        self.creating = None;
        self.clear();
        let row = self.sessions.iter().find(|s| s.sid == sid).cloned().unwrap_or_default();
        self.meta = Meta {
            cwd: row.cwd,
            name: row.name,
            preview: row.preview,
            busy: row.busy,
            agent: row.agent,
            ..Meta::default()
        };
        self.request_open();
        vec![Change::Reset, Change::Meta]
    }

    pub fn new_chat(&mut self, start: Start) -> Vec<Change> {
        let command = json!({"type": "new", "cwd": start.cwd, "agent": start.agent, "model": wire(&start.model),
            "thinking": start.thinking, "access": start.access});
        self.create(command, start)
    }

    /// Asks what going back to before a message would do; see `going`.
    pub fn ask_back(&mut self, message: &str) {
        self.going = None;
        self.command("going_back", json!({"message": message}));
    }

    pub fn go_back(&mut self, message: &str, chat: bool, files: bool) {
        self.going = None;
        self.command("go_back", json!({"message": message, "chat": chat, "files": files}));
    }

    /// Says a message in another way. What came of the first is put aside.
    pub fn say_again(&mut self, message: &str, text: &str, attachments: Vec<Value>, files: bool) {
        self.going = None;
        let id = uuid::Uuid::new_v4().to_string();
        let then = json!({"type": "prompt", "sid": self.open, "localId": id, "text": text,
            "attachments": attachments, "from": DEVICE});
        self.command("go_back", json!({"message": message, "chat": true, "files": files, "then": then}));
    }

    /// Goes on from a message in a new chat: after its turn, or, to `edit` it,
    /// from just before it.
    pub fn branch(&mut self, message: &str, edit: bool) -> Vec<Change> {
        let command = json!({"type": "branch", "sid": self.open, "message": message, "edit": edit});
        let meta = &self.meta;
        let start = Start {
            cwd: meta.cwd.clone(),
            agent: meta.agent.clone(),
            model: meta.model.clone(),
            thinking: meta.thinking_level.clone(),
            access: meta.access.clone(),
        };
        let at = self.by_id.get(message).copied().unwrap_or(self.messages.len());
        let kept: Vec<_> = self.messages.iter().take(at + usize::from(!edit)).cloned().collect();
        let (name, preview) = (meta.name.clone(), meta.preview.clone());
        let changes = self.create(command, start);
        // Until the bridge has made the copy.
        self.set_messages(kept);
        (self.meta.name, self.meta.preview) = (name, preview);
        changes
    }

    /// The same with all of a chat, which does not have to be the open one.
    pub fn branch_chat(&mut self, sid: &str) -> Vec<Change> {
        let last = self.messages.last().filter(|_| !self.meta.busy).map(|message| message.id.clone());
        if let Some(last) = last.filter(|_| self.open.as_deref() == Some(sid)) {
            return self.branch(&last, false);
        }
        let Some(row) = self.sessions.iter().find(|row| row.sid == sid).cloned() else { return Vec::new() };
        let start = Start { cwd: row.cwd, agent: row.agent, ..Start::default() };
        let changes = self.create(json!({"type": "branch", "sid": sid}), start);
        (self.meta.name, self.meta.preview) = (row.name, row.preview);
        // What was said in it is on its way.
        self.loading = true;
        changes
    }

    fn create(&mut self, mut command: Value, start: Start) -> Vec<Change> {
        let local = uuid::Uuid::new_v4().to_string();
        command["localId"] = json!(local);
        self.outbox.push(command);
        self.open = None;
        self.creating = Some(local);
        self.clear();
        self.meta = Meta {
            cwd: start.cwd,
            agent: start.agent,
            model: start.model,
            thinking_level: start.thinking,
            access: start.access,
            ..Meta::default()
        };
        vec![Change::Reset, Change::Meta]
    }

    pub fn agent(&self, id: &str) -> Option<&Agent> {
        self.agents.iter().find(|agent| agent.id == id)
    }

    /// Before the bridge says the same.
    pub fn resize_split(&mut self, split: usize, ratio: f32) {
        self.terminal_tabs.iter_mut().for_each(|tab| tab.resize(split, ratio));
    }

    /// The agent of the open chat.
    pub fn current_agent(&self) -> Option<&Agent> {
        self.agent(if self.meta.agent.is_empty() { "pi" } else { &self.meta.agent })
    }

    /// Says something as the settings have it while the agent works: at once, or when it is done.
    pub fn send(&mut self, text: &str, attachments: Vec<Value>) -> Vec<Change> {
        match text.split_once(char::is_whitespace) {
            Some(("/queue", rest)) if !rest.trim().is_empty() => self.say(rest.trim(), attachments, true),
            Some(("/steer", rest)) if !rest.trim().is_empty() => self.say(rest.trim(), attachments, false),
            _ => self.say(text, attachments, self.waits),
        }
    }

    pub fn say(&mut self, text: &str, attachments: Vec<Value>, when_done: bool) -> Vec<Change> {
        if self.open.is_none() && self.creating.is_none() {
            return Vec::new();
        }
        if let Some(text) = text.strip_prefix("/parallel ")
            && self.start_beside(text, &attachments, false)
        {
            return Vec::new();
        }
        let id = uuid::Uuid::new_v4().to_string();
        // The bridge decides, as the agent may have finished in the meantime.
        let waits = when_done && self.meta.busy && self.open.is_some();
        let count = attachments.len();
        let prompt = json!({"type": "prompt", "sid": self.open, "localId": id, "text": text,
            "attachments": attachments, "whenDone": waits, "from": DEVICE});
        self.unsent.push_back(prompt.clone());
        if self.open.is_some() {
            self.outbox.push(prompt);
        }
        if waits {
            self.meta.queue.push(Queued { id, text: text.to_owned(), attachments: count });
            return vec![Change::Meta];
        }
        let mut message = ChatMessage::new(id, Role::User);
        message.text = text.to_owned();
        self.meta.busy = true;
        vec![self.upsert(message), Change::Meta]
    }

    /// Has another agent do this beside the one of the open chat, which it knows
    /// all about. False if that cannot be now, so that nothing typed is lost.
    pub fn start_beside(&mut self, text: &str, attachments: &[Value], copy: bool) -> bool {
        let is_empty = text.trim().is_empty() && attachments.is_empty();
        if !self.connected || self.open.is_none() || is_empty {
            return false;
        }
        self.command("start_beside", json!({"text": text.trim(), "attachments": attachments, "copy": copy}));
        true
    }

    /// Gives a task to several agents, each in a copy of the project. False if that is not possible now.
    pub fn compare(&mut self, text: &str, attachments: &[Value], agents: &[String]) -> bool {
        if !self.connected || self.open.is_none() || text.trim().is_empty() || agents.len() < 2 {
            return false;
        }
        let agents: Vec<_> = agents.iter().map(|agent| json!({"agent": agent})).collect();
        self.command("compare", json!({"text": text.trim(), "attachments": attachments, "agents": agents}));
        true
    }

    /// Whether a folder is of a chat that has no project.
    pub fn is_scratch(folder: &str) -> bool {
        folder.replace('\\', "/").contains("/scratch/20")
    }

    /// Moves the open chat into a project, if it has none yet and something was said. False otherwise.
    pub fn move_into(&mut self, folder: &str) -> bool {
        let is_free = self.meta.cwd.as_deref().is_some_and(Self::is_scratch);
        if !is_free || self.messages.is_empty() || folder == NO_PROJECT || self.open.is_none() {
            return false;
        }
        self.command("move_chat", json!({"cwd": folder}));
        true
    }

    /// Until the agent of this chat says how much is left, what it last said elsewhere holds.
    fn know_limits(&mut self) {
        if self.meta.limits.is_empty()
            && let Some(plan) = self.plan_of(&self.meta.agent, self.meta.account.as_deref())
            && let Some(limits) = Some(plan.limits.clone())
        {
            self.meta.limits = limits;
        }
    }

    /// What is left for an account; the usual one of the agent has no name.
    pub fn plan_of(&self, agent: &str, account: Option<&str>) -> Option<&Plan> {
        let payer = account.map_or_else(|| agent.to_owned(), |account| format!("{agent}@{account}"));
        self.plans.iter().find(|plan| plan.agent == payer)
    }

    /// The chat that the open one was started from.
    pub fn parent(&self) -> Option<&SessionRow> {
        let row = self.sessions.iter().find(|row| Some(&row.sid) == self.open.as_ref())?;
        self.sessions.iter().find(|above| Some(&above.sid) == row.by.as_ref())
    }

    /// Terminals of the open chat's folder.
    pub fn shells(&self) -> impl Iterator<Item = &Shell> {
        self.terminals.iter().filter(|shell| Some(&shell.folder) == self.meta.cwd.as_ref())
    }

    fn children(&self) -> impl Iterator<Item = &SessionRow> {
        self.sessions.iter().filter(|row| row.by.is_some() && row.by == self.open && !row.archived)
    }

    /// The agents that a tool of the open chat started. It says their ids, but
    /// some only once it has ended; until then it is who nobody else started.
    pub fn started_by(&self, message: &ChatMessage) -> Vec<Block> {
        if !message.starts_agents() {
            return Vec::new();
        }
        fn names(message: &ChatMessage, row: &SessionRow) -> bool {
            let start = row.sid.get(..8).unwrap_or(&row.sid);
            message.tool_result.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word == start)
        }
        let mut found: Vec<_> = self.children().filter(|row| names(message, row)).collect();
        if found.is_empty() && message.is_streaming {
            let starters: Vec<_> = self.messages.iter().filter(|message| message.starts_agents()).collect();
            let is_free = |row: &&SessionRow| !starters.iter().any(|one| names(one, row));
            found = self.children().filter(is_free).filter(|row| row.busy).collect();
        }
        found.sort_by_key(|row| row.since);
        let name =
            |row: &SessionRow| self.agent(&row.agent).map_or_else(|| row.agent.clone(), |agent| agent.name.clone());
        found.into_iter().map(|row| Block::of_chat(row).say(&name(row))).collect()
    }

    /// The same for all messages that started any, by their id.
    pub fn started(&self) -> std::collections::BTreeMap<String, Vec<Block>> {
        let all = self.messages.iter().filter(|message| message.starts_agents());
        all.map(|message| (message.id.clone(), self.started_by(message)))
            .filter(|(_, blocks)| !blocks.is_empty())
            .collect()
    }

    /// What was started from the open chat, as far as it still matters: agents
    /// first, then commands. An agent that is done shows in the chat itself.
    pub fn blocks(&self) -> Vec<Block> {
        let starters = self.messages.iter().filter(|message| message.starts_agents());
        let shown: Vec<_> = starters.flat_map(|message| self.started_by(message)).map(|block| block.id).collect();
        let chats = self.children().filter(|row| row.busy || row.blocked || !shown.contains(&row.sid));
        let of_chat = |job: &Job| job.by.is_some() && job.by == self.open && job.matters();
        let shells = self.terminals.iter().filter(|shell| shell.job.as_ref().is_some_and(of_chat));
        // The one that was started last is at the end, as in the terminals.
        let one = |row: &SessionRow| {
            let mut block = Block::of_chat(row);
            // They all have the same task; who does it is what tells them apart.
            if row.group.is_some() {
                block.title = self.agent(&row.agent).map_or_else(|| row.agent.clone(), |agent| agent.name.clone());
            }
            block
        };
        let mut all: Vec<_> = chats.map(one).collect();
        all.reverse();
        all.extend(shells.map(Block::of_shell));
        let pages = self.pages.iter().filter(|page| page.by.is_some() && page.by == self.open);
        all.extend(pages.map(Block::of_page));
        // One that the user opened needs no card, unless it has something to say.
        let matters = |view: &&OpenView| view.agent || matches!(&*view.state, "working" | "waiting" | "failed");
        let views = self.views.iter().filter(|view| view.by.is_some() && view.by == self.open);
        all.extend(views.filter(matters).map(Block::of_view));
        all
    }

    /// Starts to look at a view, and stops with any other.
    pub fn look(&mut self, view: Option<&str>, wide: bool) {
        self.look_at_all(view.into_iter().map(|view| (view.to_owned(), wide)).collect());
    }

    /// Looks at these views, each with whether there is much room for it.
    pub fn look_at_all(&mut self, views: HashMap<String, bool>) {
        for id in self.seen.keys().filter(|id| !views.contains_key(*id)).cloned().collect::<Vec<_>>() {
            self.seen.remove(&id);
            self.outbox.push(json!({"type": "view_leave", "view": id}));
        }
        for (view, wide) in &views {
            if self.wide.get(view) != Some(wide) || !self.seen.contains_key(view) {
                self.seen.entry(view.clone()).or_default();
                self.outbox.push(json!({"type": "view_look", "view": view, "wide": wide}));
            }
        }
        self.wide = views;
    }

    /// Whether there is much room for this view.
    pub fn is_wide(&self, view: &str) -> bool {
        self.wide.get(view).copied().unwrap_or(false)
    }

    /// Whether a file is shown by a plugin rather than by the app.
    pub fn opener(&self, path: &str) -> Option<&str> {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase();
        let endings = name.match_indices('.').map(|(at, _)| &name[at + 1..]);
        endings.into_iter().find_map(|ending| self.openers.get(ending)).map(String::as_str)
    }

    /// Asks for rows that come into sight and are not there yet.
    pub fn want_rows(&mut self, view: &str, list: &str, range: std::ops::Range<usize>) {
        if let Some(seen) = self.seen.get_mut(view) {
            let asks = seen.wants(view, list, range);
            self.outbox.extend(asks);
        }
    }

    /// Sends a command that is not about the open chat.
    pub fn request(&mut self, command: Value) {
        self.outbox.push(command);
    }

    /// What was typed on a card that asks for a secret. It never waits for a connection,
    /// where it would lie around: false if it was not sent, so that the field keeps it.
    pub fn give_secret(&mut self, value: &str) -> bool {
        let asked = self.meta.dialog.as_ref().filter(|dialog| dialog.method == "secret" && self.connected);
        let Some(id) = asked.map(|dialog| dialog.id.clone()) else { return false };
        self.command("secret_give", json!({"id": id, "value": value}));
        true
    }

    /// Sends a command about the open chat.
    pub fn command(&mut self, kind: &str, fields: Value) {
        let mut command = json!({"type": kind, "sid": self.open});
        if let (Some(command), Value::Object(fields)) = (command.as_object_mut(), fields) {
            command.extend(fields);
        }
        self.outbox.push(command);
    }

    /// Asks for everything from message number `at` on. Returns whether it had to.
    pub fn load_back_to(&mut self, at: usize) -> bool {
        let asks = at < self.earlier && !self.loading && !std::mem::replace(&mut self.loading_earlier, true);
        if asks {
            // A few more, so that it does not end up at the very top.
            let limit = self.earlier - at.saturating_sub(10);
            self.command("history", json!({"before": self.earlier, "limit": limit}));
        }
        asks
    }

    /// Asks for the page before the first message. Returns whether it had to.
    pub fn load_earlier(&mut self) -> bool {
        let asks = self.earlier > 0 && !self.loading && !std::mem::replace(&mut self.loading_earlier, true);
        if asks {
            let before = self.earlier;
            self.command("history", json!({"before": before, "limit": PAGE}));
        }
        asks
    }

    // --- what the bridge says ---

    pub fn set_connected(&mut self, connected: bool) -> Vec<Change> {
        self.connected = connected;
        if connected {
            // Opening again brings whatever was missed; prompts nobody
            // acknowledged go out once more, and the bridge drops repeats.
            self.outbox.retain(|c| !matches!(c["type"].as_str(), Some("open" | "prompt" | "history")));
            self.loading_earlier = false;
            if self.open.is_some() {
                self.request_open();
            }
            self.outbox.push(json!({"type": "list_schedules"}));
            self.outbox.push(json!({"type": "terminals"}));
            // The bridge knows nothing of who looked at what before.
            self.outbox.retain(|c| c["type"] != "view_look");
            let looks = |view: &String| json!({"type": "view_look", "view": view, "wide": self.is_wide(view)});
            let looks: Vec<_> = self.seen.keys().map(looks).collect();
            self.outbox.extend(looks);
            self.outbox.extend(self.unsent.iter().filter(|p| p["sid"].is_string()).cloned());
        }
        vec![Change::Status]
    }

    /// Leaves the open chat closed after connecting, and says whether there was one to open.
    pub fn put_off_open(&mut self) -> bool {
        let before = self.outbox.len();
        self.outbox.retain(|c| c["type"] != "open");
        self.outbox.len() < before
    }

    /// What was put off.
    pub fn open_again(&mut self) {
        if self.connected && self.open.is_some() {
            self.request_open();
        }
    }

    /// Whatever comes from the connection.
    pub fn hear(&mut self, event: Event) -> Vec<Change> {
        match event {
            Event::Connected => self.set_connected(true),
            Event::Disconnected(_) | Event::Refused(_) => self.set_connected(false),
            Event::Frame(frame) => self.apply(frame),
        }
    }

    pub fn apply(&mut self, frame: Value) -> Vec<Change> {
        let sid = frame["sid"].as_str();
        let ours = sid.is_some() && sid == self.open.as_deref();
        match frame["type"].as_str().unwrap_or_default() {
            kind @ ("hello" | "models") => {
                self.agents = parse(&frame["agents"]);
                self.missing = parse(&frame["missing"]);
                if kind == "hello" {
                    self.can = parse(&frame["can"]);
                    self.outbox.extend(self.introduction.clone());
                    if self.follows_board && self.can("board") {
                        self.outbox.push(json!({"type": "board_follow"}));
                    }
                    self.default_cwd = parse(&frame["defaultCwd"]);
                }
                vec![Change::Status]
            }
            "sessions" => {
                self.sessions = parse(&frame["sessions"]);
                vec![Change::Sessions]
            }
            // Only what changed in it, as the introduction says that this is known here.
            "rows" => {
                let rows: Vec<SessionRow> = parse(&frame["rows"]);
                let gone: Vec<String> = parse(&frame["gone"]);
                self.sessions.retain(|row| !gone.contains(&row.sid) && rows.iter().all(|new| new.sid != row.sid));
                self.sessions.extend(rows);
                self.sessions.sort_by(|a, b| b.mtime.total_cmp(&a.mtime));
                vec![Change::Sessions]
            }
            "devices" => {
                let before = self.devices.len();
                self.devices = parse(&frame["devices"]);
                // The code has been used.
                if self.devices.len() > before {
                    self.pairing = None;
                }
                vec![Change::Status]
            }
            "pairing" => {
                self.pairing = parse(&frame["link"]);
                vec![Change::Status]
            }
            "status" => self.status(&frame),
            "settings" => {
                self.waits = frame["steers"] == false;
                let look = |key: &str| parse::<Option<Look>>(&frame[key]).filter(|look| look.ansi.len() == 16);
                (self.look_dark, self.look_light) = (look("lookDark"), look("lookLight"));
                (self.mutes_done, self.mutes_needs) = (frame["tellsDone"] == false, frame["tellsNeeds"] == false);
                let on = |key: &str, mutes: bool| match frame[key].as_str() {
                    Some(on) => on.to_owned(),
                    // An older bridge only knows yes and no.
                    None => if mutes { "none" } else { "all" }.to_owned(),
                };
                (self.done_on, self.needs_on) = (on("doneOn", self.mutes_done), on("needsOn", self.mutes_needs));
                self.quiet = parse(&frame["quiet"]);
                self.all_devices = frame["oneDevice"] == false;
                self.programs_tell = parse(&frame["programsTell"]);
                self.usual_terminal = parse(&frame["terminals"]);
                self.undo_for = parse(&frame["undoFor"]);
                vec![Change::Settings]
            }
            "prompts" => {
                self.prompts = parse(&frame["prompts"]);
                vec![Change::Prompts]
            }
            "usage" => {
                self.plans = parse(&frame["plans"]);
                self.month = frame["cost"]["month"]["all"].as_f64().unwrap_or(0.);
                self.know_limits();
                vec![Change::Usage]
            }
            "accounts" => {
                self.accounts = parse(&frame["accounts"]);
                self.with_accounts = parse(&frame["agents"]);
                vec![Change::Accounts]
            }
            "kit" => {
                self.kit = Some(parse(&frame));
                vec![Change::Kit]
            }
            "permits" => {
                self.permits = parse(&frame["permits"]);
                vec![Change::Status]
            }
            "report" => vec![Change::Report(parse(&frame["text"]))],
            "saved_tabs" => {
                self.saved_tabs = parse(&frame["tabs"]);
                vec![Change::SavedTabs]
            }
            "looks" => {
                self.looks = Some(parse(&frame["looks"]));
                vec![Change::Looks]
            }
            "look_imported" => {
                let (name, when) =
                    (parse::<String>(&frame["name"]), if frame["dark"] == true { "dark" } else { "light" });
                self.request(json!({"type": "looks"}));
                vec![Change::Toast(format!("{name} is used in the {when} now"))]
            }
            "agents_update" => {
                self.updates = parse(&frame["updates"]);
                vec![Change::Updates]
            }
            "comments" => {
                if frame["sid"].as_str() != self.open.as_deref() {
                    return Vec::new();
                }
                self.comments = parse(&frame["comments"]);
                vec![Change::Comments]
            }
            "schedules" => {
                self.schedules = parse(&frame["schedules"]);
                vec![Change::Schedules]
            }
            "terminals" => {
                self.terminals = parse(&frame["terminals"]);
                self.terminal_tabs = parse(&frame["tabs"]);
                vec![Change::Terminals]
            }
            "returns" => {
                self.returns = Some(parse(&frame));
                vec![Change::Returns]
            }
            "clients" => {
                self.clients = parse(&frame["clients"]);
                vec![Change::Clients]
            }
            "guests" => {
                self.guests = parse(&frame["guests"]);
                self.guest_key = frame["key"]
                    .as_str()
                    .map(|key| (parse(&frame["added"]), key.to_owned(), frame["port"].as_u64().unwrap_or_default()));
                vec![Change::Clients]
            }
            "block_heavy" => vec![Change::Toast(parse(&frame["text"]))],
            "device_asked" => vec![Change::Asked(frame)],
            "project_closed" => vec![Change::ProjectClosed(parse(&frame["folder"]), parse(&frame["name"]))],
            "board" | "board_changed" => {
                self.board.hear(&frame);
                vec![Change::Board]
            }
            "layouts" => {
                self.layouts = parse(&frame["layouts"]);
                self.layouts_known = true;
                vec![Change::Layouts]
            }
            "layout" => {
                let folder = frame["folder"].as_str().unwrap_or_default().to_owned();
                let entry = json!({"folder": folder, "rev": frame["rev"], "layout": frame["layout"]});
                match self.layouts.iter_mut().find(|one| one["folder"] == json!(folder)) {
                    Some(known) => *known = entry,
                    None => self.layouts.push(entry),
                }
                vec![Change::Layout(frame)]
            }
            "terminal_started" | "terminal_output" | "terminal_size" | "terminal_image" => {
                vec![Change::Terminal(frame)]
            }
            "terminal_notice" => vec![Change::TerminalNotice(frame)],
            "terminal_closed" => vec![Change::TerminalClosed(parse(&frame["terminal"]), parse(&frame["name"]))],
            "browser_ask" => vec![Change::BrowserAsk(frame)],
            "app_ask" => vec![Change::AppAsk(frame)],
            "picture_ask" => vec![Change::PictureAsk(frame)],
            "pages" => {
                self.pages = parse(&frame["pages"]);
                vec![Change::Pages]
            }
            "page_picture" | "page_opened" | "page_pointed" | "page_asks" => vec![Change::Page(frame)],
            "plugins" => {
                self.plugins = parse(&frame["plugins"]);
                self.openers = parse(&frame["openers"]);
                vec![Change::Plugins]
            }
            "plugin_gallery" => {
                self.gallery = parse(&frame["plugins"]);
                vec![Change::Plugins]
            }
            "views" => {
                self.views = parse(&frame["views"]);
                // One that is only there for a picture is in no list.
                self.seen.retain(|id, _| id.starts_with(POSES) || self.views.iter().any(|view| view.id == *id));
                vec![Change::Views]
            }
            "view_shown" | "view_changed" => {
                let id: String = parse(&frame["view"]);
                let Some(seen) = self.seen.get_mut(&id) else { return Vec::new() };
                if !seen.hear(&frame) {
                    // Something is missing in between.
                    let wide = self.is_wide(&id);
                    self.outbox.push(json!({"type": "view_look", "view": id, "wide": wide}));
                    return Vec::new();
                }
                vec![Change::View(id)]
            }
            "view_rows" => {
                let id: String = parse(&frame["view"]);
                let is_new = self.seen.get_mut(&id).is_some_and(|seen| seen.rows(frame));
                if is_new { vec![Change::View(id)] } else { Vec::new() }
            }
            "view_opened" | "file_opened" | "view_says" | "view_text" | "plugin_added" | "plugin_updated"
            | "plugin_packed" => vec![Change::Plugin(frame)],
            "going_back" if ours => {
                self.going = Some(parse(&frame));
                vec![Change::Meta]
            }
            "went_back" if ours => {
                self.going = None;
                match frame["chat"] == true && frame["then"] != true {
                    true => vec![Change::WentBack(parse(&frame["text"])), Change::Meta],
                    false => vec![Change::Meta],
                }
            }
            "servers" if ours => vec![Change::Servers(frame)],
            "dir_listing" => vec![Change::Listing(frame)],
            "issues" if ours => vec![Change::Issues(parse(&frame["issues"]), parse(&frame["problem"]))],
            "speech" => {
                self.speech = Some(parse(&frame));
                vec![Change::Speech]
            }
            "transcribed" => vec![Change::Transcribed(frame)],
            // Goes on while another chat is open.
            "file_part" => vec![Change::File(frame)],
            "folder" | "file" | "file_saved" if ours => vec![Change::File(frame)],
            "page_file" => vec![Change::Site(parse(&frame["address"]))],
            "schedule_saved" => vec![Change::ScheduleSaved],
            "schedule_ran" => {
                let why = frame["skipped"].as_str().or(frame["error"].as_str());
                why.map(|why| Change::Toast(format!("Did not run: {why}"))).into_iter().collect()
            }
            "blob" if ours => {
                vec![Change::Blob {
                    blob: parse(&frame["blob"]),
                    mime: parse(&frame["mimeType"]),
                    data: parse(&frame["data"]),
                }]
            }
            "created" if self.creating.is_some() && frame["localId"].as_str() == self.creating.as_deref() => {
                self.creating = None;
                self.open = frame["sid"].as_str().map(str::to_owned);
                self.seq = 0;
                // Typed before the chat had an id.
                for prompt in self.unsent.iter_mut().filter(|p| p["sid"].is_null()) {
                    prompt["sid"] = json!(self.open);
                    self.outbox.push(prompt.clone());
                }
                vec![Change::Status]
            }
            "session" if ours => self.snapshot(frame),
            "history" if ours => self.history(frame),
            "m" | "a" | "d" | "meta" if ours && !self.loading => self.sequenced(frame),
            "ack" => {
                self.unsent.retain(|p| p["localId"] != frame["localId"]);
                Vec::new()
            }
            "found" => vec![Change::Found {
                query: parse(&frame["query"]),
                chats: parse(&frame["chats"]),
                complete: frame["complete"] == true,
            }],
            "matches" if ours => vec![Change::Matches { query: parse(&frame["query"]), at: parse(&frame["at"]) }],
            "files" if ours => vec![Change::Files { query: parse(&frame["query"]), files: parse(&frame["files"]) }],
            "changes" | "diff" | "pull_request" | "pull" | "pulls" | "merged" | "git_log" | "faces"
            | "commit_files"
                if ours =>
            {
                vec![Change::Git(frame)]
            }
            "agent_registry" => vec![Change::Registry(parse(&frame["agents"]), parse(&frame["problem"]))],
            "agent_added" => vec![Change::AgentAdded(parse(&frame["name"]))],
            "toast" if ours => vec![Change::Toast(parse(&frame["text"]))],
            "error" => {
                self.unsent.retain(|p| p["localId"] != frame["localId"]);
                let toast = Change::Toast(parse(&frame["message"]));
                let is_git = matches!(
                    frame["cmd"].as_str(),
                    Some(
                        "commit"
                            | "push"
                            | "pull_request"
                            | "pull"
                            | "pull_review"
                            | "pull_merge"
                            | "undo_turn"
                            | "merge"
                            | "stage"
                            | "uncommit"
                            | "put_aside"
                            | "bring_out"
                            | "drop_aside"
                            | "take_side"
                            | "git_finish"
                            | "bring_in"
                            | "commit_files"
                    )
                );
                match frame["cmd"].as_str() {
                    _ if is_git => vec![toast, Change::Git(frame)],
                    Some("list_dir" | "make_dir") => vec![toast, Change::Listing(json!({"problem": frame["message"]}))],
                    // There is no branch, so back to what it was to be one of.
                    Some("branch")
                        if self.creating.is_some() && frame["localId"].as_str() == self.creating.as_deref() =>
                    {
                        let mut changes = self.open(&parse::<String>(&frame["sid"]));
                        changes.push(toast);
                        changes
                    }
                    _ => vec![toast],
                }
            }
            "answered" if frame["ok"] == false => {
                vec![Change::Toast(format!("Not answered: {}", frame["why"].as_str().unwrap_or("it was refused")))]
            }
            _ => Vec::new(),
        }
    }

    fn status(&mut self, frame: &Value) -> Vec<Change> {
        let sid: String = parse(&frame["sid"]);
        let busy = frame["busy"] == true;
        // Not of a chat that is to be quiet, nor here while the user is at the phone.
        let tells = frame["muted"] != true && frame["elsewhere"] != true;
        let mut changes = Vec::new();
        if let Some(row) = self.sessions.iter_mut().find(|s| s.sid == sid) {
            row.busy = busy;
            let needs = frame["blocked"] == true && !row.blocked && tells;
            row.blocked = frame["blocked"] == true;
            if needs {
                let what = parse(&frame["activity"]);
                changes.push(Change::Needs {
                    sid: sid.clone(),
                    title: row.title().to_owned(),
                    what,
                    asks: parse(&frame["asks"]),
                });
            }
            row.activity = parse(&frame["activity"]);
            row.dialog = parse(&frame["dialog"]);
            if frame["since"].is_i64() {
                (row.since, row.made) = (parse(&frame["since"]), parse(&frame["made"]));
                (row.group, row.changes) = (parse(&frame["group"]), parse(&frame["changes"]));
            }
            if frame["done"] == true {
                row.outcome = parse(&frame["snippet"]);
            }
            changes.push(Change::Sessions);
        }
        if frame["done"] == true && frame["known"] != true && tells {
            changes.push(Change::Done { title: parse(&frame["name"]), snippet: parse(&frame["snippet"]), sid });
        }
        changes
    }

    fn snapshot(&mut self, mut frame: Value) -> Vec<Change> {
        self.loading = false;
        self.going = None;
        self.seq = frame["seq"].as_u64().unwrap_or(0);
        self.meta = parse(&frame["meta"]);
        self.know_limits();
        self.earlier = frame["start"].as_u64().unwrap_or(0) as usize;
        self.set_messages(serde_json::from_value(frame["messages"].take()).unwrap_or_default());
        // A prompt the bridge hasn't seen yet stays on screen.
        let unseen: Vec<_> = self
            .unsent
            .iter()
            .filter(|p| p["sid"].as_str() == self.open.as_deref() && p["whenDone"] != true)
            .filter_map(|p| Some((p["localId"].as_str()?.to_owned(), parse::<String>(&p["text"]))))
            .filter(|(id, _)| !self.by_id.contains_key(id))
            .collect();
        for (id, text) in unseen {
            let mut message = ChatMessage::new(id, Role::User);
            message.text = text;
            self.upsert(message);
        }
        vec![Change::Reset, Change::Meta]
    }

    fn history(&mut self, mut frame: Value) -> Vec<Change> {
        self.loading_earlier = false;
        let mut page: Vec<ChatMessage> = serde_json::from_value(frame["messages"].take()).unwrap_or_default();
        let start = frame["start"].as_u64().unwrap_or(0) as usize;
        if start + page.len() != self.earlier {
            return Vec::new();
        }
        self.earlier = start;
        let count = page.len();
        page.append(&mut self.messages);
        self.set_messages(page);
        vec![Change::Inserted { at: 0, count }]
    }

    fn sequenced(&mut self, mut frame: Value) -> Vec<Change> {
        let seq = frame["seq"].as_u64().unwrap_or(0);
        if seq != self.seq + 1 {
            // Behind the snapshot means already included; ahead means we missed
            // something, and only the bridge knows what.
            if seq > self.seq {
                self.request_open();
            }
            return Vec::new();
        }
        self.seq = seq;
        match frame["type"].as_str().unwrap_or_default() {
            "m" => match serde_json::from_value(frame["msg"].take()) {
                Ok(message) => vec![self.upsert(message)],
                Err(_) => Vec::new(),
            },
            "a" => {
                let Some(&at) = frame["id"].as_str().and_then(|id| self.by_id.get(id)) else { return Vec::new() };
                let message = &mut self.messages[at];
                message.text.push_str(frame["text"].as_str().unwrap_or_default());
                message.thinking.push_str(frame["thinking"].as_str().unwrap_or_default());
                vec![Change::Updated(at)]
            }
            "d" => {
                let Some(at) = frame["id"].as_str().and_then(|id| self.by_id.remove(id)) else { return Vec::new() };
                self.messages.remove(at);
                for ix in self.by_id.values_mut().filter(|ix| **ix > at) {
                    *ix -= 1;
                }
                vec![Change::Removed(at)]
            }
            _ => {
                self.meta = parse(&frame["meta"]);
                self.know_limits();
                vec![Change::Meta]
            }
        }
    }

    // --- helpers ---

    fn request_open(&mut self) {
        self.loading = true;
        // Everything we hold, so a reconnect doesn't shorten the chat on screen.
        let limit = PAGE.max(self.messages.len());
        self.outbox.push(json!({"type": "open", "sid": self.open, "limit": limit}));
    }

    /// No chat is open any more, as it is not there.
    pub fn close(&mut self) -> Vec<Change> {
        self.open = None;
        self.clear();
        self.meta = Meta::default();
        vec![Change::Reset, Change::Meta]
    }

    fn clear(&mut self) {
        self.set_messages(Vec::new());
        self.earlier = 0;
        self.seq = 0;
        self.loading = false;
        self.loading_earlier = false;
    }

    fn set_messages(&mut self, messages: Vec<ChatMessage>) {
        self.by_id = messages.iter().enumerate().map(|(ix, m)| (m.id.clone(), ix)).collect();
        self.messages = messages;
    }

    fn upsert(&mut self, message: ChatMessage) -> Change {
        if let Some(&at) = self.by_id.get(&message.id) {
            self.messages[at] = message;
            return Change::Updated(at);
        }
        let at = self.messages.len();
        self.by_id.insert(message.id.clone(), at);
        self.messages.push(message);
        Change::Inserted { at, count: 1 }
    }
}

fn wire(model: &Option<Model>) -> Value {
    model.as_ref().map_or(
        Value::Null,
        |m| json!({"agent": m.agent, "provider": m.provider, "modelId": m.model_id, "label": m.label}),
    )
}

/// Reads a value, falling back to the default for anything unexpected: one odd
/// field from a newer bridge must not take the chat down.
fn parse<T: for<'de> Deserialize<'de> + Default>(value: &Value) -> T {
    T::deserialize(value).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_changed_in_the_list_is_put_where_it_belongs() {
        let mut replica = Replica::default();
        replica.apply(json!({"type": "sessions", "sessions": [{"sid": "a", "mtime": 3.0}, {"sid": "b", "mtime": 2.0},
            {"sid": "c", "mtime": 1.0}]}));
        replica.apply(
            json!({"type": "rows", "rows": [{"sid": "c", "mtime": 9.0, "busy": true}, {"sid": "d", "mtime": 2.5}],
            "gone": ["b"]}),
        );
        let ids: Vec<_> = replica.sessions.iter().map(|row| &*row.sid).collect();
        assert_eq!(ids, ["c", "a", "d"]);
        assert!(replica.sessions[0].busy);
    }

    #[test]
    fn the_roster_has_who_waits_works_and_is_done() {
        let row = |sid: &str, mtime: f64| SessionRow { sid: sid.into(), mtime, ..SessionRow::default() };
        let rows = [
            SessionRow { blocked: true, busy: true, ..row("asks", 5.) },
            SessionRow { unread: true, failed: true, ..row("broke", 2.) },
            SessionRow { busy: true, since: 1, ..row("works", 3.) },
            SessionRow { busy: true, since: 9, ..row("began", 3.) },
            SessionRow { unread: true, ..row("done", 4.) },
            SessionRow { unread: true, later: Some(Later::default()), ..row("later", 4.) },
            SessionRow { unread: true, archived: true, ..row("gone", 4.) },
            row("read", 4.),
        ];
        let names = roster(&rows).map(|rows| rows.iter().map(|row| &*row.sid).collect::<Vec<_>>());
        assert_eq!(names, [vec!["broke", "asks"], vec!["began", "works"], vec!["done"], vec!["later"]]);
    }

    #[test]
    fn what_poses_for_a_picture_is_in_no_list() {
        let mut replica = Replica::default();
        replica.look_at_all([("pose-1".to_owned(), true), ("v-1".to_owned(), true)].into());
        replica.apply(json!({"type": "views", "views": []}));
        assert_eq!(replica.seen.keys().collect::<Vec<_>>(), ["pose-1"]);
    }

    #[test]
    fn a_secret_is_sent_at_once_or_not_at_all() {
        let mut replica = Replica::default();
        replica.meta.dialog = Some(Dialog { id: "d".into(), method: "secret".into(), ..Dialog::default() });
        assert!(!replica.give_secret("0123456789"));
        replica.connected = true;
        assert!(replica.take_outbox().is_empty() && replica.give_secret("0123456789"));
        assert_eq!(replica.take_outbox()[0]["type"], "secret_give");
        assert!(!replica.keep().to_string().contains("0123456789"));
        replica.meta.dialog = Some(Dialog { method: "input".into(), ..Dialog::default() });
        assert!(!replica.give_secret("0123456789"));
    }

    #[test]
    fn a_chat_shows_what_was_kept_and_what_was_said_offline_is_sent_later() {
        let mut replica = Replica::default();
        replica.open("s");
        let messages = json!([{"id": "a", "role": "assistant", "text": "Hi", "isStreaming": true}]);
        replica.apply(json!({"type": "session", "sid": "s", "seq": 4, "meta": {"busy": true}, "messages": messages}));
        let kept = replica.keep_chat();
        replica.open("other");
        assert!(replica.show_kept(kept.clone()).is_empty(), "that is another chat");
        replica.open("s");
        assert!(!replica.show_kept(kept).is_empty());
        assert_eq!((replica.messages.len(), replica.is_loading(), replica.meta.busy), (1, true, false));
        assert!(!replica.messages[0].is_streaming);
        // Said without a connection, and the app ends before there is one.
        replica.send("And now?", Vec::new());
        let kept = replica.keep();
        let mut next = Replica::default();
        next.restore(kept);
        assert_eq!(next.messages.last().unwrap().text, "And now?");
        next.set_connected(true);
        let sent = next.take_outbox();
        assert_eq!(sent.iter().filter(|command| command["type"] == "prompt").count(), 1);
    }

    #[test]
    fn the_quiet_goes_over_midnight() {
        let night = Some([22 * 60, 7 * 60]);
        assert!(
            is_quiet(night, 23 * 60) && is_quiet(night, 0) && !is_quiet(night, 7 * 60) && !is_quiet(night, 12 * 60)
        );
        assert!(is_quiet(Some([60, 120]), 90) && !is_quiet(Some([60, 120]), 120) && !is_quiet(None, 0));
    }

    #[test]
    fn a_plan_says_whether_it_lasts() {
        let hour = 3_600_000;
        let limit = |used: f32, left: i64| Limit { name: "5 hours".into(), used, resets_at: Some(left * hour) };
        assert_eq!((limit(0.9, 2).pace(0), limit(0.5, 2).pace(0)), (Some("will not last"), Some("will last")));
        assert_eq!(limit(0.04, 1).pace(0), None);
        assert_eq!(limit(0.9, 2).now(3 * hour), 0., "it started over since");
        let plan = Plan { limits: vec![limit(0.9, 2), limit(0.2, 2)], ..Plan::default() };
        assert_eq!(plan.left(0).as_deref(), Some("10% left"));
    }

    use super::*;

    fn message(id: &str, text: &str) -> Value {
        json!({"id": id, "role": "assistant", "text": text})
    }

    fn opened(messages: Value, start: usize) -> Replica {
        let mut r = Replica::default();
        r.set_connected(true);
        r.open("s");
        r.take_outbox();
        r.apply(json!({"type": "session", "sid": "s", "seq": 5, "meta": {}, "start": start, "messages": messages}));
        r
    }

    #[test]
    fn a_gap_opens_again_and_ignores_changes_until_then() {
        let mut r = opened(json!([message("a", "x")]), 0);
        assert_eq!(r.apply(json!({"type": "a", "sid": "s", "seq": 6, "id": "a", "text": "y"})), [Change::Updated(0)]);
        assert_eq!(r.apply(json!({"type": "a", "sid": "s", "seq": 9, "id": "a", "text": "lost"})), []);
        assert_eq!(r.take_outbox()[0]["type"], "open");
        assert_eq!(r.apply(json!({"type": "a", "sid": "s", "seq": 7, "id": "a", "text": "z"})), []);
        assert_eq!(r.messages[0].text, "xy");
    }

    #[test]
    fn changes_for_another_chat_are_dropped() {
        let mut r = opened(json!([]), 0);
        assert_eq!(r.apply(json!({"type": "m", "sid": "other", "seq": 6, "msg": message("b", "")})), []);
        assert!(r.messages.is_empty());
    }

    #[test]
    fn a_prompt_survives_a_lost_connection_without_doubling() {
        let mut r = opened(json!([]), 0);
        r.send("hi", Vec::new());
        let sent = r.take_outbox();
        r.set_connected(false);
        r.set_connected(true);
        let again = r.take_outbox();
        assert_eq!(
            again.iter().map(|c| c["type"].as_str().unwrap()).collect::<Vec<_>>(),
            ["open", "list_schedules", "terminals", "prompt"]
        );
        assert_eq!(again[3]["localId"], sent[0]["localId"]);
        // The bridge did get it the first time.
        let echoed = json!({"id": sent[0]["localId"], "role": "user", "text": "hi"});
        r.apply(json!({"type": "session", "sid": "s", "seq": 8, "meta": {}, "messages": [echoed]}));
        assert_eq!(r.messages.len(), 1);
        r.apply(json!({"type": "ack", "localId": sent[0]["localId"]}));
        r.set_connected(true);
        assert_eq!(r.take_outbox().len(), 3);
    }

    #[test]
    fn a_prompt_during_a_turn_waits_in_line() {
        let mut r = opened(json!([]), 0);
        r.apply(json!({"type": "meta", "sid": "s", "seq": 6, "meta": {"busy": true}}));
        assert_eq!(r.send("/queue next", Vec::new()), [Change::Meta]);
        assert!(r.messages.is_empty());
        assert_eq!(r.meta.queue[0].text, "next");
        assert_eq!(r.take_outbox()[0]["whenDone"], true);
        r.apply(json!({"type": "settings", "steers": false}));
        r.send("then", Vec::new());
        assert_eq!((r.meta.queue.len(), &r.take_outbox()[0]["whenDone"]), (2, &json!(true)));
        r.send("/steer now", Vec::new());
        assert_eq!(r.take_outbox()[0]["whenDone"], false);
    }

    #[test]
    fn a_prompt_steers_unless_the_user_chose_otherwise() {
        let mut r = opened(json!([]), 0);
        r.apply(json!({"type": "meta", "sid": "s", "seq": 6, "meta": {"busy": true}}));
        r.send("not that way", Vec::new());
        assert_eq!((r.messages.len(), r.meta.queue.len()), (1, 0));
        assert_eq!(r.take_outbox()[0]["whenDone"], false);
    }

    #[test]
    fn a_branch_keeps_what_came_before() {
        let mut r = opened(json!([message("a", "1"), message("b", "2"), message("c", "3")]), 0);
        r.branch("b", true);
        let sent = r.take_outbox();
        assert_eq!((&sent[0]["type"], &sent[0]["edit"]), (&json!("branch"), &json!(true)));
        assert_eq!(r.messages.len(), 1);
        r.send("2, better", Vec::new());
        assert!(r.take_outbox().is_empty());
        r.apply(json!({"type": "created", "localId": sent[0]["localId"], "sid": "n"}));
        assert_eq!(r.take_outbox()[0]["text"], "2, better");
    }

    #[test]
    fn any_chat_of_the_list_can_be_branched() {
        let mut r = opened(json!([message("a", "1")]), 0);
        let rows = json!([{"sid": "s"}, {"sid": "other", "cwd": "/w", "agent": "codex"}]);
        r.apply(json!({"type": "sessions", "sessions": rows}));
        r.take_outbox();
        assert!(r.branch_chat("gone").is_empty());
        r.branch_chat("other");
        let sent = r.take_outbox();
        assert_eq!(
            (&sent[0]["type"], &sent[0]["sid"], sent[0].get("message")),
            (&json!("branch"), &json!("other"), None)
        );
        assert!(r.is_loading() && r.messages.is_empty() && r.meta.cwd.as_deref() == Some("/w"));
        // It could not be: back in the chat it is about.
        r.apply(
            json!({"type": "error", "cmd": "branch", "sid": "other", "localId": sent[0]["localId"], "message": "no"}),
        );
        assert_eq!((r.open.as_deref(), r.is_creating()), (Some("other"), false));
    }

    #[test]
    fn a_prompt_typed_before_the_chat_exists_waits_for_its_id() {
        let mut r = Replica::default();
        r.set_connected(true);
        r.take_outbox();
        r.new_chat(Start::default());
        let local = r.take_outbox()[0]["localId"].clone();
        r.send("first", Vec::new());
        assert_eq!(r.take_outbox(), Vec::<Value>::new());
        r.apply(json!({"type": "created", "localId": local, "sid": "n"}));
        assert_eq!(r.take_outbox()[0]["sid"], "n");
        assert_eq!(r.messages.len(), 1);
    }

    #[test]
    fn a_new_chat_describes_itself_before_anything_is_known() {
        let mut r = opened(json!([]), 0);
        let meta = json!({"cwd": "/w", "agent": "codex", "access": "edits", "usage": null, "model": null,
            "dialog": null, "name": null, "carriedFrom": null});
        r.apply(json!({"type": "meta", "sid": "s", "seq": 6, "meta": meta}));
        assert_eq!((r.meta.cwd.as_deref(), &*r.meta.agent, r.meta.usage), (Some("/w"), "codex", None));
    }

    #[test]
    fn what_was_kept_shows_until_the_bridge_answers() {
        let messages: Vec<_> = (0..40).map(|ix| message(&format!("m{ix}"), "x")).collect();
        let mut before = opened(json!(messages), 5);
        before.meta.busy = true;
        let mut replica = Replica::default();
        replica.restore(before.keep());
        assert_eq!((replica.messages.len(), replica.earlier), (30, 15));
        assert_eq!(replica.open, before.open);
        assert!(!replica.meta.busy && !replica.is_loading());
        replica.set_connected(true);
        assert!(replica.take_outbox().iter().any(|command| command["type"] == "open"));
    }

    #[test]
    fn earlier_pages_go_in_front() {
        let mut r = opened(json!([message("c", "")]), 2);
        r.load_earlier();
        r.load_earlier();
        assert_eq!(r.take_outbox().len(), 1);
        let page = json!([message("a", ""), message("b", "")]);
        let changes = r.apply(json!({"type": "history", "sid": "s", "start": 0, "messages": page}));
        assert_eq!(changes, [Change::Inserted { at: 0, count: 2 }]);
        assert_eq!(r.messages.iter().map(|m| m.id.as_str()).collect::<String>(), "abc");
        r.apply(json!({"type": "a", "sid": "s", "seq": 6, "id": "c", "text": "!"}));
        assert_eq!(r.messages[2].text, "!");
    }

    #[test]
    fn chats_stand_below_the_one_that_started_them() {
        let row = |sid: &str, by: Option<&str>| SessionRow {
            sid: sid.into(),
            by: by.map(str::to_owned),
            ..SessionRow::default()
        };
        // The latest comes first in the list, and last below its parent, which it moves up.
        let rows =
            vec![row("c2", Some("a")), row("b", None), row("c1", Some("a")), row("a", None), row("d", Some("gone"))];
        let order: Vec<_> = nested(rows).into_iter().map(|row| (row.sid, row.by.is_some())).collect();
        let order: Vec<_> = order.iter().map(|(sid, below)| (&**sid, *below)).collect();
        assert_eq!(order, [("a", false), ("c1", true), ("c2", true), ("b", false), ("d", false)]);
        assert_eq!(nested(vec![row("x", Some("y")), row("y", Some("x"))]).len(), 2);
    }

    #[test]
    fn agents_and_commands_are_counted_apart() {
        let mut r = Replica { open: Some("a".into()), connected: true, ..Replica::default() };
        let agent = |sid: &str, busy: bool, blocked: bool| SessionRow {
            sid: sid.into(),
            by: Some("a".into()),
            busy,
            blocked,
            ..SessionRow::default()
        };
        let shell = |id: &str, code: Option<i64>| Shell {
            id: id.into(),
            job: Some(Job {
                command: "make".into(),
                by: Some("a".into()),
                has_ended: code.is_some(),
                code,
                kind: None,
            }),
            ..Shell::default()
        };
        r.sessions = vec![agent("1", true, false), agent("2", true, false)];
        assert_eq!(summary(&r.blocks()), "2 working");
        r.terminals = vec![shell("t", None)];
        assert_eq!(summary(&r.blocks()), "2 working · 1 command running");
        r.sessions.push(agent("3", true, true));
        r.terminals.push(shell("u", None));
        assert_eq!(summary(&r.blocks()), "1 needs you · 2 working · 2 commands running");
        r.sessions.clear();
        r.terminals = vec![shell("t", Some(1))];
        assert_eq!(summary(&r.blocks()), "1 command failed");
    }

    #[test]
    fn what_a_chat_started_is_told_as_one_kind_of_thing() {
        let mut r = Replica { open: Some("a".into()), connected: true, ..Replica::default() };
        r.sessions = vec![
            SessionRow {
                sid: "k".into(),
                by: Some("a".into()),
                busy: true,
                activity: "Reading".into(),
                ..SessionRow::default()
            },
            SessionRow { sid: "o".into(), by: Some("other".into()), ..SessionRow::default() },
        ];
        r.terminals = vec![Shell {
            id: "t".into(),
            job: Some(Job { command: "make".into(), by: Some("a".into()), has_ended: true, code: Some(2), kind: None }),
            ..Shell::default()
        }];
        let blocks: Vec<_> = r.blocks().into_iter().map(|block| (block.id, block.kind, block.state)).collect();
        let (chat, shell) = (BlockKind::Chat, BlockKind::Terminal);
        assert_eq!(blocks, [("k".into(), chat, BlockState::Working), ("t".into(), shell, BlockState::Failed)]);
        assert!(r.start_beside("more", &[], true) && !r.start_beside(" ", &[], false));
        assert_eq!(r.take_outbox()[0]["copy"], true);
    }
}
