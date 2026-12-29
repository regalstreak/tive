//! Terminals of projects. They belong to the bridge, so that they go on when an
//! app is closed and look the same on every device. The apps get the bytes and
//! draw them. Programs also ask the terminal things and wait for the answer;
//! that comes from here, once, however many apps are looking.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Point};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::Processor;
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::held::Link;
use crate::pictures::{Pictures, Piece};
use crate::resting::Resting;
use crate::returns::{Back, Fate, Returns, Was, fate};
use crate::says::{Heard, Listener, Says, Stand};

/// Output kept for whoever looks next.
const KEPT: usize = 512 * 1024;
/// Sent at once.
const PIECE: usize = 64 * 1024;
/// Pieces an app may have before it says that it got them. More output waits
/// here, where it is bounded, and not on the way to a slow phone.
const AHEAD: u32 = 6;
const MOST: usize = 120;
/// How long one that was closed goes on, for who did not mean to.
static UNDO: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(60);

/// So long a terminal keeps the size of whoever did something there last, while others look too.
const HOLDS: Duration = Duration::from_secs(2 * 60);

/// The user chooses it, for all that can be closed.
pub fn undo_time() -> Duration {
    Duration::from_secs(UNDO.load(Ordering::Relaxed))
}

pub fn set_undo_time(seconds: u64) {
    UNDO.store(seconds, Ordering::Relaxed);
}
/// Lines an agent can read back.
const HISTORY: usize = 2000;
/// How a command ended is worth a mark if it took so long that one may have looked elsewhere.
const LONG: Duration = Duration::from_secs(10);
/// Between notices of one terminal. More at once say nothing more.
const QUIET: Duration = Duration::from_secs(2);

/// Passes on what the terminal has to say to the program in it.
#[derive(Clone)]
struct Answers {
    id: String,
    link: Link,
    /// How much of the output was worked through. While that is less than an
    /// earlier bridge had, all of it was answered.
    at: Arc<AtomicU64>,
    answered: u64,
    told: Arc<Mutex<Told>>,
    window: Arc<Mutex<Size>>,
    /// It only reads again what was said before.
    quiet: Arc<AtomicBool>,
}

/// The same folder, whatever links lead there.
fn same(one: &Path, other: &Path) -> bool {
    let real = |path: &Path| crate::config::real(&path).unwrap_or_else(|_| path.to_owned());
    one == other || real(one) == real(other)
}

/// What a program says about itself.
#[derive(Clone, Debug, Default, PartialEq)]
struct Told {
    title: Option<String>,
    /// Where its shell is now, if it says so.
    folder: Option<PathBuf>,
    /// It rang, and nobody typed there since.
    rang: bool,
    /// How it stands, if it says so.
    says: Option<Says>,
}

/// What a program wants the user to hear of.
pub struct Notice {
    pub terminal: String,
    pub title: String,
    pub text: String,
}

/// The last folder that a shell said it is in: `OSC 7 ; file://computer/path`, ended by BEL or ST.
/// Only one of this computer: over ssh it is a folder there.
fn folder_in(bytes: &[u8]) -> Option<PathBuf> {
    const START: &[u8] = b"\x1b]7;file://";
    let at = bytes.windows(START.len()).rposition(|part| part == START)? + START.len();
    let end = bytes[at..].iter().position(|byte| matches!(byte, 7 | 0x1b))?;
    let said = std::str::from_utf8(&bytes[at..at + end]).ok()?;
    let (host, path) = said.split_at(said.find('/')?);
    let own = gethostname::gethostname().to_string_lossy().to_lowercase();
    let host = host.to_lowercase();
    let short = |name: &str| name.split('.').next().unwrap_or_default().to_owned();
    if !host.is_empty() && host != "localhost" && short(&host) != short(&own) {
        return None;
    }
    let path = percent_encoding::percent_decode_str(path).decode_utf8().ok()?;
    let path = PathBuf::from(path.as_ref());
    path.is_dir().then_some(path)
}

/// What a tab can say of a title. That of a prompt is mostly `me@computer:~/folder`,
/// which says nothing that is not known.
fn worth(title: &str) -> Option<String> {
    let title: String = title.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    let is_place = title.split_once('@').is_some_and(|(_, rest)| rest.contains(':') && !title.contains(' '));
    let is_path = title.starts_with(['~', '/']) && !title.contains(' ');
    (!title.is_empty() && !is_place && !is_path).then_some(title)
}

