//! What agents changed: files, their diffs, and the way from there to a pull
//! request. A panel at the right of the page.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, Entity, FontWeight, HighlightStyle, ListAlignment, ListState, MouseButton, ObjectFit,
    RenderImage, SharedString, StyledText, Subscription, Window, div, img, list, prelude::*, px,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tive_core::diff::{self, Kind, Line};
use tive_core::highlight::{Token, highlight};
use tive_core::kind;
use tive_core::replica::{LineComment as Comment, Pull, PullRow};

use crate::glass::{Glass, Material as _};
use crate::history::Past;
use crate::input::{InputEvent, TextInput};
use crate::lang::tr;
use crate::motion::{self, Glide};
use crate::palette::tidy_title;
use crate::panel::{EDGE, Tool};
use crate::parts::DraggedFile;
use crate::prefs::Prefs;
use crate::theme::{MONO, Theme};
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::workspace::Workspace;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct File {
    path: String,
    old_path: Option<String>,
    status: String,
    additions: u32,
    deletions: u32,
    binary: bool,
    /// Chosen for the next commit: `all` of it, or `some`.
    staged: Option<String>,
}

/// A line of a diff: its number, and whether it was removed.
type Chosen = HashSet<(u32, bool)>;

/// How the repository stands.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Standing {
    is_repo: bool,
    root: PathBuf,
    pub branch: Option<String>,
    upstream: Option<String>,
    pub default_branch: Option<String>,
    remote: Option<String>,
    ahead: u32,
    /// Commits that are on no other branch.
    own_commits: u32,
    pub files: Vec<File>,
    /// Files that are too many to be told.
    pub more: u32,
    /// How many files are chosen, or some of them.
    staged: u32,
    /// What git is in the middle of, such as a merge.
    pub unfinished: Option<String>,
}

impl Standing {
    pub fn conflicts(&self) -> usize {
        self.files.iter().filter(|file| file.status == "conflict").count()
    }
}

#[derive(Clone)]
enum Row {
    File(usize),
    /// A line of the diff of a file.
    Line(usize, usize),
    /// Said instead of a diff.
    Note(&'static str),
    /// A picture as it was, and as it is.
    Pictures(usize),
    /// How many files are not listed.
    More(u32),
    /// A comment, below the line it is about.
    Comment(usize),
    /// Where one is being written.
    Writing,
    /// A diff on its way open or closed: as much of it as fits on the screen,
    /// uncovered from the top.
    Curtain(usize),
}

/// A line of a diff, with what it takes to draw it.
pub struct Shown {
    line: Line,
    text: SharedString,
    colors: OnceCell<Vec<(Range<usize>, Token)>>,
}

impl Shown {
    fn new(line: Line) -> Self {
        // Tabs as wide as most code has them.
        let text = line.text.replace('\t', "    ");
        let text = if text.is_empty() { " ".into() } else { text.into() };
        Self { line, text, colors: OnceCell::new() }
    }
}

/// A picture on one side of a change.
#[derive(Clone)]
pub enum Side {
    Loading,
    There(Arc<RenderImage>),
    /// It was new, or is gone, or cannot be shown.
    None,
}

/// Files that a picture says more of than words.
fn is_picture(path: &str) -> bool {
    let end = path.rsplit('.').next().unwrap_or_default().to_lowercase();
    ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "tif", "tiff", "heic"].contains(&&*end)
}

const BINARY: &str = "Not text, so there is nothing to show";
const NO_LINES: &str = "Only its name or permissions changed";
/// How high a picture is at most.
const SIDE: f32 = 220.;
const LOADING: &str = "Loading…";

/// A comment that is being written.
struct Writing {
    about: Comment,
    field: Entity<TextInput>,
    _typed: Subscription,
}

struct Unfolding {
    path: String,
    opens: bool,
    share: Glide,
    now: f32,
}

pub struct Changes {
    pub sid: Option<String>,
    /// Only what the last turn changed.
    turn: bool,
    /// To choose that from.
    pub strip: ui::Strip,
    /// Nothing has arrived yet.
    pub loading: bool,
    pub standing: Standing,
    pub open: HashSet<String>,
    pub diffs: HashMap<String, Rc<Vec<Shown>>>,
    pub pictures: HashMap<String, [Side; 2]>,
    /// The lines of those that go into the next commit.
    chosen: HashMap<String, Chosen>,
    /// What was committed is shown, or one commit of it.
    pub past: Option<Past>,
    /// What of all this was shown last, so that the next comes from its side.
    shows: crate::motion::Turn,
    /// Files whose diff takes so long that it has to be said.
    late: HashSet<String>,
    /// The diff that is opening or closing, and how much of it shows.
    unfolding: Option<Unfolding>,
    /// They wait to be sent, and are the same on all devices.
    comments: Vec<Comment>,
    writing: Option<Writing>,
    rows: Rc<Vec<Row>>,
    list: ListState,
    /// Of the list, which cannot be asked while it draws.
    room: gpui::Size<gpui::Pixels>,
    message: Entity<TextInput>,
    /// The name of a new branch to commit to.
    branch: Option<Entity<TextInput>>,
    /// Asked to be sure: this file, or everything if empty.
    pub confirming: Option<String>,
    /// The chat works in a copy of the project.
    copy: bool,
    /// A commit, push or pull request is on its way.
    pub working: bool,
    /// The page about the pull request is shown, rather than files.
    pub pulls: bool,
    pub pull: Option<Pull>,
    /// One of others that is looked at instead, by its number.
    pub pull_other: Option<u64>,
    /// The open ones of the project, and how it usually merges.
    pub pull_rows: Vec<PullRow>,
    pub pull_how: String,
    /// What is said in a review.
    pub pull_words: Entity<TextInput>,
    /// It was asked for, and has not been told yet.
    pub pull_loading: bool,
    /// When it was asked for last.
    pub pull_at: Option<std::time::Instant>,
    /// Why it cannot be told.
    pub pull_problem: Option<String>,
    _typed: Subscription,
}

/// What the one button of the footer does next.
#[derive(Clone, Copy, PartialEq)]
enum Next {
    Commit,
    Push,
    PullRequest,
    /// Bring the branch of a copy into the project.
    Merge,
    /// It is in the project, so the copy can go.
    RemoveCopy,
}