impl EventListener for Answers {
    fn send_event(&self, event: Event) {
        let told = || self.told.lock().unwrap_or_else(PoisonError::into_inner);
        match &event {
            Event::Title(title) => told().title = worth(title),
            Event::ResetTitle => told().title = None,
            // What rang before a restart of the bridge is an old story.
            Event::Bell if self.quiet.load(Ordering::Relaxed) => {}
            Event::Bell => told().rang = self.at.load(Ordering::Relaxed) > self.answered,
            _ => {}
        }
        let event = match event {
            Event::TextAreaSizeRequest(answer) => {
                let size = *self.window.lock().unwrap_or_else(PoisonError::into_inner);
                Event::PtyWrite(answer(WindowSize {
                    num_lines: size.lines,
                    num_cols: size.columns,
                    cell_width: size.cell.0,
                    cell_height: size.cell.1,
                }))
            }
            // What we are: with 4, one that shows Sixel.
            Event::PtyWrite(text) if text == "\x1b[?6c" => Event::PtyWrite("\x1b[?62;4c".into()),
            other => other,
        };
        if let Event::PtyWrite(text) = event {
            let at = self.at.load(Ordering::Relaxed);
            if at > self.answered && !self.quiet.load(Ordering::Relaxed) {
                self.link.input(&self.id, at, Value::Null, text.as_bytes());
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Size {
    columns: u16,
    lines: u16,
    /// Pixels of a cell, across and down; 0 if no app has said so.
    cell: (u16, u16),
}

struct Cells(Size);

impl Dimensions for Cells {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        self.0.lines.into()
    }

    fn columns(&self) -> usize {
        self.0.columns.into()
    }
}

struct Viewer {
    /// Counts all bytes there ever were.
    sent: u64,
    ahead: u32,
    /// Where it started to look; what is before that happened earlier.
    since: u64,
    /// As large as it has room for.
    wants: Option<Size>,
}

struct Shell {
    folder: PathBuf,
    number: usize,
    /// Given by the user; all in a tab get the same.
    name: Option<String>,
    /// What it runs, if that is not a shell for the user.
    job: Option<Job>,
    size: Size,
    /// Worked through, over all it ever printed.
    at: Arc<AtomicU64>,
    /// An earlier bridge answered what was asked before this.
    answered: u64,
    answers: Answers,
    /// Whose size it has, and when that one last did something with it.
    holder: Option<(u64, Instant)>,
    /// When it last said something, or someone looked.
    used: Instant,
    /// What it said is only on disk, so `kept` and `term` have nothing.
    rests: bool,
    /// Follows along, to know the answers.
    term: Term<Answers>,
    parser: Processor,
    kept: Vec<u8>,
    /// Where `kept` starts.
    start: u64,
    /// Changed since it was last saved.
    is_new: bool,
    viewers: HashMap<u64, Viewer>,
    told: Arc<Mutex<Told>>,
    /// As the apps know it.
    said: Told,
    /// Where what runs in it can be reached.
    ports: Vec<u16>,
    listener: Listener,
    pictures: Pictures,
    /// In pixels, for what programs ask.
    window: Arc<Mutex<Size>>,
    /// When the command that runs in its shell began.
    began: Option<Instant>,
    noticed: Option<Instant>,
    /// What its shell says it runs now.
    runs: Option<String>,
    /// How that comes back after a restart of the computer.
    back: Option<Back>,
    /// Nothing runs in it yet: what to start once someone looks at it, and where.
    asleep: Option<(Vec<String>, PathBuf)>,
}

/// A command with a terminal of its own. It stays when it has ended, to be read.
#[derive(Clone, Serialize, Deserialize)]
struct Job {
    command: String,
    /// The chat that started it.
    by: Option<String>,
    /// Starts again after a restart of the computer.
    again: bool,
    has_ended: bool,
    /// None if something ended it.
    code: Option<i64>,
    /// The kind of block that it is, with `id` and `icon`, if someone made it one.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    kind: Value,
}

impl Job {
    /// The user typed it, and that it is to start again. So nobody has to trust the folder for it,
    /// which on a computer without a screen nobody could.
    fn is_of_user(&self) -> bool {
        self.again && self.by.is_none()
    }
}

/// How new terminals start, as the user wants it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Usual {
    /// The shell and its options. Empty is that of the account.
    pub program: String,
    /// Set for all that runs in them.
    pub env: Vec<(String, String)>,
    /// They begin where the last one that was typed in is, rather than in the project.
    pub follows: bool,
    /// Pages that programs open by `BROWSER` lead to Tive, as those of agents always do.
    pub opens: bool,
}

impl Usual {
    /// What a person wrote: a program, and `NAME=value` with spaces between.
    pub fn read(command: &Value, before: &Self) -> Result<Self, String> {
        let mut usual = before.clone();
        if let Some(line) = command["program"].as_str() {
            let words = shlex::split(line).ok_or("a quote in it has no end")?;
            if let Some(program) = words.first() {
                crate::agent::find_program(program).ok_or(format!("there is no program {program}"))?;
            }
            usual.program = line.trim().to_owned();
        }
        if let Some(line) = command["env"].as_str() {
            let words = shlex::split(line).ok_or("a quote in it has no end")?;
            let is_name = |name: &str| {
                !name.is_empty()
                    && !name.starts_with(|c: char| c.is_ascii_digit())
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            };
            usual.env = words
                .iter()
                .map(|word| {
                    let (name, value) = word.split_once('=').filter(|(name, _)| is_name(name)).ok_or(word)?;
                    Ok((name.to_owned(), value.to_owned()))
                })
                .collect::<Result<_, &String>>()
                .map_err(|word| format!("write NAME=value, not “{word}”"))?;
        }
        usual.follows = command["follows"].as_bool().unwrap_or(usual.follows);
        usual.opens = command["opens"].as_bool().unwrap_or(usual.opens);
        Ok(usual)
    }

    /// The shell with its options: a login shell, as a service has none of the PATH set up for one.
    fn shell(&self) -> Vec<String> {
        let words = shlex::split(&self.program).filter(|words| !words.is_empty());
        let Some(mut words) = words else { return shell() };
        let known = ["sh", "bash", "zsh", "fish", "dash", "ksh", "nu"];
        if words.len() == 1 && cfg!(unix) && known.contains(&&*name_of_program(&words[0])) {
            words.push("-l".into());
        }
        words
    }
}

fn name_of_program(path: &str) -> String {
    Path::new(path).file_stem().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn new_term(size: Size, history: usize, answers: Answers) -> Term<Answers> {
    let config = Config { scrolling_history: history, kitty_keyboard: true, ..Config::default() };
    Term::new(config, &Cells(size), answers)
}

/// Frames, and the connections they are for.
pub type Outgoing = Vec<(u64, Value)>;

/// How the terminals of one tab share its room.
#[derive(Clone)]
enum Pane {
    Shell(String),
    Split { id: usize, column: bool, ratio: f64, parts: Box<[Pane; 2]> },
}

impl Pane {
    fn has(&self, shell: &str) -> bool {
        match self {
            Pane::Shell(id) => id == shell,
            Pane::Split { parts, .. } => parts.iter().any(|part| part.has(shell)),
        }
    }

    /// Puts `new` beside `shell`.
    fn split(self, shell: &str, column: bool, id: usize, new: &str) -> Self {
        match self {
            Pane::Shell(at) if at == shell => {
                let parts = Box::new([Pane::Shell(at), Pane::Shell(new.into())]);
                Pane::Split { id, column, ratio: 0.5, parts }
            }
            Pane::Split { id: own, column: way, ratio, parts } => {
                let parts = Box::new(parts.map(|part| part.split(shell, column, id, new)));
                Pane::Split { id: own, column: way, ratio, parts }
            }
            other => other,
        }
    }

    fn shells(&self) -> Vec<&str> {
        match self {
            Pane::Shell(id) => vec![id],
            Pane::Split { parts, .. } => parts.iter().flat_map(Pane::shells).collect(),
        }
    }

    /// Without `shell`, whose room goes to the one beside it.
    fn without(self, shell: &str) -> Option<Self> {
        match self {
            Pane::Shell(id) => (id != shell).then_some(Pane::Shell(id)),
            Pane::Split { id, column, ratio, parts } => {
                let [first, second] = parts.map(|part| part.without(shell));
                match (first, second) {
                    (Some(a), Some(b)) => Some(Pane::Split { id, column, ratio, parts: Box::new([a, b]) }),
                    (first, second) => first.or(second),
                }
            }
        }
    }

    fn resize(&mut self, split: usize, to: f64) {
        if let Pane::Split { id, ratio, parts, .. } = self {
            if *id == split {
                *ratio = to.clamp(0.1, 0.9);
            }
            parts.iter_mut().for_each(|part| part.resize(split, to));
        }
    }

    /// As `wire` made it, without terminals that are gone.
    fn read(wire: &Value, is_there: &dyn Fn(&str) -> bool) -> Option<Self> {
        if let Some(id) = wire["terminal"].as_str() {
            return is_there(id).then(|| Pane::Shell(id.to_owned()));
        }
        match (Self::read(&wire["parts"][0], is_there), Self::read(&wire["parts"][1], is_there)) {
            (Some(a), Some(b)) => Some(Pane::Split {
                id: wire["split"].as_u64()? as usize,
                column: wire["column"] == true,
                ratio: wire["ratio"].as_f64()?.clamp(0.1, 0.9),
                parts: Box::new([a, b]),
            }),
            (first, second) => first.or(second),
        }
    }

    fn last_split(&self) -> usize {
        match self {
            Pane::Shell(_) => 0,
            Pane::Split { id, parts, .. } => parts.iter().map(Self::last_split).max().unwrap_or(0).max(*id),
        }
    }

    fn wire(&self) -> Value {
        match self {
            Pane::Shell(id) => json!({"terminal": id}),
            Pane::Split { id, column, ratio, parts } => {
                json!({"split": id, "column": column, "ratio": ratio, "parts": [parts[0].wire(), parts[1].wire()]})
            }
        }
    }
}

/// A terminal that was closed and still runs, seen by nobody.
struct Closed {
    /// The tab it was in, as it was, and which one that was.
    tab: Pane,
    at: usize,
    until: Instant,
}

pub struct Shells {
    link: Link,
    state: PathBuf,
    all: HashMap<String, Shell>,
    /// In the order they were opened.
    tabs: Vec<Pane>,
    splits: usize,
    closed: HashMap<String, Closed>,
    usual: Usual,
    /// Where someone typed last.
    used: Option<String>,
    resting: Resting,
    /// Not told yet.
    notices: Vec<Notice>,
    /// As it was last written down.
    saved: std::cell::RefCell<String>,
}

fn size(command: &Value) -> Size {
    let read = |key: &str, usual: u16| command[key].as_u64().map_or(usual, |n| n.clamp(2, 1000) as u16);
    let cell = |ix: usize| command["cell"][ix].as_u64().unwrap_or(0).min(200) as u16;
    Size { columns: read("columns", 80), lines: read("lines", 24), cell: (cell(0), cell(1)) }
}

/// A size as the holder takes it, with the pixels of all of it.
fn wire_size(size: Size) -> Value {
    json!({"columns": size.columns, "lines": size.lines,
        "width": u32::from(size.columns) * u32::from(size.cell.0), "height": u32::from(size.lines) * u32::from(size.cell.1)})
}

impl Shell {
    /// What a viewer lacks, as far as it may have it now.
    fn next(&mut self, id: &str, conn: u64, out: &mut Outgoing) {
        let end = self.start + self.kept.len() as u64;
        let Some(viewer) = self.viewers.get_mut(&conn) else { return };
        while viewer.ahead < AHEAD && viewer.sent < end {
            // Too slow for this much: it starts over with what is left.
            let reset = viewer.sent < self.start;
            let from = viewer.sent.max(self.start);
            let at = (from - self.start) as usize;
            let old = from < viewer.since;
            // Old and new never in one piece.
            let until = if old { viewer.since } else { end }.min(from + PIECE as u64);
            let piece = &self.kept[at..(until - self.start) as usize];
            viewer.sent = from + piece.len() as u64;
            viewer.ahead += 1;
            let data = BASE64_STANDARD.encode(piece);
            out.push((
                conn,
                json!({"type": "terminal_output", "terminal": id, "data": data, "reset": reset, "old": old}),
            ));
        }
    }
}

impl Shells {
    pub fn wire(&self) -> Value {
        let mut shells: Vec<_> = self.all.iter().filter(|(id, _)| !self.closed.contains_key(*id)).collect();
        shells.sort_by_key(|(_, shell)| (&shell.folder, shell.number));
        let shells = shells.into_iter().map(|(id, shell)| {
            json!({"id": id, "folder": shell.folder, "number": shell.number, "name": shell.name, "job": shell.job,
                "title": shell.said.title, "rang": shell.said.rang, "ports": shell.ports,
                "says": shell.said.says,
                "at": shell.said.folder.as_ref().filter(|at| !same(at, &shell.folder))})
        });
        let tabs: Vec<_> = self.tabs.iter().map(Pane::wire).collect();
        json!({"type": "terminals", "terminals": shells.collect::<Vec<_>>(), "tabs": tabs})
    }

    pub fn resize_split(&mut self, split: usize, ratio: f64) {
        self.tabs.iter_mut().for_each(|tab| tab.resize(split, ratio));
    }

    /// Names the tab a terminal is in. An empty name takes it away.
    pub fn rename(&mut self, id: &str, name: &str) {
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
        let name = (!name.is_empty()).then_some(name);
        let Some(tab) = self.tabs.iter().find(|tab| tab.has(id)) else { return };
        for (_, shell) in self.all.iter_mut().filter(|(id, _)| tab.has(id)) {
            shell.name.clone_from(&name);
        }
    }

    pub fn any_runs(&self) -> bool {
        let runs = |shell: &Shell| shell.asleep.is_none() && shell.job.as_ref().is_none_or(|job| !job.has_ended);
        self.all.values().any(runs)
    }

    /// The folders with a terminal in them.
    pub fn folders(&self) -> impl Iterator<Item = &Path> {
        self.all.values().map(|shell| &*shell.folder)
    }

    /// The last lines of what it shows and showed, without colors.
    pub fn text(&mut self, id: &str, lines: usize) -> Option<String> {
        self.rouse(id);
        let term = &self.all.get(id)?.term;
        let (last, first) = (term.bottommost_line(), term.topmost_line());
        let text = term.bounds_to_string(Point::new(first, Column(0)), Point::new(last, term.last_column()));
        let rows: Vec<_> = text.trim_end().lines().collect();
        Some(rows[rows.len().saturating_sub(lines)..].join("\n"))
    }

    /// What it shows, as asked for: as text, with colours, or as a page.
    pub fn render(&mut self, id: &str, command: &Value) -> Option<String> {
        self.rouse(id);
        let showing = crate::term_text::Showing::of(command);
        Some(crate::term_text::render(&self.all.get(id)?.term, &showing))
    }

    /// The last terminal of this folder that was put away, while it is still there.
    pub fn last_closed(&self, folder: &Path) -> Option<(String, String)> {
        self.all
            .iter()
            .filter(|(_, shell)| shell.folder.as_path() == folder)
            .filter_map(|(id, shell)| {
                let closed = self.closed.get(id)?;
                let name = shell.name.clone().unwrap_or_else(|| format!("Terminal {}", shell.number));
                Some((closed.until, (id.clone(), name)))
            })
            .max_by_key(|(until, _)| *until)
            .map(|(_, found)| found)
    }

    /// Types something.
    pub fn write(&mut self, id: &str, bytes: &[u8]) -> bool {
        self.wake(id);
        let shell = self.all.get(id);
        if let Some(shell) = shell {
            self.link.input(id, shell.at.load(Ordering::Relaxed), Value::Null, bytes);
        }
        shell.is_some()
    }

    /// A shell for the user, or a command.
    pub fn start(&mut self, folder: &Path, command: &Value, by: &str) -> anyhow::Result<String> {
        if self.all.len() >= MOST {
            // What was closed is not in the way of anything.
            self.closed.keys().cloned().collect::<Vec<_>>().iter().for_each(|id| self.ended(id));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let Some(line) = command["run"].as_str().filter(|line| !line.trim().is_empty()) else {
            self.run(&id, &self.usual.shell(), folder, command)?;
            if let Some(name) = command["name"].as_str() {
                self.rename(&id, name);
            }
            return Ok(id);
        };
        let kind = command["kind"].clone();
        if !kind.is_null() {
            // One of a kind, with the same to show, is enough for a project.
            let is_it = |shell: &Shell| {
                let same = |job: &Job| job.kind["id"] == kind["id"] && job.command == line && !job.has_ended;
                shell.folder == folder && shell.job.as_ref().is_some_and(same)
            };
            let there = self.all.iter().find(|(_, shell)| is_it(shell)).map(|(id, _)| id.clone());
            if let Some(there) = there {
                self.reopen(&there);
                return Ok(there);
            }
        }
        if self.all.len() >= MOST {
            // One that is over makes room.
            let over = |shell: &Shell| shell.viewers.is_empty() && shell.job.as_ref().is_some_and(|job| job.has_ended);
            let over = self.all.iter().find(|(_, shell)| over(shell)).map(|(id, _)| id.clone());
            over.into_iter().for_each(|id| self.ended(&id));
        }
        self.run(&id, &with_shell(self.usual.shell(), line, &self.state), folder, command)?;
        self.rename(&id, command["name"].as_str().unwrap_or(line));
        let by = (!by.is_empty()).then(|| by.to_owned());
        let job = Job { command: line.into(), by, again: command["again"] == true, has_ended: false, code: None, kind };
        self.all.entry(id.clone()).and_modify(|shell| shell.job = Some(job));
        Ok(id)
    }

    /// Its program ended. Returns whether that closes the terminal.
    pub fn exited(&mut self, id: &str, code: Option<i64>) -> (bool, Outgoing) {
        let job = self.all.get_mut(id).and_then(|shell| shell.job.as_mut()).filter(|job| !job.has_ended);
        let Some(job) = job else {
            self.ended(id);
            return (true, Vec::new());
        };
        // Whoever leaves such a program is done with the block as well. If it failed, one wants to read why.
        if !job.kind.is_null() && code == Some(0) {
            self.ended(id);
            return (true, Vec::new());
        }
        (job.has_ended, job.code) = (true, code);
        self.say(id, None);
        self.link.end(id);
        let how = match code {
            Some(0) => "done".to_owned(),
            Some(code) => format!("ended with {code}"),
            None => "stopped".to_owned(),
        };
        (false, self.show(id, format!("\r\n\x1b[0m\x1b[2m[{how}]\x1b[0m\r\n").as_bytes()))
    }

    /// Shows what a program writes to a file, as if it ran here.
    pub fn follow(&mut self, folder: &Path, file: &str, name: &str, by: &str) -> anyhow::Result<String> {
        anyhow::ensure!(cfg!(unix), "only where there is `tail`");
        let words = ["/usr/bin/tail", "-n", "+1", "-f", file].map(str::to_owned);
        let id = self.run(&uuid::Uuid::new_v4().to_string(), &words, folder, &Value::Null)?;
        self.rename(&id, name);
        let job = Job {
            command: name.into(),
            by: Some(by.into()),
            again: false,
            has_ended: false,
            code: None,
            kind: Value::Null,
        };
        self.all.entry(id.clone()).and_modify(|shell| shell.job = Some(job));
        Ok(id)
    }

    /// What it followed is over. It stays for whoever is looking.
    pub fn finish(&mut self, id: &str, how: &str) -> Outgoing {
        if self.all.get(id).is_some_and(|shell| shell.viewers.is_empty()) {
            self.close(id);
            return Vec::new();
        }
        let Some(job) = self.all.get_mut(id).and_then(|shell| shell.job.as_mut()) else { return Vec::new() };
        job.has_ended = true;
        job.code = match how {
            "completed" => Some(0),
            "failed" => Some(1),
            _ => None,
        };
        self.link.end(id);
        // The agent wrote how it ended by itself.
        if how == "completed" {
            return Vec::new();
        }
        self.show(id, format!("\r\n\x1b[2m[{how}]\x1b[0m\r\n").as_bytes())
    }

    fn run(&mut self, id: &str, words: &[String], folder: &Path, command: &Value) -> anyhow::Result<String> {
        anyhow::ensure!(self.all.len() < MOST, "{MOST} terminals are open; close one first");
        let size = size(command);
        // Beside another one, it begins where that is now.
        let beside = command["beside"].as_str().unwrap_or_default();
        let used = self.used.clone().filter(|_| self.usual.follows && beside.is_empty());
        // Only one of this project, or it would be somewhere else altogether.
        let used = used.filter(|id| self.all.get(id).is_some_and(|shell| shell.folder == folder));
        let at = self.folder_of(used.as_deref().unwrap_or(beside)).filter(|_| !command["run"].is_string());
        self.launch(id, words, at.as_deref().unwrap_or(folder), size);
        let taken: Vec<_> = self.all.values().filter(|s| s.folder == folder).map(|s| s.number).collect();
        let number = (1..).find(|n| !taken.contains(n)).unwrap_or(1);
        self.add(id, folder, number, None, size, 0);
        let id = id.to_owned();
        match self.tabs.iter().position(|tab| tab.has(beside)) {
            Some(at) => {
                self.splits += 1;
                let name = self.all.get(beside).and_then(|shell| shell.name.clone());
                self.all.entry(id.clone()).and_modify(|shell| shell.name = name);
                let tab = self.tabs.remove(at).split(beside, command["column"] == true, self.splits, &id);
                self.tabs.insert(at, tab);
            }
            None => self.tabs.push(Pane::Shell(id.clone())),
        }
        Ok(id)
    }

    fn launch(&self, id: &str, words: &[String], folder: &Path, size: Size) {
        let mut env = crate::held::environment();
        for (name, value) in [("TERM", "xterm-256color"), ("COLORTERM", "truecolor"), ("TERM_PROGRAM", "Tive")] {
            env.insert(name.into(), value.into());
        }
        if let Some(name) = crate::opener::NAME.filter(|_| self.usual.opens) {
            env.insert("BROWSER".into(), json!(crate::cli::folder(&self.state).join(name)));
        }
        env.extend(self.usual.env.iter().map(|(name, value)| (name.clone(), value.as_str().into())));
        env.insert("PATH".into(), crate::cli::path(&self.state).into());
        env.insert("TIVE_HOME".into(), json!(self.state));
        // The keys of another computer, as long as it lends them; see `lends.rs`.
        #[cfg(unix)]
        if crate::lends::agent_socket(&self.state).exists() {
            env.insert("SSH_AUTH_SOCK".into(), json!(crate::lends::agent_socket(&self.state)));
        }
        // By which it is known what a port belongs to.
        env.insert(crate::servers::TERMINAL.into(), id.into());
        let mut frame = wire_size(size);
        for (key, value) in [
            ("type", json!("start")),
            ("id", json!(id)),
            ("program", json!(words[0])),
            ("args", json!(words[1..])),
            ("env", json!(env)),
            ("cwd", json!(folder)),
            ("note", json!({"kind": "terminal"})),
        ] {
            frame[key] = value;
        }
        self.link.say(frame);
    }

    fn add(&mut self, id: &str, folder: &Path, number: usize, name: Option<String>, size: Size, answered: u64) {
        let at = Arc::new(AtomicU64::new(0));
        let told = Arc::<Mutex<Told>>::default();
        let window = Arc::new(Mutex::new(size));
        let answers = Answers {
            id: id.to_owned(),
            link: self.link.clone(),
            at: at.clone(),
            answered,
            told: told.clone(),
            window: window.clone(),
            quiet: Arc::default(),
        };
        let shell = Shell {
            folder: folder.to_owned(),
            number,
            name,
            job: None,
            size,
            at,
            answered,
            term: new_term(size, HISTORY, answers.clone()),
            answers,
            holder: None,
            used: Instant::now(),
            rests: false,
            parser: Processor::new(),
            kept: Vec::new(),
            start: 0,
            is_new: true,
            viewers: HashMap::new(),
            told,
            said: Told::default(),
            ports: Vec::new(),
            listener: Listener::default(),
            pictures: Pictures::new(self.pictures_of(id)),
            window,
            began: None,
            noticed: None,
            runs: None,
            back: None,
            asleep: None,
        };
        self.all.insert(id.to_owned(), shell);
    }

    fn pictures_of(&self, id: &str) -> PathBuf {
        self.state.join("terminal-pictures").join(id)
    }

    /// A picture that is shown in a terminal, by the mark that is in its place.
    pub fn picture(&self, id: &str, picture: &str) -> Option<Vec<u8>> {
        let is_id = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
        (is_id(id) && is_id(picture)).then(|| std::fs::read(self.pictures_of(id).join(picture)).ok()).flatten()
    }

    fn file(&self) -> PathBuf {
        self.state.join("terminals.json")
    }

    /// What there was before this bridge: still running in the holder, or ended
    /// with the computer. Those start again where they were, below what they said.
    ///
    /// `returns` and `is_trusted` decide what starts by itself; a shell starts once someone looks.
    pub fn restore(
        link: Link,
        state: &Path,
        held: &[Value],
        usual: Usual,
        returns: &Returns,
        is_trusted: impl Fn(&Path) -> bool,
    ) -> Self {
        let mut shells = Self {
            link,
            state: state.to_owned(),
            all: HashMap::new(),
            tabs: Vec::new(),
            splits: 0,
            closed: HashMap::new(),
            usual,
            used: None,
            resting: Resting::new(state.join("terminals")),
            notices: Vec::new(),
            saved: Default::default(),
        };
        let saved: Value =
            std::fs::read(shells.file()).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        for one in saved["terminals"].as_array().into_iter().flatten() {
            let (Some(id), Some(folder)) = (one["id"].as_str(), one["folder"].as_str().map(Path::new)) else {
                continue;
            };
            // One that ended meanwhile is there as well, and says how.
            let running = held.iter().find(|held| held["id"] == id);
            let job: Option<Job> = serde_json::from_value(one["job"].clone()).ok();
            let back: Option<Back> = serde_json::from_value(one["back"].clone()).ok();
            let fate = fate(
                &Was {
                    job: job.as_ref().map(|job| (&*job.command, job.has_ended, job.again)),
                    follows: one["follows"] == true,
                    back: back.as_ref(),
                    runs: one["runs"].as_str(),
                    is_trusted: job.as_ref().is_some_and(Job::is_of_user) || is_trusted(folder),
                },
                returns,
            );
            // What only followed something ended with it.
            if running.is_none() && (matches!(fate, Fate::Gone(_)) || !folder.is_dir()) {
                shells.resting.forget(id);
                continue;
            }
            let (number, name) = (one["number"].as_u64().unwrap_or(1) as usize, one["name"].as_str());
            let answered = running.and_then(|held| held["at"].as_u64()).unwrap_or(0);
            shells.add(id, folder, number, name.map(str::to_owned), size(one), answered);
            shells.all.entry(id.to_owned()).and_modify(|shell| {
                shell.job.clone_from(&job);
                if running.is_some() {
                    (shell.runs, shell.back) = (one["runs"].as_str().map(str::to_owned), back.clone());
                }
            });
            if running.is_some() {
                shells.link.say(json!({"type": "attach", "id": id}));
                continue;
            }
            if let Some(before) = shells.resting.read(id) {
                // Leaves whatever mode a program had put it in.
                shells.show(id, &[&before, &b"\x1b[?1049l\x1b[!p\x1b[0m\r\n"[..]].concat());
            }
            // Where its shell was last, rather than where it began.
            let at = one["at"].as_str().map(PathBuf::from).filter(|at| at.is_dir());
            let at = at.unwrap_or_else(|| folder.to_owned());
            match fate {
                Fate::Runs(command) => {
                    shells.launch(id, &with_shell(shells.usual.shell(), &command, &shells.state), folder, size(one))
                }
                Fate::Types(command, _) => {
                    shells.launch(id, &shells.usual.shell(), &at, size(one));
                    // As if the user had typed it, who sees what was done.
                    shells.link.input(id, 0, Value::Null, format!("{command}\r").as_bytes());
                }
                Fate::Shell(_) => {
                    let words = shells.usual.shell();
                    shells.all.entry(id.to_owned()).and_modify(|shell| shell.asleep = Some((words, at)));
                }
                // Twice could do harm.
                Fate::Text(_) if job.is_some_and(|job| !job.has_ended) => drop(shells.exited(id, None)),
                Fate::Text(_) | Fate::Gone(_) => {}
            }
        }
        // Nobody would ever see those again.
        for one in held.iter().filter(|held| held["note"]["kind"] == "terminal") {
            if one["id"].as_str().is_none_or(|id| !shells.all.contains_key(id)) {
                shells.link.say(json!({"type": "kill", "id": one["id"]}));
            }
        }
        let tabs = saved["tabs"].as_array().into_iter().flatten();
        shells.tabs = tabs.filter_map(|tab| Pane::read(tab, &|id| shells.all.contains_key(id))).collect();
        let lost: Vec<_> = shells.all.keys().filter(|id| !shells.tabs.iter().any(|tab| tab.has(id))).cloned().collect();
        shells.tabs.extend(lost.into_iter().map(Pane::Shell));
        shells.splits = shells.tabs.iter().map(Pane::last_split).max().unwrap_or(0);
        shells
    }

    /// Writes down which there are. `follows` says which only show something else.
    pub fn save(&self, follows: impl Fn(&str) -> bool) {
        let mut frame = self.wire();
        for one in frame["terminals"].as_array_mut().into_iter().flatten() {
            let id = one["id"].as_str().unwrap_or_default().to_owned();
            if let Some(shell) = self.all.get(&id) {
                (one["columns"], one["lines"]) = (shell.size.columns.into(), shell.size.lines.into());
                one["follows"] = follows(&id).into();
                (one["runs"], one["back"]) = (json!(shell.runs), json!(shell.back));
                if let Some((_, at)) = &shell.asleep {
                    one["at"] = json!(at);
                }
            }
        }
        let frame = frame.to_string();
        if *self.saved.borrow() == frame {
            return;
        }
        self.saved.replace(frame.clone());
        if let Err(error) = crate::config::write_private(&self.file(), frame.as_bytes()) {
            crate::log!("could not save the terminals: {error}");
        }
    }

    /// What there is to know of each for a restart: its id, name, project and what will become of it.
    pub fn fates(
        &self,
        returns: &Returns,
        follows: impl Fn(&str) -> bool,
        is_trusted: impl Fn(&Path) -> bool,
    ) -> Vec<(String, String, PathBuf, Fate)> {
        let mut all: Vec<_> = self.all.iter().filter(|(id, _)| !self.closed.contains_key(*id)).collect();
        all.sort_by_key(|(_, shell)| (&shell.folder, shell.number));
        let one = |(id, shell): (&String, &Shell)| {
            let was = Was {
                job: shell.job.as_ref().map(|job| (&*job.command, job.has_ended, job.again)),
                follows: follows(id),
                back: shell.back.as_ref(),
                runs: shell.runs.as_deref(),
                is_trusted: shell.job.as_ref().is_some_and(Job::is_of_user) || is_trusted(&shell.folder),
            };
            let name = shell.name.clone().unwrap_or_else(|| format!("Terminal {}", shell.number));
            (id.clone(), name, shell.folder.clone(), fate(&was, returns))
        };
        all.into_iter().map(one).collect()
    }

    /// How what runs in one comes back, as its program says it; None takes that back.
    pub fn comes_back(&mut self, id: &str, command: Option<String>) -> bool {
        let Some(shell) = self.all.get_mut(id) else { return false };
        shell.back = command.map(|command| {
            let name = command.split_whitespace().next().unwrap_or_default().to_owned();
            Back { command: Some(command), by: "said".into(), name }
        });
        true
    }

    /// The agents that run in terminals now. True if that is different from before.
    pub fn set_agents(&mut self, mut found: HashMap<String, Back>) -> bool {
        let mut has_changed = false;
        for (id, shell) in &mut self.all {
            if shell.back.as_ref().is_some_and(|back| back.by == "said") {
                continue;
            }
            let now = found.remove(id);
            has_changed |= shell.back != now;
            shell.back = now;
        }
        has_changed
    }

    /// Writes down what they said, for after a restart of the computer. Those that
    /// say much are not written each time.
    pub fn save_output(&mut self, all: bool) {
        let closed = &self.closed;
        for (id, shell) in self.all.iter_mut().filter(|(id, shell)| shell.is_new && !closed.contains_key(*id)) {
            if !all && shell.kept.len() > KEPT / 8 {
                continue;
            }
            shell.is_new = false;
            let from = shell.kept.len().saturating_sub(KEPT);
            self.resting.write(id, &shell.kept[from..]);
        }
    }

    pub fn has(&self, id: &str) -> bool {
        self.all.contains_key(id)
    }

    /// Those that nobody looked at and that said nothing for so long go to disk. Their programs go on.
    pub fn rest(&mut self, after: Duration) {
        for (id, shell) in &mut self.all {
            let is_idle = shell.viewers.is_empty() && shell.used.elapsed() >= after;
            if !is_idle || shell.rests || self.closed.contains_key(id) {
                continue;
            }
            let extra = shell.kept.len().saturating_sub(KEPT);
            if !self.resting.write(id, &shell.kept[extra..]) {
                continue;
            }
            shell.start += extra as u64;
            (shell.kept, shell.is_new, shell.rests) = (Vec::new(), false, true);
            let small = Size { columns: 2, lines: 2, ..shell.size };
            shell.term = new_term(small, 0, shell.answers.clone());
            shell.parser = Processor::new();
        }
    }

    /// Has all of what one said again, before anything else is done with it.
    fn rouse(&mut self, id: &str) {
        let Some(shell) = self.all.get_mut(id) else { return };
        shell.used = Instant::now();
        if !std::mem::take(&mut shell.rests) {
            return;
        }
        shell.kept = self.resting.read(id).unwrap_or_default();
        shell.term = new_term(shell.size, HISTORY, shell.answers.clone());
        // What was asked then was answered then.
        shell.answers.quiet.store(true, Ordering::Relaxed);
        shell.parser.advance(&mut shell.term, &shell.kept);
        shell.answers.quiet.store(false, Ordering::Relaxed);
    }

    /// Starts the shell of one that was only there to be read since the computer started.
    fn wake(&mut self, id: &str) {
        self.rouse(id);
        let Some(shell) = self.all.get_mut(id) else { return };
        if let Some((words, folder)) = shell.asleep.take() {
            let size = shell.size;
            self.launch(id, &words, &folder, size);
        }
    }

    /// Shows a terminal to an app, from as far back as there is.
    pub fn view(&mut self, id: &str, conn: u64) -> Outgoing {
        let wants = self.all.get(id).and_then(|shell| shell.viewers.get(&conn)?.wants);
        self.wake(id);
        let mut out = Vec::new();
        if let Some(shell) = self.all.get_mut(id) {
            shell.viewers.insert(
                conn,
                Viewer { sent: shell.start, ahead: 0, since: shell.start + shell.kept.len() as u64, wants },
            );
            shell.next(id, conn, &mut out);
        }
        out
    }

    pub fn leave(&mut self, id: &str, conn: u64) -> Outgoing {
        if let Some(shell) = self.all.get_mut(id) {
            shell.used = Instant::now();
            shell.viewers.remove(&conn);
        }
        self.hand_over(id, conn)
    }

    pub fn disconnected(&mut self, conn: u64) -> Outgoing {
        let left: Vec<_> = self.all.iter().filter(|(_, shell)| shell.viewers.contains_key(&conn)).collect();
        let left: Vec<_> = left.into_iter().map(|(id, _)| id.clone()).collect();
        left.iter().flat_map(|id| self.leave(id, conn)).collect()
    }

    /// An app got a piece and can have another.
    pub fn got(&mut self, id: &str, conn: u64) -> Outgoing {
        let mut out = Vec::new();
        if let Some(shell) = self.all.get_mut(id) {
            if let Some(viewer) = shell.viewers.get_mut(&conn) {
                viewer.ahead = viewer.ahead.saturating_sub(1);
            }
            shell.next(id, conn, &mut out);
        }
        out
    }

    /// What its program printed, up to `at`.
    pub fn output(&mut self, id: &str, at: u64, bytes: &[u8]) -> Outgoing {
        let Some(shell) = self.all.get(id) else { return Vec::new() };
        // It comes in other pieces than the first time. What is asked in one
        // that has both old and new must not be taken for new.
        let (count, reached) = (shell.at.clone(), at - bytes.len() as u64);
        let old = shell.answered.saturating_sub(reached).min(bytes.len() as u64) as usize;
        let mut out = Vec::new();
        for (part, end) in [(&bytes[..old], reached + old as u64), (&bytes[old..], at)] {
            if !part.is_empty() {
                count.store(end, Ordering::Relaxed);
                let is_new = end > reached + old as u64;
                self.listen(id, part, is_new);
                let pieces = self.all.get_mut(id).map(|shell| shell.pictures.take(part)).unwrap_or_default();
                for piece in pieces {
                    match piece {
                        Piece::Plain(bytes) => out.extend(self.show(id, &bytes)),
                        Piece::Answer(answer) if is_new => drop(self.write(id, answer.as_bytes())),
                        Piece::Answer(_) => {}
                    }
                }
            }
        }
        self.link.say(json!({"type": "got", "id": id, "at": at}));
        out
    }

    /// What its program says beside what it prints. Old notices were given already.
    fn listen(&mut self, id: &str, bytes: &[u8], is_new: bool) {
        let Some(shell) = self.all.get_mut(id) else { return };
        for heard in shell.listener.take(bytes) {
            let mut told = shell.told.lock().unwrap_or_else(PoisonError::into_inner);
            match heard {
                Heard::Stands(says) => {
                    if says.is_none() {
                        shell.began = None;
                    }
                    told.says = says;
                }
                Heard::Begins(line) => {
                    (shell.began, told.says) = (Some(Instant::now()), None);
                    shell.runs = line;
                }
                Heard::Ends(code) => {
                    shell.runs = None;
                    shell.back.take_if(|back| back.by != "said");
                    // What it said on the way is no longer so, unless it was how it ended.
                    told.says.take_if(|says| !says.stand.is_over());
                    let was_long = shell.began.take().is_some_and(|began| began.elapsed() >= LONG);
                    if was_long && told.says.is_none() {
                        let stand = if code.unwrap_or(0) == 0 { Stand::Done } else { Stand::Failed };
                        told.says = Some(Says { stand, progress: None, message: None });
                    }
                }
                Heard::Notice { title, text } => {
                    drop(told);
                    if is_new && shell.noticed.is_none_or(|last| last.elapsed() >= QUIET) {
                        shell.noticed = Some(Instant::now());
                        self.notices.push(Notice { terminal: id.to_owned(), title, text });
                    }
                }
            }
        }
    }

    pub fn push_notice(&mut self, id: &str, title: String, text: String) {
        self.notices.push(Notice { terminal: id.to_owned(), title, text });
    }

    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    /// How one stands, as said with `tive say`. False if there is no such terminal.
    pub fn say(&mut self, id: &str, says: Option<Says>) -> bool {
        let shell = self.all.get_mut(id);
        shell.is_some_and(|shell| {
            // What takes back how it stands is ended by the user, who need not be told of it.
            if says.is_none() {
                shell.began = None;
            }
            shell.told.lock().unwrap_or_else(PoisonError::into_inner).says = says;
            true
        })
    }

    /// What it is called, and the project it belongs to.
    pub fn name_of(&self, id: &str) -> Option<(String, &Path)> {
        let shell = self.all.get(id)?;
        let called = shell.name.clone().or_else(|| shell.said.title.clone());
        Some((called.unwrap_or_else(|| format!("Terminal {}", shell.number)), &shell.folder))
    }

    fn show(&mut self, id: &str, bytes: &[u8]) -> Outgoing {
        self.rouse(id);
        let mut out = Vec::new();
        let Some(shell) = self.all.get_mut(id) else { return out };
        shell.is_new = true;
        shell.parser.advance(&mut shell.term, bytes);
        if let Some(folder) = folder_in(bytes) {
            shell.told.lock().unwrap_or_else(PoisonError::into_inner).folder = Some(folder);
        }
        shell.kept.extend_from_slice(bytes);
        // Now and then rather than with every byte.
        if shell.kept.len() > KEPT * 2 {
            let mut extra = shell.kept.len() - KEPT;
            // From the start of a line, not the middle of a color.
            extra += shell.kept[extra..].iter().take(4096).position(|byte| *byte == b'\n').map_or(0, |at| at + 1);
            shell.kept.drain(..extra);
            shell.start += extra as u64;
        }
        for conn in shell.viewers.keys().copied().collect::<Vec<_>>() {
            shell.next(id, conn, &mut out);
        }
        out
    }

    /// Takes away what it showed, on all devices, but for the line one types in. With `reset` also
    /// whatever mode a program left it in. A program that has all of the window draws it itself,
    /// so that is only taken from it by a reset.
    pub fn clear(&mut self, id: &str, reset: bool) -> Option<Outgoing> {
        self.rouse(id);
        let shell = self.all.get_mut(id)?;
        let is_full = shell.term.mode().contains(TermMode::ALT_SCREEN);
        if is_full && !reset {
            return Some(Vec::new());
        }
        let line = if is_full { String::new() } else { crate::term_text::at_cursor(&shell.term) };
        let how = if reset { "\x1bc" } else { "\x1b[0m\x1b[2J\x1b[3J\x1b[H" };
        shell.start += shell.kept.len() as u64;
        shell.kept.clear();
        // Apps that saw all of it get this and nothing else; one that is behind starts over.
        Some(self.show(id, format!("{how}{line}").as_bytes()))
    }

    /// Whether what it printed sounds as if something can be reached now.
    pub fn sounds_like_a_server(bytes: &[u8]) -> bool {
        let words: [&[u8]; 6] = [b"localhost", b"127.0.0.1", b"0.0.0.0", b"http://", b"listening", b"port "];
        let small = bytes.to_ascii_lowercase();
        words.iter().any(|word| small.windows(word.len()).any(|part| part == *word))
    }

    /// Which ports belong to which terminal. True if that is news.
    pub fn set_ports(&mut self, mut found: HashMap<String, Vec<u16>>) -> bool {
        let mut is_new = false;
        for (id, shell) in &mut self.all {
            let ports = found.remove(id).unwrap_or_default();
            is_new |= shell.ports != ports;
            shell.ports = ports;
        }
        is_new
    }

    pub fn has_ports(&self) -> bool {
        self.all.values().any(|shell| !shell.ports.is_empty())
    }

    /// The project one belongs to, also if it was closed a moment ago.
    pub fn project_of(&self, id: &str) -> Option<PathBuf> {
        self.all.get(id).map(|shell| shell.folder.clone())
    }

    /// Where the shell of one is now.
    pub fn folder_of(&self, id: &str) -> Option<PathBuf> {
        let shell = self.all.get(id)?;
        shell.told.lock().unwrap_or_else(PoisonError::into_inner).folder.clone().filter(|folder| folder.is_dir())
    }

    /// Whether a program calls itself something else now, or rang. The apps are to be told then.
    pub fn is_called_anew(&self, id: &str) -> bool {
        self.all.get(id).is_some_and(|shell| *shell.told.lock().unwrap_or_else(PoisonError::into_inner) != shell.said)
    }

    pub fn take_titles(&mut self) {
        for shell in self.all.values_mut() {
            shell.said = shell.told.lock().unwrap_or_else(PoisonError::into_inner).clone();
        }
    }

    /// Someone types there, and so has heard it. True if that is news.
    pub fn heard(&mut self, id: &str) -> bool {
        let Some(shell) = self.all.get_mut(id) else { return false };
        self.used = Some(id.to_owned());
        let mut told = shell.told.lock().unwrap_or_else(PoisonError::into_inner);
        told.rang = false;
        // What it works on goes on; how it ended, or that it waited, was seen.
        told.says.take_if(|says| says.stand != Stand::Working);
        let is_news = shell.said.rang || shell.said.says != told.says;
        (shell.said.rang, shell.said.says) = (false, told.says.clone());
        is_news
    }

    pub fn input(&mut self, id: &str, data: &str) {
        if let Ok(bytes) = BASE64_STANDARD.decode(data) {
            self.write(id, &bytes);
        }
    }

    /// How large one is, for someone who does not change that.
    pub fn size_for(&self, id: &str, conn: u64) -> Outgoing {
        let size = self.all.get(id).map(|shell| shell.size);
        let frame = size
            .map(|size| json!({"type": "terminal_size", "terminal": id, "columns": size.columns, "lines": size.lines}));
        frame.map(|frame| (conn, frame)).into_iter().collect()
    }

    pub fn resize(&mut self, id: &str, conn: u64, command: &Value) -> Outgoing {
        let size = size(command);
        let Some(shell) = self.all.get_mut(id) else { return Vec::new() };
        shell.viewers.entry(conn).and_modify(|viewer| viewer.wants = Some(size));
        // Whoever works in it keeps it as it is, also if someone else has a look.
        let is_held = shell
            .holder
            .is_some_and(|(holder, at)| holder != conn && shell.viewers.contains_key(&holder) && at.elapsed() < HOLDS);
        if is_held {
            return self.size_for(id, conn);
        }
        shell.holder = Some((conn, Instant::now()));
        self.set_size(id, size)
    }

    /// Someone types there, or says that they want it in their size: it is theirs from now on.
    pub fn take_over(&mut self, id: &str, conn: u64) -> Outgoing {
        let Some(shell) = self.all.get_mut(id) else { return Vec::new() };
        let Some(viewer) = shell.viewers.get(&conn) else { return Vec::new() };
        shell.holder = Some((conn, Instant::now()));
        viewer.wants.map(|size| self.set_size(id, size)).unwrap_or_default()
    }

    /// Whose size it has.
    pub fn holder_of(&self, id: &str) -> Option<u64> {
        self.all.get(id)?.holder.map(|(conn, _)| conn)
    }

    /// Whoever it was sized for is gone, and those who still look have room for something else.
    fn hand_over(&mut self, id: &str, gone: u64) -> Outgoing {
        let Some(shell) = self.all.get_mut(id).filter(|shell| shell.holder.is_some_and(|(conn, _)| conn == gone))
        else {
            return Vec::new();
        };
        shell.holder = None;
        let next = shell.viewers.iter().filter(|(_, viewer)| viewer.wants.is_some()).map(|(conn, _)| *conn).max();
        next.map(|next| self.take_over(id, next)).unwrap_or_default()
    }

    fn set_size(&mut self, id: &str, mut size: Size) -> Outgoing {
        let Some(shell) = self.all.get_mut(id) else { return Vec::new() };
        if size.cell.0 == 0 || size.cell.1 == 0 {
            size.cell = shell.size.cell;
        }
        if shell.size == size {
            return Vec::new();
        }
        shell.size = size;
        *shell.window.lock().unwrap_or_else(PoisonError::into_inner) = size;
        if size.cell.0 > 0 {
            shell.pictures.cell = size.cell;
        }
        let mut frame = wire_size(size);
        (frame["type"], frame["id"]) = ("resize".into(), id.into());
        self.link.say(frame);
        shell.term.resize(Cells(size));
        let frame = json!({"type": "terminal_size", "terminal": id, "columns": size.columns, "lines": size.lines});
        shell.viewers.keys().map(|conn| (*conn, frame.clone())).collect()
    }

    /// The holder says when it has ended. Returns whether it was over already.
    pub fn close(&mut self, id: &str) -> bool {
        let Some(shell) = self.all.get_mut(id) else { return false };
        if shell.job.take().is_some_and(|job| job.has_ended) {
            self.ended(id);
            return true;
        }
        self.link.say(json!({"type": "hangup", "id": id}));
        false
    }

    /// Out of sight, but it goes on until `end_closed`. Returns what it is called.
    pub fn put_away(&mut self, id: &str) -> Option<String> {
        self.rouse(id);
        let at = self.tabs.iter().position(|tab| tab.has(id))?;
        let shell = self.all.get_mut(id)?;
        shell.viewers.clear();
        // What it said is not to be found by a bridge that no longer knows of it.
        shell.is_new = true;
        self.resting.forget(id);
        let name = shell.name.clone().unwrap_or_else(|| match shell.number {
            1 => "Terminal".into(),
            number => format!("Terminal {number}"),
        });
        let tab = self.tabs.remove(at);
        self.closed.insert(id.to_owned(), Closed { tab: tab.clone(), at, until: Instant::now() + undo_time() });
        self.tabs.splice(at..at, tab.without(id));
        Some(name)
    }

    /// Back where it was, or in a tab of its own if that has changed since.
    pub fn reopen(&mut self, id: &str) -> bool {
        let Some(Closed { tab, at, .. }) = self.closed.remove(id) else { return false };
        let beside: Vec<_> = tab.shells().into_iter().filter(|shell| *shell != id).map(str::to_owned).collect();
        match self.tabs.iter().position(|tab| !beside.is_empty() && tab.shells() == beside) {
            Some(now) => self.tabs[now] = tab,
            None => self.tabs.insert(at.min(self.tabs.len()), Pane::Shell(id.to_owned())),
        }
        true
    }

    /// Another project has it from now on. What runs in it goes on where it is.
    pub fn move_to(&mut self, id: &str, folder: &Path) {
        if let Some(shell) = self.all.get_mut(id) {
            shell.folder = folder.to_owned();
        }
    }

    /// Ends what was closed long enough ago.
    pub fn end_closed(&mut self) {
        let over = self.closed.iter().filter(|(_, closed)| closed.until <= Instant::now());
        let over: Vec<_> = over.map(|(id, _)| id.clone()).collect();
        over.iter().for_each(|id| self.ended(id));
    }

    pub fn set_usual(&mut self, usual: Usual) {
        self.usual = usual;
    }

    /// Who looks at which.
    pub fn viewers(&self) -> Vec<(String, u64)> {
        let of =
            |(id, shell): (&String, &Shell)| shell.viewers.keys().map(|conn| (id.clone(), *conn)).collect::<Vec<_>>();
        self.all.iter().flat_map(of).collect()
    }

    pub fn ids(&self) -> Vec<String> {
        self.all.keys().cloned().collect()
    }

    pub fn ended(&mut self, id: &str) {
        self.link.say(json!({"type": "kill", "id": id}));
        self.resting.forget(id);
        std::fs::remove_dir_all(self.pictures_of(id)).ok();
        self.all.remove(id);
        self.closed.remove(id);
        self.tabs = std::mem::take(&mut self.tabs).into_iter().filter_map(|tab| tab.without(id)).collect();
    }
}

#[cfg(unix)]
fn shell() -> Vec<String> {
    let usual = ["/bin/zsh", "/bin/bash", "/bin/sh"].into_iter().find(|shell| Path::new(shell).exists());
    // As a login shell: a service has none of the PATH set up for one.
    vec![std::env::var("SHELL").unwrap_or_else(|_| usual.unwrap_or("/bin/sh").into()), "-l".into()]
}

/// A command with all that the user's own shell sets up.
///
/// That puts the folders of the system first, so ours goes before them again: what the
/// command opens is to land in Tive (see `opener.rs`).
fn with_shell(mut words: Vec<String>, line: &str, state: &Path) -> Vec<String> {
    let folder = crate::cli::folder(state).to_string_lossy().into_owned();
    let program = name_of_program(&words[0]);
    // All of these understand it the same way.
    let is_known = ["sh", "bash", "zsh", "fish", "dash", "ksh"].contains(&&*program);
    let line = match crate::opener::NAME.filter(|_| is_known && !folder.contains(['\'', ':'])) {
        Some(name) => format!("export PATH='{folder}':\"$PATH\" BROWSER='{folder}/{name}'\n{line}"),
        None => line.to_owned(),
    };
    let runs = match &*program {
        "powershell" | "pwsh" => "-Command",
        "cmd" => "/C",
        _ => "-c",
    };
    words.extend([runs.to_owned(), line]);
    words
}

#[cfg(windows)]
fn shell() -> Vec<String> {
    vec!["powershell.exe".into()]
}

#[cfg(test)]
mod tests {
    use super::{Instant, Link, Pane, Returns, Shells, Usual, folder_in, with_shell, worth};
    use serde_json::json;

    #[test]
    fn the_folder_of_a_shell_is_taken_from_what_it_says() {
        let here =
            std::env::temp_dir().canonicalize().unwrap().join(format!("tive at {}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&here).unwrap();
        let said = |host: &str, end: &str| {
            format!("a\u{1b}]7;file://{host}{}{end}b", here.to_string_lossy().replace(' ', "%20")).into_bytes()
        };
        #[cfg(unix)]
        {
            assert_eq!(folder_in(&said("", "\u{7}")), Some(here.clone()));
            assert_eq!(folder_in(&said("localhost", "\u{1b}\\")), Some(here.clone()));
        }
        assert_eq!(folder_in(&said("other-computer", "\u{7}")), None);
        assert_eq!(folder_in(b"\x1b]7;file:///no/such/folder\x07"), None);
        std::fs::remove_dir_all(here).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn a_shell_of_ones_own_is_read_and_started_as_it_wants() {
        let before = Usual { follows: true, ..Usual::default() };
        let read = |line: serde_json::Value| Usual::read(&line, &before);
        let usual = read(json!({"program": "/bin/sh", "env": "A=1 B='two words' C="})).unwrap();
        let env: Vec<_> = usual.env.iter().map(|(name, value)| format!("{name}:{value}")).collect();
        assert_eq!((env.join(","), usual.follows), ("A:1,B:two words,C:".into(), true));
        assert_eq!(usual.shell(), ["/bin/sh", "-l"]);
        let run = with_shell(usual.shell(), "ls", std::path::Path::new("/x"));
        assert!(run[..3] == ["/bin/sh", "-l", "-c"] && run[3].ends_with("ls"));
        let own = Usual { program: "/bin/sh -i".into(), ..Usual::default() };
        assert_eq!(own.shell(), ["/bin/sh", "-i"]);
        assert!(read(json!({"program": "/no/such/shell"})).is_err() && read(json!({"env": "1A=2"})).is_err());
        assert!(read(json!({"env": "word"})).is_err() && read(json!({"program": ""})).unwrap().program.is_empty());
    }

    #[test]
    fn what_sounds_like_a_server_is_looked_at() {
        assert!(Shells::sounds_like_a_server(b"  Local: http://LOCALHOST:5173/"));
        assert!(Shells::sounds_like_a_server(b"Listening on 3000") && !Shells::sounds_like_a_server(b"total 16"));
    }

    #[test]
    fn only_titles_that_say_something_are_shown() {
        assert_eq!(worth("cargo test").as_deref(), Some("cargo test"));
        assert_eq!(worth(" vim: a.rs\u{7} ").as_deref(), Some("vim: a.rs"));
        assert_eq!((worth("me@mac:~/shop"), worth("~/shop"), worth("  ")), (None, None, None));
    }

    #[test]
    fn panes_split_and_close_up_again() {
        let tab = Pane::Shell("a".into()).split("a", false, 1, "b").split("b", true, 2, "c");
        let mut tab = tab.split("nobody", true, 3, "d");
        tab.resize(1, 2.);
        assert_eq!(
            tab.wire(),
            json!({"split": 1, "column": false, "ratio": 0.9, "parts": [{"terminal": "a"},
                {"split": 2, "column": true, "ratio": 0.5, "parts": [{"terminal": "b"}, {"terminal": "c"}]}]})
        );
        let tab = tab.without("b").unwrap().without("a").unwrap();
        assert_eq!(tab.wire(), json!({"terminal": "c"}));
        assert!(tab.without("c").is_none());
    }

    #[test]
    fn what_was_closed_comes_back_where_it_was() {
        let state = std::env::temp_dir().join(format!("tive-shells-{}", uuid::Uuid::new_v4()));
        let mut shells = Shells::restore(Link::none(), &state, &[], Usual::default(), &Returns::default(), |_| true);
        let mut start = |beside: &str| {
            shells.run(&uuid::Uuid::new_v4().to_string(), &["sh".to_owned()], &state, &json!({"beside": beside}))
        };
        let (a, b, c) = (start("").unwrap(), start("").unwrap(), start("").unwrap());
        let d = start(&b).unwrap();
        let before = shells.wire();
        for id in [&a, &b, &c, &d] {
            assert!(shells.put_away(id).is_some());
            assert!(!shells.wire().to_string().contains(&**id), "nobody sees it");
            assert!(shells.reopen(id) && !shells.reopen(id));
            assert_eq!(shells.wire(), before);
        }
        // Both of one tab: the second finds what it was beside, the first finds nothing.
        assert!(shells.put_away(&b).is_some() && shells.put_away(&d).is_some());
        assert!(shells.reopen(&d) && shells.reopen(&b));
        assert_eq!(shells.wire()["tabs"], before["tabs"]);
        // It is not ended too early, and then for good.
        shells.put_away(&a);
        shells.end_closed();
        assert!(shells.all.contains_key(&a));
        shells.closed.get_mut(&a).unwrap().until = Instant::now();
        shells.end_closed();
        assert!(!shells.all.contains_key(&a) && !shells.reopen(&a));
    }

    #[test]
    fn one_that_nobody_needs_rests_on_disk_and_is_back_as_it_was() {
        let state = std::env::temp_dir().join(format!("tive-rests-{}", uuid::Uuid::new_v4()));
        let mut shells = Shells::restore(Link::none(), &state, &[], Usual::default(), &Returns::default(), |_| true);
        let id = shells.run("a1", &["sh".to_owned()], &state, &json!({})).unwrap();
        let line = "all of what it said, \u{1b}[31min red\u{1b}[0m\r\n".repeat(20_000);
        shells.output(&id, line.len() as u64, line.as_bytes());
        // It rang and asked for something, which is over and done with.
        let asks = b"\x07\x1b[6n last";
        shells.output(&id, (line.len() + asks.len()) as u64, asks);
        shells.take_titles();
        let (text, wire) = (shells.text(&id, 50).unwrap(), shells.wire());
        let end = shells.all[&id].start + shells.all[&id].kept.len() as u64;
        shells.rest(std::time::Duration::ZERO);
        let shell = &shells.all[&id];
        assert!(shell.rests && shell.kept.capacity() == 0);
        assert_eq!(shells.wire(), wire, "nobody sees it");
        shells.all.get_mut(&id).unwrap().told.lock().unwrap().rang = false;
        let begun = Instant::now();
        assert_eq!(shells.text(&id, 50).unwrap(), text);
        assert!(begun.elapsed().as_millis() < 1500, "{:?}", begun.elapsed());
        let shell = &shells.all[&id];
        assert_eq!(shell.start + shell.kept.len() as u64, end, "apps go on where they were");
        assert!(!shell.told.lock().unwrap().rang);
        // One that someone looks at stays.
        shells.view(&id, 1);
        shells.rest(std::time::Duration::ZERO);
        assert!(!shells.all[&id].rests);
        std::fs::remove_dir_all(state).ok();
    }
}