impl Changes {
    /// What is not committed below a folder, by path from there, with how each stands. Nothing while
    /// something else is on the page.
    pub fn marks(&self, folder: &Path) -> HashMap<String, &str> {
        if self.turn || self.past.is_some() {
            return HashMap::new();
        }
        // Git says where a folder really is, which it may be called otherwise.
        let real = folder.canonicalize().ok().filter(|_| !self.standing.root.starts_with(folder));
        let folder = real.filter(|real| real.starts_with(&self.standing.root)).unwrap_or_else(|| folder.to_owned());
        let of = |file: &'_ File| {
            let whole = self.standing.root.join(&file.path);
            Some(whole.strip_prefix(&folder).ok()?.to_string_lossy().replace('\\', "/"))
        };
        self.standing.files.iter().filter_map(|file| Some((of(file)?, &*file.status))).collect()
    }

    pub fn rebuild(&mut self) {
        let mut rows = Vec::new();
        for (ix, file) in self.standing.files.iter().enumerate() {
            rows.push(Row::File(ix));
            if !self.open.contains(&file.path) {
                continue;
            }
            if self.unfolding.as_ref().is_some_and(|it| it.path == file.path) {
                rows.push(Row::Curtain(ix));
                continue;
            }
            match self.diffs.get(&file.path) {
                _ if file.binary && self.pictures.contains_key(&file.path) => rows.push(Row::Pictures(ix)),
                _ if file.binary => rows.push(Row::Note(BINARY)),
                Some(lines) if lines.is_empty() => rows.push(Row::Note(NO_LINES)),
                Some(lines) => {
                    for (at, shown) in lines.iter().enumerate() {
                        rows.push(Row::Line(ix, at));
                        let is_here = |one: &Comment| is_about(one, &file.path, &shown.line);
                        let writes = self.writing.as_ref().is_some_and(|writing| is_here(&writing.about));
                        if writes {
                            rows.push(Row::Writing);
                        } else {
                            rows.extend(self.comments.iter().position(is_here).map(Row::Comment));
                        }
                    }
                }
                // It opens once it is here, which is mostly at once.
                None if !self.late.contains(&file.path) => {}
                None => rows.push(Row::Note(LOADING)),
            }
        }
        if self.standing.more > 0 {
            rows.push(Row::More(self.standing.more));
        }
        let at = self.list.logical_scroll_top();
        self.list.reset(rows.len());
        self.rows = Rc::new(rows);
        if at.item_ix < self.rows.len() {
            self.list.scroll_to(at);
        }
    }

    fn unfold(&mut self, path: &str, opens: bool) {
        // Whoever changes their mind halfway goes on from there.
        if let Some(it) = self.unfolding.as_mut().filter(|it| it.path == path) {
            it.opens = opens;
            return;
        }
        let start = if opens { 0. } else { 1. };
        self.unfolding = Some(Unfolding { path: path.to_owned(), opens, share: Glide::calm(start), now: start });
    }

    /// Moves on what is opening or closing.
    fn step(&mut self, window: &Window, cx: &gpui::App) {
        let Some(unfolding) = &mut self.unfolding else { return };
        let target = if unfolding.opens { 1. } else { 0. };
        unfolding.now = unfolding.share.to(target, window, cx);
        if unfolding.share.is_there() {
            let (path, opens) = (unfolding.path.clone(), unfolding.opens);
            self.unfolding = None;
            if !opens {
                self.open.remove(&path);
            }
            return self.rebuild();
        }
        if let Some(at) = self.rows.iter().position(|row| matches!(row, Row::Curtain(_))) {
            self.list.remeasure_items(at..at + 1);
        }
    }

    /// The first lines of a diff that fill the screen, or what is said instead,
    /// and as much of them as shows by now.
    fn curtain(&self, at: usize, theme: &Theme, size: f32) -> AnyElement {
        let file = &self.standing.files[at];
        let Some(it) = &self.unfolding else { return div().into_any_element() };
        let fits = (f32::from(self.room.height) / line_height(size)).ceil() as usize + 1;
        let content = match self.diffs.get(&file.path) {
            _ if file.binary && self.pictures.contains_key(&file.path) => self.sides(at, theme),
            _ if file.binary => note(BINARY, theme),
            Some(lines) if lines.is_empty() => note(NO_LINES, theme),
            Some(lines) => {
                let language = kind::language(&file.path);
                let shown = lines.iter().take(fits).map(|line| render_line(line, &language, theme, size));
                div().flex().flex_col().children(shown).when(lines.len() <= fits, |d| d.pb(px(8.)))
            }
            None => note(LOADING, theme),
        };
        // A little of it is only a hint, so that a short one does not pop up.
        let soft = (it.now * f32::from(self.room.height) / 64.).min(1.);
        let content = div().w(self.room.width).opacity(soft).child(content).into_any_element();
        motion::unfolds(it.now, self.room, content).into_any_element()
    }

    /// A picture before and after, beside each other, or the only one there is.
    fn sides(&self, at: usize, theme: &Theme) -> gpui::Div {
        let file = &self.standing.files[at];
        let row = div().pl(px(32.)).pr(px(10.)).py(px(8.)).w_full().flex().gap(px(12.));
        let Some(sides) = self.pictures.get(&file.path) else { return row };
        let words = |text: &str| div().text_size(ui::words(11.5)).text_color(theme.faint).child(tr(text.to_owned()));
        let shown = sides.iter().zip(["Before", "Now"]).filter_map(|(side, name)| {
            let picture = match side {
                Side::None => return None,
                Side::Loading => div().h(px(SIDE)).w_full().rounded(px(8.)).bg(theme.raised).into_any_element(),
                Side::There(picture) => {
                    let size = picture.size(0);
                    let shape = size.width.0 as f32 / size.height.0.max(1) as f32;
                    // As wide as there is room, and never higher than that.
                    let room = div().w_full().max_w(px(SIDE * shape)).aspect_ratio(shape);
                    let picture = img(picture.clone()).size_full().object_fit(ObjectFit::Contain);
                    room.child(picture.rounded(px(8.))).into_any_element()
                }
            };
            Some(div().flex_1().min_w_0().flex().flex_col().gap(px(5.)).child(words(name)).child(picture))
        });
        let shown: Vec<_> = shown.collect();
        if shown.is_empty() {
            return note(BINARY, theme);
        }
        row.children(shown)
    }

    /// The keyboard is in the commit message.
    pub fn is_typing(&self, window: &Window, cx: &gpui::App) -> bool {
        let fields = [
            Some(&self.message),
            self.branch.as_ref(),
            self.writing.as_ref().map(|writing| &writing.field),
            Some(&self.pull_words),
        ];
        fields.into_iter().flatten().any(|field| gpui::Focusable::focus_handle(field.read(cx), cx).is_focused(window))
    }

    /// Whether the next step is a pull request.
    pub fn can_propose(&self) -> bool {
        self.next() == Some(Next::PullRequest)
    }

    fn next(&self) -> Option<Next> {
        let s = &self.standing;
        let shares = s.remote.is_some() && s.branch.is_some();
        let is_side_branch = s.branch.is_some() && s.branch != s.default_branch;
        match () {
            // What the last turn did is not all there is to know for a next step.
            () if self.turn || self.past.is_some() || s.unfinished.is_some() => None,
            () if !s.files.is_empty() => Some(Next::Commit),
            () if self.copy && s.own_commits == 0 => Some(Next::RemoveCopy),
            () if self.copy => Some(Next::Merge),
            () if shares && (s.ahead > 0 || s.upstream.is_none()) => Some(Next::Push),
            () if shares && is_side_branch => Some(Next::PullRequest),
            () => None,
        }
    }
}

impl Workspace {
    pub fn show_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.changes.is_some() {
            return self.refresh_changes(cx);
        }
        let message = cx.new(|cx| TextInput::new("What changed?", "", cx));
        let typed = cx.subscribe_in(&message, window, |this, _, event, window, cx| match event {
            InputEvent::Submit => this.git_next(cx),
            InputEvent::Cancel => this.focus_main(window, cx),
            _ => cx.notify(),
        });
        self.changes = Some(Changes {
            sid: None,
            turn: false,
            strip: ui::Strip::default(),
            loading: true,
            standing: Standing::default(),
            open: HashSet::new(),
            diffs: HashMap::new(),
            pictures: HashMap::new(),
            chosen: HashMap::new(),
            past: None,
            shows: Default::default(),
            late: HashSet::new(),
            unfolding: None,
            comments: Vec::new(),
            writing: None,
            rows: Rc::default(),
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            room: gpui::Size::default(),
            message,
            branch: None,
            confirming: None,
            copy: false,
            working: false,
            pulls: false,
            pull: None,
            pull_other: None,
            pull_rows: Vec::new(),
            pull_how: String::new(),
            pull_words: cx.new(|cx| TextInput::new("What do you say to it?", "", cx)),
            pull_loading: false,
            pull_at: None,
            pull_problem: None,
            _typed: typed,
        });
        self.refresh_changes(cx);
        cx.notify();
    }

    /// Asks again, for the chat that is open now.
    pub fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        let sid = self.transcript.read(cx).replica.open.clone();
        let Some(changes) = self.changes.as_mut().filter(|_| sid.is_some()) else { return };
        if changes.sid != sid {
            changes.sid = sid;
            changes.loading = true;
            changes.turn = false;
            changes.working = false;
            changes.confirming = None;
            (changes.pulls, changes.pull, changes.pull_problem) = (false, None, None);
            (changes.pull_other, changes.pull_at) = (None, None);
            changes.pull_rows.clear();
            changes.past = None;
            changes.standing = Standing::default();
            changes.open.clear();
            changes.diffs.clear();
            changes.pictures.clear();
            changes.writing = None;
            changes.comments = self.transcript.read(cx).replica.comments.clone();
            changes.rebuild();
        }
        let scope = changes.turn.then_some("turn");
        self.command("changes", json!({"scope": scope}), cx);
    }

    /// An answer of the bridge about the open chat.
    pub fn git_answered(&mut self, frame: &Value, cx: &mut Context<Self>) {
        let copy = self.transcript.read(cx).replica.meta.worktree.is_some();
        let Some(changes) = &mut self.changes else { return };
        changes.copy = copy;
        let asks_title = changes.next() == Some(Next::PullRequest);
        let hint = if asks_title { "Title" } else { "Commit message" };
        changes.message.update(cx, |message, _| message.set_placeholder(hint.into()));
        match frame["type"].as_str() {
            Some("changes") => {
                if (frame["scope"] == "turn") != changes.turn {
                    return;
                }
                if let Some(past) = &changes.past {
                    // Something was done there, or an agent did it.
                    changes.working = false;
                    let is_list = past.open.is_none();
                    if let Some(note) = frame["note"].as_str() {
                        self.show_toast(note.to_owned(), cx);
                    }
                    if is_list {
                        self.ask_past(0, cx);
                    }
                    return cx.notify();
                }
                changes.loading = false;
                let before = std::mem::take(&mut changes.standing);
                changes.standing = Standing::deserialize(frame).unwrap_or_default();
                // A diff is only out of date if its file changed.
                let files = &changes.standing.files;
                changes.diffs.retain(|path, _| {
                    // What is chosen of it is told apart from its lines.
                    let of = |files: &[File]| {
                        files.iter().find(|file| file.path == *path).map(|file| File { staged: None, ..file.clone() })
                    };
                    of(files).is_some() && of(files) == of(&before.files)
                });
                changes.open.retain(|path| files.iter().any(|file| file.path == *path));
                // A short list is best read at once.
                if before.files.is_empty() && files.len() <= 3 && files.iter().all(|f| f.additions + f.deletions < 200)
                {
                    changes.open.extend(files.iter().map(|file| file.path.clone()));
                }
                let was =
                    |path: &str| before.files.iter().find(|file| file.path == path).and_then(|f| f.staged.clone());
                let is_new = |path: &String| {
                    let file = files.iter().find(|file| file.path == *path);
                    !changes.diffs.contains_key(path) || file.is_some_and(|file| file.staged != was(path))
                };
                let missing: Vec<_> = changes.open.iter().filter(|path| is_new(path)).cloned().collect();
                if changes.working && !frame["note"].is_null() {
                    changes.message.update(cx, |message, cx| message.set_text("", cx));
                    changes.branch = None;
                }
                changes.working = false;
                changes.rebuild();
                for path in missing {
                    self.ask_diff(&path, cx);
                }
                if let Some(note) = frame["note"].as_str() {
                    self.show_toast(note.to_owned(), cx);
                }
            }
            Some("diff") => {
                let looked_at = changes.past.as_ref().and_then(|past| past.open.as_ref()).map(|one| &*one.id);
                if (frame["scope"] == "turn") != changes.turn || frame["commit"].as_str() != looked_at {
                    return;
                }
                let lines = diff::parse(frame["diff"].as_str().unwrap_or_default());
                let path = frame["path"].as_str().unwrap_or_default().to_owned();
                if changes.open.contains(&path) && !changes.diffs.contains_key(&path) {
                    changes.unfold(&path, true);
                }
                changes.late.remove(&path);
                let numbers = |key: &str| Vec::<u32>::deserialize(&frame["staged"][key]).unwrap_or_default();
                let added = numbers("added").into_iter().map(|line| (line, false));
                let chosen = added.chain(numbers("removed").into_iter().map(|line| (line, true)));
                changes.chosen.insert(path.clone(), chosen.collect());
                changes.diffs.insert(path, Rc::new(lines.into_iter().map(Shown::new).collect()));
                changes.rebuild();
            }
            Some("git_log" | "faces" | "commit_files") => return self.past_told(frame, cx),
            Some("pulls") => {
                changes.pull_rows = Deserialize::deserialize(&frame["pulls"]).unwrap_or_default();
                if let Some(how) = frame["how"].as_str() {
                    changes.pull_how = how.to_owned();
                }
            }
            // Of another one than is looked at by now.
            Some("pull") if frame["number"].as_u64() != changes.pull_other => {}
            Some("pull") => {
                (changes.working, changes.pull_loading, changes.pull_problem) = (false, false, None);
                if frame["note"].is_string() {
                    changes.pull_words.update(cx, |words, cx| words.set_text("", cx));
                }
                changes.pull = serde_json::from_value(frame["pull"].clone()).ok();
                if let Some(note) = frame["note"].as_str() {
                    self.show_toast(note.to_owned(), cx);
                }
                self.watch_pull(cx);
            }
            Some("error") if frame["cmd"] == "pull" => {
                changes.pull_loading = false;
                changes.pull_problem = frame["message"].as_str().map(str::to_owned);
            }
            Some("pull_request") => {
                changes.working = false;
                if let Some(url) = frame["url"].as_str().filter(|url| url.starts_with("https://")) {
                    cx.open_url(url);
                }
            }
            Some("merged") => {
                let into = frame["into"].as_str().unwrap_or("the project").to_owned();
                changes.working = false;
                changes.standing.own_commits = 0;
                self.show_toast(format!("Merged into {into}"), cx);
            }
            _ => changes.working = false,
        }
        cx.notify();
    }

    fn ask_diff(&mut self, path: &str, cx: &mut Context<Self>) {
        let scope = self.changes.as_ref().is_some_and(|c| c.turn).then_some("turn");
        let past = self.changes.as_ref().and_then(|changes| changes.past.as_ref());
        let commit = past.and_then(|past| past.open.as_ref()).map(|one| one.id.clone());
        self.command("diff", json!({"path": path, "scope": scope, "commit": commit}), cx);
    }

    /// Both sides of a changed picture. Of the last turn, only how it is now is known.
    fn load_sides(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(gate) = self.gate() else { return };
        let Some(changes) = &mut self.changes else { return };
        let Some(file) = changes.standing.files.iter().find(|file| file.path == path) else { return };
        let commit = changes.past.as_ref().and_then(|past| past.open.as_ref()).map(|one| one.id.clone());
        let old = changes.standing.root.join(file.old_path.as_deref().unwrap_or(path));
        let whole = changes.standing.root.join(path);
        let at = |place: &Path, was: Option<String>| {
            let more = [("thumb", "900".to_owned())].into_iter().chain(was.map(|was| ("was", was))).collect::<Vec<_>>();
            let more: Vec<_> = more.iter().map(|(name, value)| (*name, &**value)).collect();
            gate.address(&place.to_string_lossy(), &more)
        };
        let before = match &commit {
            Some(commit) => Some(format!("{commit}^")),
            None => (!changes.turn).then(|| "HEAD".to_owned()),
        };
        let before = before.filter(|_| file.status != "added").map(|was| at(&old, Some(was)));
        let now = (file.status != "deleted").then(|| at(&whole, commit));
        // What was there stays until the new ones are, as it may have changed since.
        let wait = |address: &Option<String>| if address.is_some() { Side::Loading } else { Side::None };
        changes.pictures.entry(path.to_owned()).or_insert_with(|| [wait(&before), wait(&now)]);
        changes.rebuild();
        let load = cx.background_executor().spawn(async move {
            // The way there stays open until that is done.
            let _gate = gate;
            [before, now].map(|address| {
                let bytes = address.and_then(|address| tive_core::gate::fetch(&address).ok());
                let picture = bytes.and_then(|bytes| crate::transcript::picture_of(&bytes, (900., 900.)));
                picture.map_or(Side::None, Side::There)
            })
        });
        let path = path.to_owned();
        cx.spawn(async move |this, cx| {
            let sides = load.await;
            this.update(cx, |this, cx| {
                if let Some(changes) = &mut this.changes {
                    changes.pictures.insert(path, sides);
                    changes.rebuild();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Chooses a file for the next commit, or no longer. All of them, without a path.
    fn choose_file(&mut self, path: Option<&str>, on: bool, cx: &mut Context<Self>) {
        self.command("stage", json!({"path": path, "on": on}), cx);
    }

    /// The same for a line and those changed around it, or for that line alone.
    fn choose_lines(&mut self, path: &str, at: usize, alone: bool, cx: &mut Context<Self>) {
        let Some(changes) = &mut self.changes else { return };
        let Some(lines) = changes.diffs.get(path) else { return };
        let is_change = |at: usize| lines.get(at).is_some_and(|l| matches!(l.line.kind, Kind::Added | Kind::Removed));
        let first = (0..at).rev().take_while(|at| !alone && is_change(*at)).last().unwrap_or(at);
        let last = (at + 1..lines.len()).take_while(|at| !alone && is_change(*at)).last().unwrap_or(at);
        let key = |at: usize| (lines[at].line.number, lines[at].line.kind == Kind::Removed);
        let block: Vec<_> = (first..=last).map(key).collect();
        let chosen = changes.chosen.entry(path.to_owned()).or_default();
        let on = !chosen.contains(&key(at));
        // It is there at once, not when git says so.
        for line in &block {
            if on { drop(chosen.insert(*line)) } else { drop(chosen.remove(line)) }
        }
        let block: Vec<_> = block.iter().map(|(line, removed)| json!({"line": line, "removed": removed})).collect();
        self.command("stage", json!({"path": path, "lines": block, "on": on}), cx);
        cx.notify();
    }

    fn toggle_file(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(changes) = &mut self.changes else { return };
        changes.confirming = None;
        let is_closing = changes.unfolding.as_ref().is_some_and(|it| it.path == path && !it.opens);
        let opens = !changes.open.contains(path) || is_closing;
        // Another one that is still on its way is there at once.
        if let Some(other) = changes.unfolding.take_if(|it| it.path != path).filter(|it| !it.opens) {
            changes.open.remove(&other.path);
        }
        changes.open.insert(path.to_owned());
        let is_binary = changes.standing.files.iter().any(|file| file.path == path && file.binary);
        // Of what is no text, there are no lines to ask for.
        let asks = opens && !is_binary && !changes.diffs.contains_key(path);
        changes.late.remove(path);
        if asks {
            changes.unfolding = None;
        } else {
            changes.unfold(path, opens);
        }
        changes.rebuild();
        if opens && is_binary && is_picture(path) {
            self.load_sides(path, cx);
        }
        if asks {
            self.ask_diff(path, cx);
            let path = path.to_owned();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
                this.update(cx, |this, cx| {
                    let waits = |c: &&mut Changes| c.open.contains(&path) && !c.diffs.contains_key(&path);
                    if let Some(changes) = this.changes.as_mut().filter(waits) {
                        changes.late.insert(path);
                        changes.rebuild();
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    fn show_scope(&mut self, turn: bool, cx: &mut Context<Self>) {
        let Some(changes) = self.changes.as_mut().filter(|c| c.turn != turn || c.pulls || c.past.is_some()) else {
            return;
        };
        if changes.past.take().is_none() && std::mem::take(&mut changes.pulls) && changes.turn == turn {
            return cx.notify();
        }
        (changes.turn, changes.pulls) = (turn, false);
        changes.loading = true;
        changes.confirming = None;
        changes.standing.files.clear();
        changes.open.clear();
        changes.diffs.clear();
        changes.pictures.clear();
        changes.rebuild();
        self.refresh_changes(cx);
        cx.notify();
    }

    /// Takes a file back, or a whole turn, on the second click.
    fn undo_change(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(changes) = &mut self.changes else { return };
        if changes.confirming.as_deref() != Some(path) {
            changes.confirming = Some(path.to_owned());
            return cx.notify();
        }
        changes.confirming = None;
        let (kind, scope) = if changes.turn { ("undo_turn", Some("turn")) } else { ("discard", None) };
        let path = (!path.is_empty()).then_some(path);
        self.command(kind, json!({"path": path, "scope": scope}), cx);
        cx.notify();
    }

    fn chat_title(&self, cx: &Context<Self>) -> String {
        let meta = &self.transcript.read(cx).replica.meta;
        let title = meta.name.as_deref().or(meta.preview.as_deref()).map(tidy_title).unwrap_or_default();
        subject(&title)
    }

    /// Commits go to a new branch, named here, until this is chosen again.
    fn toggle_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(changes) = &mut self.changes else { return };
        if changes.branch.take().is_none() {
            let field = cx.new(|cx| TextInput::new("Name a new branch", "", cx));
            window.focus(&gpui::Focusable::focus_handle(field.read(cx), cx), cx);
            if let Some(composer) = &self.composer {
                composer.blur();
            }
            changes.branch = Some(field);
        }
        cx.notify();
    }

    /// The next step from here to a pull request.
    pub fn git_next(&mut self, cx: &mut Context<Self>) {
        // What a commit is called unless something is typed.
        let title = self.chat_title(cx);
        let Some(changes) = self.changes.as_mut().filter(|c| !c.working) else { return };
        let typed = changes.message.read(cx).text().trim().to_owned();
        let message = if typed.is_empty() { title } else { typed };
        let branch = changes.branch.as_ref().map(|branch| branch.read(cx).text().trim().replace(' ', "-"));
        let Some(next) = changes.next() else { return };
        changes.working = true;
        match next {
            Next::Commit => {
                let staged = changes.standing.staged > 0;
                self.command("commit", json!({"message": message, "branch": branch, "staged": staged}), cx);
            }
            Next::Push => self.command("push", Value::Null, cx),
            Next::Merge => self.command("merge", Value::Null, cx),
            Next::RemoveCopy => self.command("remove_worktree", Value::Null, cx),
            Next::PullRequest => self.command("pull_request", json!({"title": message, "body": ""}), cx),
        }
        cx.notify();
    }

    pub fn pull_request(&mut self, cx: &mut Context<Self>) {
        let title = self.chat_title(cx);
        if let Some(changes) = &mut self.changes {
            changes.working = true;
        }
        self.command("pull_request", json!({"title": title, "body": ""}), cx);
        cx.notify();
    }

    /// Opens a file of the project in the editor, at a line.
    pub fn open_in_editor(&mut self, path: &str, line: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        // An editor here cannot see the files of another computer.
        if !self.is_here() {
            return self.show_file(path, window, cx);
        }
        let Some(changes) = &self.changes else { return };
        open_file(&changes.standing.root.join(path), line, cx);
    }

    // --- drawing ---

    /// How much is not committed; opens the panel.
    pub fn render_changes_button(&self, theme: Theme, cx: &Context<Self>) -> Option<AnyElement> {
        let totals = self.transcript.read(cx).replica.meta.changes.unwrap_or_default();
        let is_open = self.shows_tool(Tool::Changes);
        if totals.files == 0 {
            return None;
        }
        let button = div()
            .id("changes")
            .flex_none()
            .h(ui::row(26.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(8.))
            .text_size(ui::words(12.))
            .cursor_pointer()
            .when(is_open, |d| d.glass(Glass::Row, 9., &theme))
            .hover(move |s| s.bg(theme.hover))
            .hint(crate::sidebar::tip("changes", cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| this.toggle_tool(Tool::Changes, window, cx)))
            .child(ui::icon("changes", &theme).size(px(14.)))
            .children(counts(totals.additions, totals.deletions, &theme));
        Some(button.into_any_element())
    }

    pub fn render_changes(&mut self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(changes) = &mut self.changes {
            changes.room = changes.list.viewport_bounds().size;
            changes.step(window, cx);
        }
        let Some(changes) = &mut self.changes else { return div().into_any_element() };
        let (key, rank) = match &changes.past {
            _ if changes.pulls => ("pulls", 4),
            Some(past) if past.open.is_some() => ("commit", 3),
            Some(_) => ("past", 2),
            None => ("now", usize::from(changes.turn)),
        };
        let (phase, off) = changes.shows.to(&format!("{key}{rank}"), rank, window, cx);
        let Some(changes) = &self.changes else { return div().into_any_element() };
        let turn = changes.turn;

        let standing = &changes.standing;
        let empty = match () {
            () if !standing.is_repo => Some(("No git here", "Changes show here once this folder is a git repository")),
            () if standing.files.is_empty() && turn => Some(("Nothing", "The last turn changed no files")),
            () if standing.files.is_empty() => Some(("All committed", "Changes show up here as they are made")),
            () => None,
        };
        // `git status` is not instant in a large repository, so say what is happening.
        let body = if changes.loading {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .text_size(ui::words(12.5))
                .text_color(theme.muted)
                .child(ui::working("changes-loading", &theme))
                .child(tr("Reading the repository…"))
                .into_any_element()
        } else {
            match empty {
                Some((title, detail)) => div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .px_6()
                    .text_center()
                    .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.soft).child(title))
                    .child(div().text_size(ui::words(12.5)).text_color(theme.faint).child(detail))
                    .into_any_element(),
                None => {
                    let whose = self.drawn_there;
                    let row = cx.processor(move |this: &mut Self, ix, _, cx| {
                        let gone = div().into_any_element();
                        this.as_drawn(whose, |this| this.render_change_row(ix, &theme, cx), gone)
                    });
                    div().flex_1().min_h_0().child(list(changes.list.clone(), row).size_full()).into_any_element()
                }
            }
        };
        let pulls = changes.pulls;
        let past = changes.past.as_ref();
        let is_list = past.is_some_and(|past| past.open.is_none());
        let looks_at = past.and_then(|past| past.open.as_ref()).map(|one| self.render_past_head(one, theme, cx));
        let summary = standing.is_repo.then(|| self.render_change_summary(theme, window, cx));
        let foot = (standing.is_repo && !pulls).then(|| self.render_change_foot(theme, cx)).flatten();
        let now = standing.is_repo && !pulls && past.is_none();
        let unfinished = now.then(|| self.render_unfinished(theme, cx)).flatten();
        let body = match () {
            () if pulls => self.render_pull(theme, cx),
            () if is_list => self.render_past(theme, cx),
            () => body,
        };
        let comments = now.then(|| self.render_comment_bar(theme, cx)).flatten();
        let shown = div().flex_1().min_h_0().relative().flex().flex_col().left(px(off)).opacity(phase);
        let shown = shown.children(looks_at).child(body).children(unfinished).children(comments).children(foot);
        div().size_full().flex().flex_col().overflow_hidden().children(summary).child(shown).into_any_element()
    }

    fn render_change_summary(&self, theme: Theme, window: &Window, cx: &Context<Self>) -> AnyElement {
        let Some(changes) = &self.changes else { return div().into_any_element() };
        let files = &changes.standing.files;
        let (added, removed) = files.iter().fold((0, 0), |sum, file| (sum.0 + file.additions, sum.1 + file.deletions));
        let confirming = changes.confirming.as_deref() == Some("");
        let scope = |id: &'static str, label: &'static str, turn: bool| {
            ui::tab(id, label, changes.turn == turn && !changes.pulls && changes.past.is_none(), &theme)
                .on_click(cx.listener(move |this, _, _, cx| this.show_scope(turn, cx)))
        };
        let mut scopes = vec![scope("scope-all", "Uncommitted", false), scope("scope-turn", "Last turn", true)];
        let tab = ui::tab("scope-past", "History", changes.past.is_some(), &theme);
        scopes.push(tab.on_click(cx.listener(|this, _, _, cx| this.show_past(cx))));
        // Without a remote there is nobody to ask.
        if changes.standing.remote.is_some() {
            let tab = ui::tab("scope-pull", "Pull request", changes.pulls, &theme);
            scopes.push(tab.on_click(cx.listener(|this, _, _, cx| this.show_pull(cx))));
        }
        let at = match () {
            () if changes.pulls => 3,
            () if changes.past.is_some() => 2,
            () => usize::from(changes.turn),
        };
        let files = if at > 1 { &[][..] } else { &files[..] };
        div()
            .flex_none()
            .h(ui::row(32.))
            .pl(px(EDGE))
            .pr(px(2. * EDGE))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(ui::words(12.))
            .text_color(theme.faint)
            .child(ui::tabs("scopes", &changes.strip, at, scopes, &theme, window, cx))
            .child(div().flex_1())
            .when(!files.is_empty(), |d| d.children(counts(added, removed, &theme)))
            .when(changes.turn && !files.is_empty(), |d| {
                d.child(
                    div()
                        .id("undo-turn")
                        .reachable(&theme)
                        .aria_label(tr(if confirming { "Click again to undo all" } else { "Undo turn" }))
                        .cursor_pointer()
                        .text_color(if confirming { theme.removed } else { theme.muted })
                        .hover(move |s| s.text_color(if confirming { theme.removed } else { theme.text }))
                        .child(tr(if confirming { "Click again to undo all" } else { "Undo turn" }))
                        .on_click(cx.listener(|this, _, _, cx| this.undo_change("", cx))),
                )
            })
            .into_any_element()
    }

    fn render_change_row(&mut self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let there = self.elsewhere();
        let theme = *theme;
        let Some((changes, row)) = self.changes.as_ref().and_then(|c| Some((c, c.rows.get(ix)?.clone()))) else {
            return div().into_any_element();
        };
        match row {
            Row::File(at) => {
                let file = &changes.standing.files[at];
                let (folder, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
                let closes = changes.unfolding.as_ref().is_some_and(|it| it.path == file.path && !it.opens);
                let is_open = changes.open.contains(&file.path) && !closes;
                let confirming = changes.confirming.as_deref() == Some(&*file.path);
                let color = match &*file.status {
                    "conflict" => theme.working,
                    "added" => theme.added,
                    "deleted" => theme.removed,
                    _ => theme.text,
                };
                let [toggles, undoes, opens] = [(); 3].map(|()| file.path.clone());
                let opens_in = if self.is_here() { "Open in editor" } else { "Open" };
                let exists = file.status != "deleted";
                let is_now = !changes.turn && changes.past.is_none();
                let is_conflict = file.status == "conflict";
                let picks = is_now && !is_conflict;
                let sides = is_conflict.then(|| self.render_sides(at, &file.path, &theme, cx));
                let tool = |id: &'static str, icon: &'static str, tip: &'static str| {
                    ui::icon_button((id, at), icon, &theme).size(px(22.)).rounded(px(6.)).hint(tip)
                };
                let tools = div()
                    .flex_none()
                    .flex()
                    .when(!confirming, |d| d.invisible().group_hover("file", |s| s.visible()))
                    .when(exists && !confirming, |d| {
                        d.child(tool("open", "open", opens_in).on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_in_editor(&opens, None, window, cx);
                        })))
                    })
                    .children((changes.past.is_none() && !is_conflict).then(|| {
                        match confirming {
                            true => div()
                                .id(("undo", at))
                                .cursor_pointer()
                                .px(px(6.))
                                .text_size(ui::words(12.))
                                .text_color(theme.removed)
                                .child(tr("Click again to undo"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.undo_change(&undoes, cx);
                                })),
                            false => tool("undo", "undo", "Undo changes to this file").on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.undo_change(&undoes, cx);
                                },
                            )),
                        }
                    }));
                let title = match &file.old_path {
                    Some(old) => format!("{} → {name}", old.rsplit('/').next().unwrap_or(old)),
                    None => name.to_owned(),
                };
                let whole = changes.standing.root.join(&file.path);
                let line = div()
                    .id(("file", at))
                    .on_drag(DraggedFile::of(whole, there.clone()), |file, _, _, cx| cx.new(|_| file.taken()))
                    .external_drag_payload(|file: &DraggedFile, _, _| file.payload())
                    .reachable(&theme)
                    .aria_label(format!("{}, {} added, {} removed", file.path, file.additions, file.deletions))
                    .group("file")
                    .mx(px(EDGE))
                    .h(ui::row(30.))
                    .px(px(EDGE))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(theme.hover))
                    .active(move |s| s.bg(theme.pressed))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_file(&toggles, cx)))
                    .child(ui::turning_arrow(("turn", at), is_open, &theme))
                    .when(picks, |d| {
                        let (path, on) = (file.path.clone(), file.staged.as_deref() != Some("all"));
                        d.child(tick(at, file.staged.as_deref(), changes.standing.staged > 0, &theme).on_click(
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.choose_file(Some(&path), on, cx);
                            }),
                        ))
                    })
                    .child(ui::file_icon(&file.path, &theme).size(px(14.)))
                    .child(div().flex_none().max_w(px(220.)).truncate().text_color(color).child(title))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(ui::words(12.))
                            .text_color(theme.faint)
                            .child(folder.to_owned()),
                    )
                    .child(tools)
                    .children(sides)
                    .children(counts(file.additions, file.deletions, &theme));
                div().when(at > 0, |d| d.pt(px(2.))).child(line).into_any_element()
            }
            Row::Note(text) => note(text, &theme).into_any_element(),
            Row::Pictures(at) => changes.sides(at, &theme).into_any_element(),
            Row::More(count) => div()
                .px(px(32.))
                .py(px(10.))
                .text_size(ui::words(12.5))
                .text_color(theme.faint)
                .child(tr(format!("and {count} more. Is there a folder that git should leave out, in .gitignore?")))
                .into_any_element(),
            Row::Comment(at) => self.render_comment(at, &theme, cx),
            Row::Writing => self.render_writing(&theme, cx),
            Row::Curtain(at) => changes.curtain(at, &theme, cx.global::<Prefs>().code_size()),
            Row::Line(at, line_ix) => {
                let line = line_ix;
                let file = &changes.standing.files[at];
                let Some(lines) = changes.diffs.get(&file.path) else { return div().into_any_element() };
                let is_last = line + 1 == lines.len();
                let Some(line) = lines.get(line) else { return div().into_any_element() };
                let language = kind::language(&file.path);
                let (path, number) = (file.path.clone(), line.line.number);
                let is_gap = line.line.kind == Kind::Gap;
                let is_now = !changes.turn && changes.past.is_none();
                let is_change = matches!(line.line.kind, Kind::Added | Kind::Removed);
                let picks = is_now && is_change && file.old_path.is_none() && file.status != "conflict";
                let key = (number, line.line.kind == Kind::Removed);
                let is_chosen = picks && changes.chosen.get(&file.path).is_some_and(|chosen| chosen.contains(&key));
                let (picked, line_at) = (file.path.clone(), line_ix);
                let about = Comment {
                    path: file.path.clone(),
                    line: number,
                    removed: line.line.kind == Kind::Removed,
                    code: line.line.text.clone(),
                    ..Comment::default()
                };
                let line = render_line(line, &language, &theme, cx.global::<Prefs>().code_size())
                    .id(("line", ix))
                    .relative()
                    .when(!is_gap && changes.past.is_none(), |d| d.cursor_pointer().hover(move |s| s.bg(theme.hover)))
                    .when(is_chosen, |d| d.child(div().absolute().left_0().top_0().h_full().w(px(3.)).bg(theme.accent)))
                    // The sign of a line chooses it, with those changed around it.
                    .when(picks, |d| {
                        d.child(
                            div()
                                .id(("pick", ix))
                                .absolute()
                                .left(px(36.))
                                .top_0()
                                .h_full()
                                .w(px(22.))
                                .rounded(px(4.))
                                .hover(move |s| s.bg(theme.accent.opacity(0.35)))
                                .hint(if is_chosen {
                                    "Leave out of the commit"
                                } else {
                                    "Into the commit; ⌥ for this line alone"
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        this.choose_lines(&picked, line_at, event.modifiers.alt, cx);
                                    }),
                                ),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                            if is_gap || this.changes.as_ref().is_some_and(|changes| changes.past.is_some()) {
                                return;
                            }
                            if event.click_count == 1 {
                                this.write_comment(about.clone(), window, cx);
                            } else if event.click_count == 2 {
                                this.stop_comment(window, cx);
                                this.open_in_editor(&path, Some(number), window, cx);
                            }
                        }),
                    );
                div().when(is_last, |d| d.pb(px(8.))).child(line).into_any_element()
            }
        }
    }

    // --- comments ---

    /// The bridge told which there are.
    pub fn comments_told(&mut self, cx: &mut Context<Self>) {
        let comments = self.transcript.read(cx).replica.comments.clone();
        let Some(changes) = &mut self.changes else { return };
        if changes.comments != comments {
            changes.comments = comments;
            changes.rebuild();
        }
        cx.notify();
    }

    fn write_comment(&mut self, about: Comment, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_comment(cx);
        let Some(changes) = &mut self.changes else { return };
        let same = |one: &&Comment| (&one.path, one.line, one.removed) == (&about.path, about.line, about.removed);
        let text = changes.comments.iter().find(same).map(|one| one.text.clone()).unwrap_or_default();
        let field = cx.new(|cx| TextInput::new("What should change here?", "", cx));
        field.update(cx, |field, cx| field.set_text(&text, cx));
        let typed = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            InputEvent::Submit => {
                this.keep_comment(cx);
                this.focus_main(window, cx);
            }
            InputEvent::Cancel => this.stop_comment(window, cx),
            _ => cx.notify(),
        });
        window.focus(&gpui::Focusable::focus_handle(field.read(cx), cx), cx);
        if let Some(composer) = &self.composer {
            composer.blur();
        }
        crate::mac::take_keyboard(window);
        changes.writing = Some(Writing { about, field, _typed: typed });
        changes.rebuild();
        cx.notify();
    }

    /// Stops writing; what was there before stays.
    fn stop_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(changes) = self.changes.as_mut().filter(|changes| changes.writing.is_some()) else { return };
        changes.writing = None;
        changes.rebuild();
        self.focus_main(window, cx);
        cx.notify();
    }

    /// What is written is a comment now. Without words, there is none.
    fn keep_comment(&mut self, cx: &mut Context<Self>) {
        let Some(changes) = &mut self.changes else { return };
        let Some(Writing { mut about, field, .. }) = changes.writing.take() else { return };
        about.text = field.read(cx).text().trim().to_owned();
        let same = |one: &Comment| (&one.path, one.line, one.removed) == (&about.path, about.line, about.removed);
        let known = changes.comments.iter().position(same);
        let is_new = known.map_or(!about.text.is_empty(), |at| changes.comments[at].text != about.text);
        // It is there at once, not when the bridge says so.
        match known {
            Some(at) if about.text.is_empty() => drop(changes.comments.remove(at)),
            Some(at) => changes.comments[at].text.clone_from(&about.text),
            None if about.text.is_empty() => {}
            None => changes.comments.push(about.clone()),
        }
        changes.rebuild();
        if is_new {
            self.command("comment_set", json!({"comment": about}), cx);
        }
        cx.notify();
    }

    fn send_comments(&mut self, cx: &mut Context<Self>) {
        self.keep_comment(cx);
        let waits = self.transcript.read(cx).replica.waits;
        self.command("comments_send", json!({"whenDone": waits}), cx);
    }

    fn drop_comments(&mut self, cx: &mut Context<Self>) {
        let Some(changes) = &mut self.changes else { return };
        if changes.confirming.as_deref() != Some(COMMENTS) {
            changes.confirming = Some(COMMENTS.to_owned());
            return cx.notify();
        }
        (changes.confirming, changes.writing) = (None, None);
        self.command("comments_drop", json!({}), cx);
    }

    fn render_comment(&self, at: usize, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let theme = *theme;
        let Some(comment) = self.changes.as_ref().and_then(|changes| changes.comments.get(at)).cloned() else {
            return div().into_any_element();
        };
        let (edits, mut goes) = (comment.clone(), comment.clone());
        goes.text.clear();
        let remove = ui::icon_button(("comment-gone", at), "close", &theme)
            .size(px(20.))
            .hint("Remove this comment")
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.command("comment_set", json!({"comment": goes}), cx);
            }));
        let card = div()
            .id(("comment", at))
            .flex()
            .items_start()
            .gap(px(8.))
            .pl(px(10.))
            .pr(px(4.))
            .py(px(5.))
            .cursor_pointer()
            .glass(Glass::Card, 9., &theme)
            .text_size(ui::words(13.))
            .text_color(theme.text)
            .child(ui::icon("chat", &theme).size(px(13.)).mt(px(3.)).text_color(theme.faint))
            .child(div().flex_1().min_w_0().line_height(ui::words(19.)).child(comment.text))
            .child(remove)
            .on_click(cx.listener(move |this, _, window, cx| this.write_comment(edits.clone(), window, cx)));
        div().pl(px(44.)).pr(px(12.)).py(px(4.)).child(card).into_any_element()
    }

    fn render_writing(&self, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let Some(writing) = self.changes.as_ref().and_then(|changes| changes.writing.as_ref()) else {
            return div().into_any_element();
        };
        let field = ui::field(&writing.field, theme).flex_1().min_w_0();
        let add = ui::primary("comment-add", "Comment", theme).on_click(cx.listener(|this, _, window, cx| {
            this.keep_comment(cx);
            this.focus_main(window, cx);
        }));
        div()
            .pl(px(44.))
            .pr(px(12.))
            .py(px(5.))
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(ui::words(13.))
            .child(field)
            .child(add)
            .into_any_element()
    }

    /// How many wait, and sending them all at once.
    fn render_comment_bar(&self, theme: Theme, cx: &Context<Self>) -> Option<AnyElement> {
        let changes = self.changes.as_ref()?;
        let count = changes.comments.len();
        if count == 0 {
            return None;
        }
        let says = if count == 1 { "1 comment".to_owned() } else { format!("{count} comments") };
        let is_sure = changes.confirming.as_deref() == Some(COMMENTS);
        let bar = div()
            .flex_none()
            .mx(px(10.))
            .mt(px(8.))
            .h(px(40.))
            .pl(px(13.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .glass(Glass::Card, 14., &theme)
            .text_size(ui::words(12.5))
            .text_color(theme.soft)
            .child(ui::icon("chat", &theme).size(px(14.)))
            .child(says)
            .child(div().flex_1())
            .child(
                ui::button("comments-drop", if is_sure { "Click again to discard" } else { "Discard" }, &theme)
                    .when(is_sure, |d| d.text_color(theme.removed))
                    .on_click(cx.listener(|this, _, _, cx| this.drop_comments(cx))),
            )
            .child(
                ui::primary("comments-send", "Send to the agent", &theme)
                    .on_click(cx.listener(|this, _, _, cx| this.send_comments(cx))),
            );
        Some(bar.into_any_element())
    }

    /// Where the branch stands, and what to do next.
    fn render_change_foot(&self, theme: Theme, cx: &Context<Self>) -> Option<AnyElement> {
        let changes = self.changes.as_ref()?;
        let next = changes.next();
        let standing = &changes.standing;
        let branch = standing.branch.clone().unwrap_or_else(|| "No branch".into());
        let ahead = (standing.ahead > 0).then(|| format!("{} to push", standing.ahead));
        let label = match next {
            _ if changes.working => "Working…",
            Some(Next::Commit) if standing.staged > 0 => "Commit chosen",
            Some(Next::Commit) => "Commit",
            Some(Next::Push) => "Push",
            Some(Next::PullRequest) => "Create pull request",
            Some(Next::Merge) => "Merge",
            Some(Next::RemoveCopy) => "Remove copy",
            None => "",
        };
        let button = next.map(|_| {
            ui::primary("git-next", label, &theme)
                .when(changes.working, |d| d.opacity(0.6))
                .on_click(cx.listener(|this, _, _, cx| this.git_next(cx)))
        });
        let asks = matches!(next, Some(Next::Commit | Next::PullRequest));
        if changes.standing.unfinished.is_some() || changes.past.is_some() {
            return None;
        }
        let main = standing.default_branch.clone().filter(|main| standing.branch.as_ref().is_some_and(|b| b != main));
        let main = main.filter(|_| standing.files.is_empty() && !changes.turn && !changes.working);
        let count = (next == Some(Next::Commit) && standing.staged > 0)
            .then(|| format!("{} of {}", standing.staged, standing.files.len()));
        Some(
            div()
                .flex_none()
                .m(px(10.))
                .p(px(6.))
                .flex()
                .flex_col()
                .gap(px(6.))
                // One thing, as the message box is: what is written, where it goes, and the button.
                .glass(Glass::Card, 14., &theme)
                .when(asks, |d| {
                    let message = changes.message.clone();
                    d.child(
                        div()
                            .px(px(7.))
                            .pt(px(5.))
                            .text_size(ui::words(13.))
                            .line_height(ui::words(20.))
                            .child(message),
                    )
                })
                .child(
                    div()
                        .h(ui::row(28.))
                        .pl(px(7.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(ui::words(12.))
                        .text_color(theme.muted)
                        .child(
                            div()
                                .id("branch")
                                .min_w_0()
                                .h(ui::row(24.))
                                .px(px(6.))
                                .ml(px(-6.))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .rounded(px(7.))
                                .when(next == Some(Next::Commit), |d| {
                                    d.cursor_pointer()
                                        .hover(move |s| s.bg(theme.hover).text_color(theme.text))
                                        .hint("Commit to a new branch")
                                        .on_click(cx.listener(|this, _, window, cx| this.toggle_branch(window, cx)))
                                })
                                .child(ui::icon("branch", &theme).size(px(14.)))
                                .child(div().min_w_0().truncate().child(branch))
                                .when(changes.branch.is_some(), |d| {
                                    d.child(ui::icon("right", &theme).size(px(10.)).text_color(theme.faint))
                                }),
                        )
                        .children(
                            changes
                                .branch
                                .clone()
                                .map(|field| div().flex_1().min_w_0().text_color(theme.text).child(field)),
                        )
                        .children(count.map(|count| div().flex_none().text_color(theme.faint).child(count)))
                        .children(ahead.map(|ahead| div().flex_none().text_color(theme.faint).child(ahead)))
                        .child(div().flex_1())
                        .children(main.map(|main| {
                            ui::button("bring-in", format!("Bring in {main}"), &theme)
                                .hint("What is new there, into this branch")
                                .on_click(cx.listener(move |this, _, _, cx| this.bring_in(&main, cx)))
                        }))
                        .when(next == Some(Next::Commit) && !changes.working, |d| {
                            d.child(
                                ui::button("put-aside", "Put aside", &theme)
                                    .hint("All of it, to have it back later from the history")
                                    .on_click(cx.listener(|this, _, _, cx| this.put_aside(cx))),
                            )
                        })
                        // The other way out of a copy.
                        .when(next == Some(Next::Merge) && standing.remote.is_some() && !changes.working, |d| {
                            d.child(ui::button("copy-pr", "Pull request", &theme).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.pull_request(cx);
                                },
                            )))
                        })
                        .children(button),
                )
                .into_any_element(),
        )
    }
}

/// Whether a file goes into the next commit. It only shows on its own once something is chosen.
fn tick(at: usize, staged: Option<&str>, shows: bool, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    let theme = *theme;
    let mark = match staged {
        Some("all") => Some("check"),
        Some(_) => Some("minimize"),
        None => None,
    };
    div()
        .id(("tick", at))
        .flex_none()
        .size(px(15.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.5))
        .cursor_pointer()
        .map(|d| match mark {
            Some(mark) => d.bg(theme.accent).child(ui::icon(mark, &theme).size(px(10.)).text_color(gpui::white())),
            None => d.border_1().border_color(theme.faint).hover(move |s| s.border_color(theme.accent)),
        })
        .when(mark.is_none() && !shows, |d| d.opacity(0.45))
        .hint(if mark == Some("check") { "Leave out of the commit" } else { "Into the commit" })
}

/// Asked to be sure about all comments. No file is called that.
const COMMENTS: &str = "\0comments";

fn is_about(comment: &Comment, path: &str, line: &Line) -> bool {
    line.kind != Kind::Gap
        && comment.path == path
        && comment.line == line.number
        && comment.removed == (line.kind == Kind::Removed)
}

/// A title as the first line of a commit: short, and cut between words.
fn subject(title: &str) -> String {
    const MOST: usize = 72;
    if title.chars().count() <= MOST {
        return title.to_owned();
    }
    let cut: String = title.chars().take(MOST).collect();
    let cut = cut.rsplit_once(' ').map_or(&*cut, |(words, _)| words);
    cut.trim_end_matches([',', '.', ':', ';']).to_owned()
}

/// "+12 −3", without the parts that are zero.
pub fn counts(added: u32, removed: u32, theme: &Theme) -> Vec<gpui::Div> {
    let count = |number: u32, sign: &str, color| {
        (number > 0)
            .then(|| div().flex_none().text_size(ui::words(11.5)).text_color(color).child(format!("{sign}{number}")))
    };
    [count(added, "+", theme.added), count(removed, "−", theme.removed)].into_iter().flatten().collect()
}

pub fn note(text: &'static str, theme: &Theme) -> gpui::Div {
    div().pl(px(32.)).py(px(6.)).text_size(ui::words(12.5)).text_color(theme.faint).child(text)
}

fn line_height(size: f32) -> f32 {
    (size * 1.565).round()
}

fn render_line(shown: &Shown, language: &str, theme: &Theme, size: f32) -> gpui::Div {
    let line = &shown.line;
    if line.kind == Kind::Gap {
        let hidden = if line.number == 1 { "1 line".into() } else { format!("{} lines", line.number) };
        let rule = || div().flex_1().h(px(1.)).bg(theme.hairline);
        return div()
            .h(ui::row(24.))
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(size))
            .text_color(theme.faint)
            .child(rule())
            .child(hidden)
            .child(rule());
    }
    let (sign, tint, mark) = match line.kind {
        Kind::Added => ("+", theme.added.opacity(if theme.dark { 0.11 } else { 0.12 }), theme.added),
        Kind::Removed => ("−", theme.removed.opacity(if theme.dark { 0.11 } else { 0.1 }), theme.removed),
        _ => ("", gpui::transparent_black(), theme.faint),
    };
    let tokens = shown.colors.get_or_init(|| highlight(&shown.text, language));
    let style = |token| HighlightStyle { color: Some(theme.token(token)), ..HighlightStyle::default() };
    let colors: Vec<_> = tokens.iter().map(|(range, token)| (range.clone(), style(*token))).collect();
    div()
        .w_full()
        .flex()
        .bg(tint)
        .font_family(MONO)
        .text_size(px(size))
        .line_height(px(line_height(size)))
        .text_color(theme.soft)
        .child(
            div().flex_none().w(px(44.)).pr(px(6.)).text_right().text_color(theme.faint).child(line.number.to_string()),
        )
        .child(div().flex_none().w(px(14.)).text_color(mark).child(sign))
        .child(div().flex_1().min_w_0().pr(px(12.)).child(StyledText::new(shown.text.clone()).with_highlights(colors)))
}

const EDITORS: [(&str, &str); 4] =
    [("Cursor", "cursor"), ("Zed", "zed"), ("Visual Studio Code", "vscode"), ("Windsurf", "windsurf")];

fn is_installed(editor: &str) -> bool {
    Path::new(&format!("/Applications/{editor}.app")).exists()
}

pub fn installed_editors() -> impl Iterator<Item = &'static str> {
    EDITORS.iter().map(|(name, _)| *name).filter(|name| is_installed(name))
}

/// Opens a file in the first editor there is, or shows it in the Finder.
pub fn open_file(path: &Path, line: Option<u32>, cx: &mut gpui::App) {
    let chosen = cx.global::<Prefs>().editor.clone();
    let mut editors = EDITORS.iter().filter(|(name, _)| chosen.is_empty() || chosen == *name);
    let Some((_, scheme)) = editors.find(|(name, _)| is_installed(name)) else {
        // Shown, not opened: that would run some kinds of files.
        return cx.reveal_path(path);
    };
    let line = line.map_or_else(String::new, |line| format!(":{line}"));
    // Spaces and the like would end the address.
    let escaped: String = path.to_string_lossy().split('/').map(escape).collect::<Vec<_>>().join("/");
    cx.open_url(&format!("{scheme}://file{escaped}{line}"));
}

fn escape(part: &str) -> String {
    let plain = |byte: &u8| byte.is_ascii_alphanumeric() || b"-._~".contains(byte);
    part.bytes().map(|b| if plain(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::{escape, subject};

    #[test]
    fn subjects_end_between_words() {
        assert_eq!(subject("Fix it"), "Fix it");
        let long = subject(&"word ".repeat(30));
        assert!(long.len() <= 72 && long.ends_with("word"), "{long}");
    }

    #[test]
    fn addresses_survive_odd_names() {
        assert_eq!(escape("a b#é.rs"), "a%20b%23%C3%A9.rs");
    }
}
