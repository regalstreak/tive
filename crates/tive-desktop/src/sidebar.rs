//! The list of chats, and the search through them.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use chrono::Local;
use gpui::{
    AnimationExt as _, AnyElement, ClickEvent, ClipboardItem, Context, CursorStyle, ElementId, Entity, FontWeight,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Render, SharedString, WeakEntity, Window, div, point,
    prelude::*, px,
};
use serde_json::json;
use tive_core::replica::{SessionRow, nested};

use crate::beside::Dragged;
use crate::glass::{Glass, Material as _};
use crate::input::InputEvent;
use crate::keys::{NewChat, OpenAgents, OpenSchedules, OpenSettings, ToggleSidebar};
use crate::lang::tr;
use crate::motion::{self, FADE, SHIFT};
use crate::palette::{Kind, folder_name, search, tidy_title};
use crate::prefs::Prefs;
use crate::projects::key;
use crate::theme::Theme;
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::workspace::{HEADER, LIGHTS, Page, Workspace};

pub const WIDTH: f32 = 272.;
const NARROWEST: f32 = 210.;
const WIDEST: f32 = 460.;
/// Chats shown per project until asked for more.
const PER_PROJECT: usize = 5;
/// Chats and projects untouched for longer are only listed when asked for.
const RECENT_DAYS: f64 = 7.;
const MOST_FOUND: usize = 60;

/// What a chat has to say for itself, most urgent first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    /// It asks something.
    Blocked,
    Working,
    /// It finished while nobody was looking.
    Unseen,
}

#[derive(Clone)]
pub enum Row {
    /// Name, and the folder a new chat there starts in.
    Project {
        name: String,
        path: String,
        folded: bool,
        /// Of the chats that folding hides.
        mark: Option<Mark>,
        /// Chats left out, or zero when all of them were asked for.
        more: Option<usize>,
        /// A terminal is open in it.
        terminal: bool,
    },
    Chat(SessionRow, Option<Mark>),
    /// An agent that works for the chat above it.
    Helper(SessionRow, Option<Mark>),
    /// A chat away from its project, with something it said if that was found.
    Found(SessionRow, Option<Mark>, Option<String>),
    Label(&'static str),
    /// Chats put away; hides them again if there are none.
    Archived {
        hidden: usize,
    },
    /// Chats that come back later; hides them again if there are none.
    Later {
        hidden: usize,
    },
    /// Projects nothing happened in lately; hides them again if there are none.
    Older {
        hidden: usize,
    },
}

impl Row {
    /// Stays the same while the row moves around the list.
    fn key(&self) -> SharedString {
        match self {
            Row::Project { name, path, .. } => format!("project {name} {path}").into(),
            Row::Chat(s, _) | Row::Helper(s, _) | Row::Found(s, ..) => s.sid.clone().into(),
            Row::Label(label) => format!("label {label}").into(),
            Row::Archived { .. } => "archived".into(),
            Row::Later { .. } => "later".into(),
            Row::Older { .. } => "older".into(),
        }
    }

    /// What the chat is doing or asking gets a line of its own.
    fn has_detail(&self) -> bool {
        matches!(self, Row::Chat(_, Some(Mark::Blocked | Mark::Working)) | Row::Found(_, _, Some(_)))
            || matches!(self, Row::Found(_, Some(Mark::Blocked | Mark::Working), _))
    }

    fn height(&self) -> f32 {
        let usual = match self {
            Row::Project { .. } | Row::Older { .. } | Row::Archived { .. } | Row::Later { .. } => 40.,
            Row::Label(_) => 34.,
            row if row.has_detail() => 48.,
            _ => 30.,
        };
        f32::from(ui::row(usual))
    }

    fn session(&self) -> Option<&SessionRow> {
        match self {
            Row::Chat(session, _) | Row::Helper(session, _) | Row::Found(session, ..) => Some(session),
            _ => None,
        }
    }
}

/// When a chat that is put away may come back: what is said, and the time in milliseconds.
fn later_times(now: chrono::DateTime<Local>) -> Vec<(&'static str, i64)> {
    use chrono::{Datelike as _, Days, TimeDelta};
    let at = |days: u64, hour: u32| {
        let day = now.date_naive().checked_add_days(Days::new(days))?.and_hms_opt(hour, 0, 0)?;
        day.and_local_timezone(Local).earliest()
    };
    let monday = 7 - u64::from(now.weekday().num_days_from_monday());
    let soon = now + TimeDelta::hours(1);
    let all = [
        ("Later: in an hour", Some(soon)),
        // Not one that is almost here.
        ("Later: this evening", at(0, 18).filter(|evening| soon < *evening)),
        ("Later: tomorrow morning", at(1, 9)),
        ("Later: next week", at(monday, 9)),
    ];
    all.into_iter().filter_map(|(label, at)| Some((label, at?.timestamp_millis()))).collect()
}

/// The rows of the last frame, so that this one can show what changed.
#[derive(Default)]
pub struct Listed {
    rows: Vec<(SharedString, Row, f32)>,
    entered: HashMap<SharedString, Instant>,
    left: Vec<(SharedString, Row, f32, Instant)>,
    searching: bool,
}

impl Listed {
    fn update(&mut self, rows: &[(SharedString, Row, f32)], searching: bool) {
        // The first list, and results while typing, are simply there.
        let animate = !self.rows.is_empty() && !searching && !self.searching;
        self.searching = searching;
        self.entered.retain(|_, at| at.elapsed() < FADE);
        self.left.retain(|(.., at)| at.elapsed() < FADE);
        if animate {
            let before: HashSet<_> = self.rows.iter().map(|(key, ..)| key.clone()).collect();
            let now: HashSet<_> = rows.iter().map(|(key, ..)| key.clone()).collect();
            self.entered.extend(now.difference(&before).map(|key| (key.clone(), Instant::now())));
            let gone = self.rows.iter().filter(|(key, ..)| !now.contains(key));
            self.left.extend(gone.map(|(key, row, y)| (key.clone(), row.clone(), *y, Instant::now())));
            self.left.retain(|(key, ..)| !now.contains(key));
        } else {
            self.entered.clear();
            self.left.clear();
        }
        self.rows = rows.to_vec();
    }
}

#[derive(Clone)]
pub struct RowMenu {
    sid: String,
    at: Point<Pixels>,
}

pub fn ago(mtime: f64) -> String {
    let minutes = (Local::now().timestamp_millis() - mtime as i64) / 60_000;
    match minutes {
        ..=0 => "now".into(),
        1..=59 => format!("{minutes}m"),
        60..=1439 => format!("{}h", minutes / 60),
        1440..=10079 => format!("{}d", minutes / 1440),
        _ => format!("{}w", minutes / 10080),
    }
}

/// Folders that tools make for one-off chats belong together.
pub fn project(path: &str) -> &str {
    if path.contains("/.") || path.contains("\\.") || path.is_empty() { "Scratch" } else { folder_name(path) }
}

/// The folder of the project, also for a chat that works in a copy of it.
pub fn folder_of(session: &SessionRow) -> &str {
    session.project.as_deref().or(session.cwd.as_deref()).unwrap_or_default()
}

fn project_of(session: &SessionRow) -> &str {
    project(folder_of(session))
}

/// The sidebar leaves most of the window to the page.
pub fn fitting(width: f32, window: Pixels) -> f32 {
    width.min(WIDEST).min(f32::from(window) * 0.45).max(NARROWEST)
}

/// Commands tend to start by going somewhere and setting things up, which says
/// nothing about what they do.
fn doing(activity: &str) -> &str {
    let mut rest = activity.trim();
    while rest.starts_with("cd ") || rest.starts_with("export ") {
        match rest.split_once("&&").or(rest.split_once(';')).or(rest.split_once('\n')) {
            Some((_, after)) => rest = after.trim_start(),
            None => return "Running a command",
        }
    }
    if rest.is_empty() { "Working" } else { rest }
}

/// What a button does, and the keys that do it too.
pub fn tip(id: &str, cx: &gpui::App) -> String {
    let Some(shortcut) = crate::keys::find(id) else { return String::new() };
    let keys = shortcut.display(cx.global::<Prefs>());
    let label = tr(shortcut.label);
    if keys.is_empty() { label.to_string() } else { format!("{label}  {keys}") }
}

/// The sidebar as a view of its own, drawn again only when the workspace has
/// news: while an answer is written, everything around it is as it was.
pub struct Sidebar {
    workspace: WeakEntity<Workspace>,
    width: f32,
    theme: Option<Theme>,
}

impl Sidebar {
    pub fn new(workspace: &Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        cx.observe(workspace, |_, _, cx| cx.notify()).detach();
        Self { workspace: workspace.downgrade(), width: 0., theme: None }
    }

    pub fn fit(&mut self, width: f32, theme: Theme) {
        (self.width, self.theme) = (width, Some(theme));
    }
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = self.theme.and_then(|theme| {
            let draw = |workspace: &mut Workspace, cx: &mut Context<Workspace>| {
                workspace.render_sidebar(self.width, theme, cx).into_any_element()
            };
            self.workspace.update(cx, draw).ok()
        });
        div().size_full().children(list)
    }
}

impl Workspace {
    fn sidebar_rows(&self, cx: &Context<Self>) -> Vec<Row> {
        let replica = &self.transcript.read(cx).replica;
        let is_open = |s: &SessionRow| self.is_shown(&s.sid, cx);
        // A chat nobody has said anything in yet is not worth a row.
        let is_draft = |s: &SessionRow| s.name.is_none() && s.preview.is_none();
        let all = nested(replica.sessions.clone());
        let sessions = all.iter().filter(|s| !is_draft(s) || is_open(s));

        let query = self.search.read(cx).text().trim();
        if !query.is_empty() {
            let chats: Vec<_> = sessions.filter(|s| !is_draft(s)).collect();
            let found = search(query, chats.iter().map(|s| (s.title(), project_of(s))));
            let row = |ix: usize| Row::Found(chats[ix].clone(), self.mark_of(chats[ix]), None);
            let mut rows: Vec<_> = found.iter().take(MOST_FOUND).map(|ix| row(*ix)).collect();
            let named: HashSet<_> = found.into_iter().map(|ix| &chats[ix].sid).collect();
            let heard = self.heard.1.iter().filter(|_| self.heard.0 == query);
            let heard = heard.filter(|heard| !named.contains(&heard.sid)).filter_map(|heard| {
                let session = chats.iter().find(|s| s.sid == heard.sid)?;
                Some(Row::Found((*session).clone(), None, Some(heard.snippet.clone())))
            });
            let heard: Vec<_> = heard.collect();
            if !heard.is_empty() {
                rows.push(Row::Label("In messages"));
                rows.extend(heard);
            }
            return rows;
        }
        // Those that a chat started show in that one.
        let sessions = sessions.filter(|s| s.by.is_none());
        if let Some(filter) = self.filter {
            let chats = sessions.filter(|s| self.mark_of(s) == Some(filter));
            return chats.map(|s| Row::Found(s.clone(), Some(filter), None)).collect();
        }
        let (later, sessions): (Vec<_>, Vec<_>) =
            sessions.partition(|s| s.later.is_some() && !is_open(s) && !s.blocked);
        let sessions = sessions.into_iter();
        let (put_away, sessions): (Vec<_>, Vec<_>) =
            sessions.partition(|s| s.archived && !is_open(s) && self.mark_of(s).is_none());
        let (pinned, sessions): (Vec<_>, Vec<_>) = sessions.into_iter().partition(|s| s.pinned);

        // Projects in order of their latest chat, which the list is sorted by.
        let mut projects: Vec<(&str, &str, Vec<&SessionRow>)> = Vec::new();
        for session in sessions {
            let path = folder_of(session);
            let name = project(path);
            match projects.iter_mut().find(|(n, p, _)| *n == name && (*p == path || name == "Scratch")) {
                Some((.., chats)) => chats.push(session),
                None => projects.push((name, path, vec![session])),
            }
        }
        let now = Local::now().timestamp_millis() as f64;
        // These show whatever their age.
        let matters = |s: &SessionRow| is_open(s) || self.mark_of(s).is_some();
        let is_recent = |s: &SessionRow| now - s.mtime < RECENT_DAYS * 86_400_000.;
        let mut rows = Vec::new();
        if !pinned.is_empty() {
            rows.push(Row::Label("Pinned"));
            rows.extend(pinned.into_iter().map(|s| Row::Found(s.clone(), self.mark_of(s), None)));
        }
        // Where a terminal is open; one in a copy counts for the project it is of.
        let open = replica.terminals.iter().filter(|shell| shell.job.as_ref().is_none_or(|job| !job.has_ended));
        let open: HashSet<_> = open
            .map(|shell| {
                let chat = replica.sessions.iter().find(|s| s.cwd.as_ref() == Some(&shell.folder));
                key(chat.map_or(&*shell.folder, folder_of))
            })
            .collect();
        let folds = &cx.global::<Prefs>().folded;
        let mut older = 0;
        for (name, path, chats) in projects {
            let lately = chats.iter().any(|s| is_recent(s) || matters(s));
            if !lately {
                older += 1;
                if !self.show_older {
                    continue;
                }
                if older == 1 {
                    rows.push(Row::Older { hidden: 0 });
                }
            }
            let folded = folds.iter().any(|folded| folded == name);
            let mark = chats.iter().filter_map(|s| self.mark_of(s)).min().filter(|_| folded);
            let all = self.unfolded.contains(name);
            let brief = |(ix, s): (usize, &&SessionRow)| matters(s) || ix < PER_PROJECT && (is_recent(s) || !lately);
            let count = chats.iter().enumerate().filter(|(ix, s)| brief((*ix, s))).count();
            let more = (count < chats.len() && !folded).then(|| if all { 0 } else { chats.len() - count });
            let terminal = open.contains(key(path));
            rows.push(Row::Project { name: name.to_owned(), path: path.to_owned(), folded, mark, more, terminal });
            if !folded {
                let shown = chats.iter().enumerate().filter(|(ix, s)| all || brief((*ix, s)));
                for (_, session) in shown {
                    rows.push(Row::Chat((*session).clone(), self.mark_of(session)));
                    if self.with_helpers.contains(&session.sid) {
                        let own = replica
                            .sessions
                            .iter()
                            .filter(|one| one.by.as_ref() == Some(&session.sid) && !one.archived);
                        let mut own: Vec<_> = own.collect();
                        own.sort_by(|a, b| b.busy.cmp(&a.busy).then(b.mtime.total_cmp(&a.mtime)));
                        rows.extend(own.into_iter().take(12).map(|one| Row::Helper(one.clone(), self.mark_of(one))));
                    }
                }
            }
        }
        if older > 0 && !self.show_older {
            rows.push(Row::Older { hidden: older });
        }
        if !later.is_empty() {
            rows.push(Row::Later { hidden: if self.show_later { 0 } else { later.len() } });
            if self.show_later {
                rows.extend(later.into_iter().map(|s| Row::Found(s.clone(), None, None)));
            }
        }
        if !put_away.is_empty() {
            let hidden = if self.show_archived { 0 } else { put_away.len() };
            rows.push(Row::Archived { hidden });
            if self.show_archived {
                rows.extend(put_away.into_iter().map(|s| Row::Found(s.clone(), None, None)));
            }
        }
        rows
    }

    fn mark_of(&self, session: &SessionRow) -> Option<Mark> {
        match () {
            () if session.blocked => Some(Mark::Blocked),
            () if session.busy => Some(Mark::Working),
            () => (session.unread || self.unseen.contains(&session.sid)).then_some(Mark::Unseen),
        }
    }

    /// Rows with where each one goes, and how tall they are together.
    fn placed_rows(&self, cx: &Context<Self>) -> (Vec<(SharedString, Row, f32)>, f32) {
        let mut y = 0.;
        let place = |row: Row| {
            let at = y;
            y += row.height();
            (row.key(), row, at)
        };
        let rows = self.sidebar_rows(cx).into_iter().map(place).collect();
        (rows, y)
    }

    fn scroll_to_row(&self, is_wanted: impl Fn(&Row) -> bool, cx: &Context<Self>) {
        let (rows, _) = self.placed_rows(cx);
        let Some((_, row, y)) = rows.iter().find(|(_, row, _)| is_wanted(row)) else { return };
        let room = f32::from(self.sidebar_scroll.bounds().size.height);
        let top = -f32::from(self.sidebar_scroll.offset().y);
        // What is new above it may push it down a little right after.
        if *y < top || y + row.height() > top + room - 40. {
            self.sidebar_scroll.set_offset(point(px(0.), px(-(y - room / 3.).max(0.))));
        }
    }

    /// Scrolls the sidebar to the open chat.
    pub fn reveal_open(&self, cx: &Context<Self>) {
        let open = self.transcript.read(cx).replica.open.clone();
        self.scroll_to_row(|row| row.session().is_some_and(|s| Some(&s.sid) == open.as_ref()), cx);
    }

    /// Chat ids in the order shown.
    pub fn listed_chats(&self, cx: &Context<Self>) -> Vec<String> {
        self.sidebar_rows(cx).iter().filter_map(|row| Some(row.session()?.sid.clone())).collect()
    }

    pub fn search_event(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.listed_chats(cx).len() as isize;
        let searching = !self.search.read(cx).text().trim().is_empty();
        match event {
            InputEvent::Changed => {
                self.found = 0;
                self.filter = None;
                let query = self.search.read(cx).text().trim().to_owned();
                if query.chars().count() > 1 {
                    self.request(json!({"type": "search", "query": query}), cx);
                }
                self.sidebar_scroll.set_offset(Point::default());
            }
            InputEvent::Up | InputEvent::Down if searching && count > 0 => {
                let by = if matches!(event, InputEvent::Up) { -1 } else { 1 };
                self.found = (self.found as isize + by).rem_euclid(count) as usize;
                let sid = self.listed_chats(cx).get(self.found).cloned();
                self.scroll_to_row(|row| row.session().map(|s| &s.sid) == sid.as_ref(), cx);
            }
            InputEvent::Submit if searching => {
                if let Some(sid) = self.listed_chats(cx).get(self.found).cloned() {
                    self.open_found(&sid, window, cx);
                }
            }
            InputEvent::Cancel => {
                self.clear_search(cx);
                self.focus_main(window, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// Opens a result of the search, at what was found in it.
    fn open_found(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search.read(cx).text().trim().to_owned();
        let heard = self.sidebar_rows(cx).into_iter().any(|row| match row {
            Row::Found(session, _, snippet) => session.sid == sid && snippet.is_some(),
            _ => false,
        });
        self.open(sid, window, cx);
        if heard {
            self.find_text(&query, window, cx);
        }
    }

    pub fn clear_search(&mut self, cx: &mut Context<Self>) {
        if !self.search.read(cx).text().is_empty() {
            self.search.update(cx, |search, cx| search.set_text("", cx));
        }
    }

    pub fn render_sidebar(&mut self, width: f32, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        if let Some(filter) = self.filter
            && !self.transcript.read(cx).replica.sessions.iter().any(|s| self.mark_of(s) == Some(filter))
        {
            self.filter = None;
        }
        let (rows, height) = self.placed_rows(cx);
        let in_block = self.page == Page::Chat && self.has_list_block();
        let at_right = cx.global::<Prefs>().sidebar_right;
        let searching = !self.search.read(cx).text().trim().is_empty();
        self.listed.update(&rows, searching);
        let replica = &self.transcript.read(cx).replica;
        let (connected, open) = (replica.connected, replica.open.clone());

        // The highlight is one element that moves between rows.
        let chosen = rows.iter().enumerate().find(|(ix, (_, row, _))| match row {
            Row::Found(session, ..) if searching => {
                self.listed_chats(cx).get(self.found) == Some(&session.sid) && *ix >= self.found
            }
            row => self.page == Page::Chat && row.session().is_some_and(|s| Some(&s.sid) == open.as_ref()),
        });
        let highlight = chosen.map(|(_, (_, row, y))| {
            div().glass(Glass::Row, 10., &theme).absolute().left_2().right_2().h(px(row.height() - 2.)).with_spring(
                "highlight",
                motion::spring().to(px(*y)),
                |d, y| d.top(y),
            )
        });

        // Only what is in sight, and a little around it.
        let top = -f32::from(self.sidebar_scroll.offset().y);
        let room = f32::from(self.sidebar_scroll.bounds().size.height);
        let room = if room > 0. { room } else { 1600. };
        let in_sight = |y: f32, row: &Row| y + row.height() > top - 200. && y < top + room + 200.;
        let left = self.listed.left.clone();
        let left = left.into_iter().filter(|(_, row, y, _)| in_sight(*y, row)).map(|(key, row, y, _)| {
            let row = div().absolute().left_0().top(px(y)).w_full().child(self.render_row(row, false, theme, cx));
            row.with_animation(ElementId::Name(format!("left {key}").into()), motion::fade(), |d, t| d.opacity(1. - t))
                .into_any_element()
        });
        let left: Vec<_> = left.collect();
        let is_empty = rows.is_empty();
        let mut shown = Vec::new();
        for (key, row, y) in rows.into_iter().filter(|(_, row, y)| in_sight(*y, row)) {
            let is_new = self.listed.entered.contains_key(&key);
            let content = self.render_row(row, true, theme, cx);
            let content = if is_new {
                let id = ElementId::Name(format!("new {key}").into());
                let appear = |d: gpui::Div, t: f32| d.opacity(t).left(px(SHIFT * (1. - t)));
                div().relative().child(content).with_animation(id, motion::fade(), appear).into_any_element()
            } else {
                content
            };
            let place = div().absolute().left_0().w_full().child(content);
            shown.push(place.with_spring(ElementId::Name(key), motion::spring().to(px(y)), |d, y| d.top(y)));
        }

        div()
            .w(px(width))
            .h_full()
            .flex()
            .flex_col()
            .text_size(ui::words(13.))
            .text_color(theme.text)
            .children((!in_block).then(|| {
                div()
                    .flex_none()
                    .h(px(HEADER))
                    .pl(px(if at_right { 10. } else { LIGHTS }))
                    .flex()
                    .items_center()
                    .pr(px(10.))
                    .child(self.render_toggle(theme, cx))
                    .child(div().flex_1().h_full().window_control_area(gpui::WindowControlArea::Drag))
                    .child(self.render_new_chat(theme, cx))
                    .on_mouse_down(MouseButton::Left, drag_window)
            }))
            .when(in_block, |d| d.pt(px(8.)))
            .child(self.render_search(theme, cx))
            .children(self.render_filters(theme, cx))
            .child(
                div()
                    .id("chats")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.sidebar_scroll)
                    .when(is_empty && searching, |d| {
                        d.child(div().px_4().pt_2().text_color(theme.muted).child(tr("No chats found")))
                    })
                    .child(div().relative().w_full().h(px(height)).children(left).children(highlight).children(shown)),
            )
            .child(
                div()
                    .flex_none()
                    .h(px(46.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .on_mouse_down(MouseButton::Left, drag_window)
                    .child(
                        ui::tool("settings", "settings", tip("settings", cx), self.page == Page::Settings, &theme)
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx)),
                    )
                    .child(
                        ui::tool("agents", "board", tip("agents", cx), self.page == Page::Agents, &theme)
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenAgents), cx)),
                    )
                    .child(
                        ui::tool("schedules", "clock", tip("schedules", cx), self.page == Page::Schedules, &theme)
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSchedules), cx)),
                    )
                    .child(div().flex_1())
                    .map(|d| match self.render_computer(theme, cx) {
                        Some(computer) => d.child(computer),
                        None if connected => d,
                        None => d.child(
                            div().pr_2().text_size(ui::words(12.)).text_color(theme.working).child(tr("Connecting…")),
                        ),
                    }),
            )
    }

    /// Shows or hides the sidebar; in the same place either way.
    pub fn render_toggle(&self, theme: Theme, cx: &Context<Self>) -> impl IntoElement + use<> {
        let toggle = ui::tool("toggle-sidebar", "sidebar", tip("sidebar", cx), false, &theme)
            .size(px(28.))
            .glass(if cx.global::<Prefs>().sidebar_hidden { Glass::Quiet } else { Glass::Row }, 9., &theme)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx));
        // With the sidebar hidden, a dot is all that says a chat wants you.
        let mark = cx
            .global::<Prefs>()
            .sidebar_hidden
            .then(|| self.transcript.read(cx).replica.sessions.iter().filter_map(|s| self.mark_of(s)).min())
            .flatten();
        let dot = mark.map(|mark| {
            let color = match mark {
                Mark::Blocked => theme.working,
                Mark::Unseen => theme.accent,
                Mark::Working => theme.muted,
            };
            ui::dot(color).absolute().top(px(3.)).right(px(3.))
        });
        div().relative().child(toggle).children(dot)
    }

    pub fn render_new_chat(&self, theme: Theme, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        ui::tool("new-chat", "compose", tip("new-chat", cx), false, &theme)
            .size(px(28.))
            .glass(Glass::Quiet, 9., &theme)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(NewChat), cx))
    }

    /// The sidebar's edge, which can be dragged. A double click puts it back.
    pub fn render_edge(&self, width: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let at_right = cx.global::<Prefs>().sidebar_right;
        let handle = div()
            .id("sidebar-edge")
            .absolute()
            .top_0()
            .bottom_0()
            .map(|d| if at_right { d.right(px(width - 5.)) } else { d.left(px(width - 5.)) })
            .w(px(8.))
            .occlude()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if event.click_count == 2 {
                        this.resizing = None;
                        Prefs::change(cx, |prefs| prefs.sidebar_width = WIDTH);
                    } else {
                        this.resizing = Some(width);
                    }
                }),
            );
        if self.resizing.is_none() {
            return handle;
        }
        // The pointer runs ahead of the edge, so all of the window listens.
        handle
            .left_0()
            .right_0()
            .w_full()
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                let all = window.viewport_size().width;
                let width = if at_right { all - event.position.x } else { event.position.x };
                this.resizing = Some(fitting(width.into(), all));
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(width) = this.resizing.take() {
                        Prefs::change(cx, |prefs| prefs.sidebar_width = width);
                    }
                }),
            )
    }

    fn render_search(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let empty = self.search.read(cx).text().is_empty();
        let keys = crate::keys::find("search").map(|s| s.display(cx.global::<Prefs>())).unwrap_or_default();
        div().flex_none().px(px(10.)).pb(px(6.)).child(
            div()
                .h(ui::row(32.))
                .px(px(9.))
                .flex()
                .items_center()
                .gap_2()
                .well(&self.search, 11., &theme)
                .line_height(ui::words(20.))
                .child(ui::icon("search", &theme).size(px(14.)))
                .child(div().flex_1().min_w_0().child(self.search.clone()))
                .child(if empty {
                    div().text_size(ui::words(11.5)).text_color(theme.faint).child(keys).into_any_element()
                } else {
                    ui::icon_button("clear-search", "close", &theme)
                        .size(px(20.))
                        .on_click(cx.listener(|this, _, _, cx| this.clear_search(cx)))
                        .into_any_element()
                }),
        )
    }

    /// What a row looks like, whatever its place. One that is on its way out
    /// is not `live`: it can no longer be clicked.
    fn render_row(&self, row: Row, live: bool, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let has_detail = row.has_detail();
        let line = div()
            .id(ElementId::Name(format!("row {}", row.key()).into()))
            .reachable(&theme)
            .mx_2()
            .h(px(row.height() - 2.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .cursor_pointer();
        // Headings stand closer to what they are about.
        let heading = |line: gpui::Stateful<gpui::Div>| {
            let line = line.h(ui::row(26.)).text_size(ui::words(12.)).text_color(theme.muted);
            line.font_weight(FontWeight::MEDIUM).hover(move |s| s.text_color(theme.text))
        };
        let quiet = |text: String| div().flex_none().text_size(ui::words(11.5)).text_color(theme.faint).child(text);
        match row {
            Row::Project { name, path, folded, mark, more, terminal } => {
                let [project, listed] = [(); 2].map(|()| name.clone());
                let head = heading(line)
                    .aria_label(format!("Project {name}"))
                    .aria_expanded(!folded)
                    .group("project")
                    .gap(px(5.))
                    .when(live, |d| {
                        let path = path.clone();
                        d.on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                this.show_icon_panel(path.clone(), event.position, window, cx);
                            }),
                        )
                    })
                    .child(
                        div()
                            .id("project-icon")
                            .flex_none()
                            .mr(px(3.))
                            .child(self.project_card(&path, 18., terminal, &theme, cx))
                            .when(live, |d| {
                                let path = path.clone();
                                d.hint("Change icon").on_click(cx.listener(
                                    move |this, event: &gpui::ClickEvent, window, cx| {
                                        cx.stop_propagation();
                                        // Below the icon, which shows every change.
                                        let at = event.position() + point(px(-8.), px(16.));
                                        this.show_icon_panel(path.clone(), at, window, cx);
                                    },
                                ))
                            }),
                    )
                    .child(div().min_w_0().truncate().child(name))
                    .child(
                        ui::icon(if folded { "right" } else { "down" }, &theme)
                            .size(px(11.))
                            .text_color(theme.faint)
                            .when(!folded, |d| d.invisible().group_hover("project", |s| s.visible())),
                    )
                    .child(div().flex_1())
                    .when(live, |d| {
                        d.on_click(cx.listener(move |_, _, _, cx| {
                            Prefs::change(cx, |prefs| {
                                let before = prefs.folded.len();
                                prefs.folded.retain(|folded| *folded != project);
                                if prefs.folded.len() == before {
                                    prefs.folded.push(project.clone());
                                }
                            });
                            cx.notify();
                        }))
                        .child(
                            ui::icon_button("new-here", "plus", &theme)
                                .size(px(20.))
                                .flex_none()
                                .rounded(px(6.))
                                .invisible()
                                .group_hover("project", |s| s.visible())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    let path = (!path.contains("/.")).then(|| path.clone());
                                    this.new_chat(path, window, cx);
                                })),
                        )
                    })
                    .children(mark.map(|mark| render_mark(mark, &theme)))
                    .children(more.filter(|_| live).map(|more| {
                        let label = if more > 0 { format!("{more} more") } else { "Show less".into() };
                        quiet(tr(label.clone()).to_string())
                            .id("more")
                            .reachable(&theme)
                            .aria_label(label.clone())
                            .font_weight(FontWeight::NORMAL)
                            .hover(move |s| s.text_color(theme.text))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if !this.unfolded.remove(&listed) {
                                    this.unfolded.insert(listed.clone());
                                }
                                cx.notify();
                            }))
                    }));
                div().pt(px(12.)).child(head).into_any_element()
            }
            Row::Label(label) => div()
                .px(px(18.))
                .pt(px(12.))
                .text_size(ui::words(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.muted)
                .child(tr(label))
                .into_any_element(),
            Row::Archived { hidden } => {
                let label: String = if hidden == 0 { "Hide archived".into() } else { format!("{hidden} archived") };
                let head = heading(line).aria_label(tr(label.clone())).child(tr(label)).when(live, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| {
                        this.show_archived = !this.show_archived;
                        cx.notify();
                    }))
                });
                div().pt(px(12.)).child(head).into_any_element()
            }
            Row::Later { hidden } => {
                let label: String =
                    if hidden == 0 { "Hide those for later".into() } else { format!("{hidden} for later") };
                let head = heading(line).aria_label(tr(label.clone())).child(tr(label)).when(live, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| {
                        this.show_later = !this.show_later;
                        cx.notify();
                    }))
                });
                div().pt(px(12.)).child(head).into_any_element()
            }
            Row::Older { hidden } => {
                let label = match hidden {
                    0 => "Hide older projects".to_owned(),
                    1 => "1 older project".to_owned(),
                    _ => format!("{hidden} older projects"),
                };
                let head = heading(line).aria_label(tr(label.clone())).child(tr(label)).when(live, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| {
                        this.show_older = !this.show_older;
                        cx.notify();
                    }))
                });
                div().pt(px(12.)).child(head).into_any_element()
            }
            Row::Chat(session, mark) => {
                let color = if mark == Some(Mark::Blocked) { theme.soft } else { theme.faint };
                let detail = has_detail.then(|| {
                    let doing = doing(&session.activity).to_owned();
                    div().truncate().text_size(ui::words(12.)).text_color(color).child(doing)
                });
                // pi is the usual one here, so only others are marked.
                let agent = (!matches!(&*session.agent, "" | "pi"))
                    .then(|| ui::agent_icon(&session.agent, &theme).size(px(12.)).text_color(theme.faint));
                let copy = session.worktree.is_some();
                let copy = copy.then(|| ui::icon("branch", &theme).size(px(12.)).text_color(theme.faint));
                // How many agents work for it right now.
                let helpers = (session.helpers > 0).then(|| {
                    let icon = ui::icon("parallel", &theme).size(px(12.)).text_color(theme.muted);
                    let count =
                        div().text_size(ui::words(11.5)).text_color(theme.muted).child(session.helpers.to_string());
                    let (sid, is_open) = (session.sid.clone(), self.with_helpers.contains(&session.sid));
                    let says =
                        format!("{} agent{} working", session.helpers, if session.helpers == 1 { "" } else { "s" });
                    div()
                        .id("helpers")
                        .reachable(&theme)
                        .aria_label(says.clone())
                        .aria_expanded(is_open)
                        .hint(says)
                        .h(px(20.))
                        .px(px(5.))
                        .flex()
                        .items_center()
                        .gap(px(3.))
                        .rounded(px(6.))
                        .hover(move |s| s.bg(theme.active))
                        .child(icon)
                        .child(count)
                        .child(ui::icon(if is_open { "down" } else { "right" }, &theme).size(px(9.)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .when(live, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if !this.with_helpers.remove(&sid) {
                                    this.with_helpers.insert(sid.clone());
                                }
                                cx.notify();
                            }))
                        })
                });
                let end = match mark {
                    Some(mark) => render_mark(mark, &theme),
                    None => quiet(ago(session.mtime)).into_any_element(),
                };
                let title = div().truncate().child(tidy_title(session.title()));
                self.chat_row(line, &session, live, theme, cx)
                    .aria_description(Self::chat_says(mark))
                    .gap(px(10.))
                    .when(mark.is_some(), |d| d.text_color(theme.text))
                    .child(div().min_w_0().flex_1().line_height(ui::words(18.)).child(title).children(detail))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .children(helpers)
                            .children(copy)
                            .children(agent)
                            .child(end),
                    )
                    .into_any_element()
            }
            Row::Helper(session, mark) => {
                let end = match mark {
                    Some(mark) => render_mark(mark, &theme),
                    None => quiet(ago(session.mtime)).into_any_element(),
                };
                let icon = ui::agent_icon(&session.agent, &theme).size(px(12.)).text_color(theme.faint);
                let title = div().flex_1().min_w_0().truncate().child(tidy_title(session.title()));
                self.chat_row(line, &session, live, theme, cx)
                    .aria_description(Self::chat_says(mark))
                    .pl(px(24.))
                    .gap(px(8.))
                    .text_size(ui::words(12.5))
                    .child(icon)
                    .child(title)
                    .child(end)
                    .into_any_element()
            }
            Row::Found(session, mark, snippet) => {
                let icon = self.project_icon(folder_of(&session), 18., &theme, cx);
                let color = if mark == Some(Mark::Blocked) { theme.soft } else { theme.faint };
                let detail = snippet.or_else(|| has_detail.then(|| doing(&session.activity).to_owned()));
                let detail =
                    detail.map(|text| div().truncate().text_size(ui::words(12.)).text_color(color).child(text));
                let end = match mark {
                    Some(mark) => render_mark(mark, &theme),
                    None => quiet(ago(session.mtime)).into_any_element(),
                };
                let title = div().truncate().child(tidy_title(session.title()));
                self.chat_row(line, &session, live, theme, cx)
                    .aria_description(Self::chat_says(mark))
                    .gap(px(8.))
                    .child(icon)
                    .child(div().min_w_0().flex_1().line_height(ui::words(18.)).child(title).children(detail))
                    .child(end)
                    .into_any_element()
            }
        }
    }

    /// How many chats work and how many wait; a click lists only those.
    fn render_filters(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sessions = &self.transcript.read(cx).replica.sessions;
        let own = || sessions.iter().filter(|s| s.by.is_none());
        let count = |mark| own().filter(|s| self.mark_of(s) == Some(mark)).count();
        let filters = [
            (Mark::Blocked, count(Mark::Blocked), "needs you", "need you"),
            (Mark::Working, count(Mark::Working), "working", "working"),
            (Mark::Unseen, count(Mark::Unseen), "done", "done"),
        ];
        if !self.search.read(cx).text().is_empty() || filters.iter().all(|(_, count, ..)| *count == 0) {
            return None;
        }
        let pills = filters.into_iter().filter(|(mark, count, ..)| *count > 0 || self.filter == Some(*mark));
        let pills = pills.map(|(mark, count, one, many)| {
            let is_on = self.filter == Some(mark);
            div()
                .id(one)
                .reachable(&theme)
                .aria_label(format!("{count} {}", if count == 1 { one } else { many }))
                .h(ui::row(24.))
                .px(px(9.))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .glass(if is_on { Glass::Row } else { Glass::Quiet }, 12., &theme)
                .cursor_pointer()
                .text_size(ui::words(12.))
                .text_color(if is_on { theme.text } else { theme.muted })
                .hover(move |s| s.text_color(theme.text))
                .child(render_mark(mark, &theme))
                .child(tr(format!("{count} {}", if count == 1 { one } else { many })))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.filter = (this.filter != Some(mark)).then_some(mark);
                    this.sidebar_scroll.set_offset(Point::default());
                    cx.notify();
                }))
        });
        let pills: Vec<_> = pills.collect();
        Some(div().flex_none().px(px(10.)).pt(px(4.)).pb(px(2.)).flex().gap(px(6.)).children(pills).into_any_element())
    }

    /// What every kind of chat row does.
    /// What the dot at its end says without words.
    fn chat_says(mark: Option<Mark>) -> &'static str {
        match mark {
            Some(Mark::Blocked) => "Needs you",
            Some(Mark::Working) => "Working",
            Some(Mark::Unseen) => "Done, not seen yet",
            _ => "",
        }
    }

    fn chat_row(
        &self,
        line: gpui::Stateful<gpui::Div>,
        session: &SessionRow,
        live: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let is_open = self.transcript.read(cx).replica.open.as_ref() == Some(&session.sid);
        let (sid, menu_sid) = (session.sid.clone(), session.sid.clone());
        let is_beside = !is_open && self.is_shown(&session.sid, cx);
        let name = tidy_title(session.title());
        let dragged = Dragged { sid: session.sid.clone(), title: tidy_title(session.title()) };
        line.when(is_beside && self.page == Page::Chat, |d| d.bg(theme.hover))
            .text_color(if is_open { theme.text } else { theme.soft })
            .hover(move |s| s.bg(theme.hover).text_color(theme.text))
            .active(move |s| s.bg(theme.pressed))
            .when(live, |d| {
                d.reachable(&theme)
                    .aria_label(name)
                    .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                    .on_click(cx.listener(
                        move |this, event: &ClickEvent, window, cx| match event.modifiers().platform {
                            true => this.open_beside(Some(&sid), window, cx),
                            false => this.open_found(&sid, window, cx),
                        },
                    ))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            let sid = menu_sid.clone();
                            this.row_menu = Some(RowMenu { sid, at: event.position });
                            cx.notify();
                        }),
                    )
            })
    }

    pub fn render_row_menu(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let menu = self.row_menu.as_ref()?;
        let item = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                // Where the keyboard goes when it is what opened this.
                .when(id == "pin", |d| d.track_focus(&self.menu_focus))
                .reachable(&theme)
                .aria_label(tr(label))
                .px_3()
                .h(ui::row(30.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .cursor_pointer()
                .hover(move |s| s.bg(theme.active))
                .child(tr(label))
        };
        let [rename, copy, put_away, pin] = [(); 4].map(|()| menu.sid.clone());
        let row = self.transcript.read(cx).replica.sessions.iter().find(|s| s.sid == menu.sid);
        let (pinned, archived) = row.map(|s| (s.pinned, s.archived)).unwrap_or_default();
        let is_unread = row.is_some_and(|s| self.mark_of(s) == Some(Mark::Unseen));
        let (is_muted, is_later) = row.map(|s| (s.muted, s.later.is_some())).unwrap_or_default();
        let is_busy = row.is_some_and(|s| s.busy);
        let mut kept = vec![
            (if is_unread { "Mark as read" } else { "Mark as unread" }, json!({"unread": !is_unread})),
            (if is_muted { "Unmute" } else { "Mute" }, json!({"muted": !is_muted})),
        ];
        if is_later {
            kept.push(("Bring back now", json!({"later": false})));
        } else {
            kept.extend(is_busy.then(|| ("Later: when it is done", json!({"later": {}}))));
            let times = later_times(Local::now()).into_iter();
            kept.extend(times.map(|(label, until)| (label, json!({"later": {"until": until}}))));
        }
        let in_copy = row.is_some_and(|s| s.worktree.is_some()).then(|| menu.sid.clone());
        let is_pi = row.is_none_or(|s| matches!(&*s.agent, "" | "pi"));
        let (window_sid, beside, branched) = (menu.sid.clone(), menu.sid.clone(), menu.sid.clone());
        let window_computer = self.computer.clone();
        // Keep it on screen, however low or far right the chat was clicked.
        let items = 6 + kept.len() + usize::from(is_pi) + usize::from(in_copy.is_some());
        let (height, width) = (items as f32 * 30. + 8., 236.);
        let size = window.viewport_size();
        let left = f32::from(menu.at.x).min(f32::from(size.width) - width - 8.).max(8.);
        let top = f32::from(menu.at.y).min(f32::from(size.height) - height - 8.).max(8.);
        Some(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .p_1()
                .occlude()
                .glass(Glass::Menu, 12., &theme)
                .text_size(ui::words(13.))
                .text_color(theme.text)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.row_menu = None;
                    cx.notify();
                }))
                .child(item("pin", if pinned { "Unpin" } else { "Pin" }).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.row_menu = None;
                        this.request(json!({"type": "mark", "sid": pin, "pinned": !pinned}), cx);
                        cx.notify();
                    },
                )))
                .child(item("rename", "Rename…").on_click(cx.listener(move |this, _, window, cx| {
                    this.row_menu = None;
                    this.show_palette(Kind::Rename(rename.clone()), window, cx);
                })))
                // Only pi can go on with a chat by this id.
                .children(is_pi.then(|| {
                    item("copy-id", "Copy resume command").on_click(cx.listener(move |this, _, _, cx| {
                        this.row_menu = None;
                        cx.write_to_clipboard(ClipboardItem::new_string(format!("pi --session {copy}")));
                        this.show_toast("Copied".into(), cx);
                    }))
                }))
                .child(item("beside", "Open beside").on_click(cx.listener(move |this, _, window, cx| {
                    this.row_menu = None;
                    this.open_beside(Some(&beside), window, cx);
                })))
                .child(item("window", "Open in new window").on_click(cx.listener(move |this, _, _, cx| {
                    this.row_menu = None;
                    crate::open_window(Some(window_sid.clone()), window_computer.clone(), cx);
                    cx.notify();
                })))
                .child(item("branch", "Branch into a new chat").on_click(cx.listener(move |this, _, window, cx| {
                    this.row_menu = None;
                    this.branch_chat(&branched, window, cx);
                })))
                .children(in_copy.map(|sid| {
                    item("remove-copy", "Remove its copy of the project").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.row_menu = None;
                            this.request(json!({"type": "remove_worktree", "sid": sid}), cx);
                            cx.notify();
                        },
                    ))
                }))
                .children(kept.into_iter().map(|(label, fields)| {
                    let sid = menu.sid.clone();
                    item(label, label).on_click(cx.listener(move |this, _, _, cx| {
                        this.row_menu = None;
                        this.unseen.remove(&sid);
                        let mut mark = fields.clone();
                        (mark["type"], mark["sid"]) = ("mark".into(), sid.clone().into());
                        this.request(mark, cx);
                        cx.notify();
                    }))
                }))
                .child(item("archive", if archived { "Unarchive" } else { "Archive" }).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.row_menu = None;
                        this.archive(&put_away, !archived, window, cx);
                        cx.notify();
                    },
                )))
                .map(|menu| {
                    crate::motion::opens(
                        ElementId::Name(
                            format!("row-menu {}", self.row_menu.as_ref().map_or("", |menu| &menu.sid)).into(),
                        ),
                        menu,
                    )
                }),
        )
    }

    /// The same by keyboard, for the open chat.
    pub fn show_chat_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sid) = self.transcript.read(cx).replica.open.clone() else { return };
        self.composer.iter().for_each(|composer| composer.blur());
        self.row_menu = Some(RowMenu { sid, at: point(px(self.page_at.0 + 16.), px(self.page_at.1 + 40.)) });
        window.focus(&self.menu_focus, cx);
        cx.notify();
    }

    /// Puts a chat away, or back. It can still be found by searching.
    fn archive(&mut self, sid: &str, away: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.request(json!({"type": "mark", "sid": sid, "archived": away}), cx);
        let is_open = self.transcript.read(cx).replica.open.as_deref() == Some(sid);
        if away && self.close_chat(sid, window, cx) {
            return;
        }
        if away
            && is_open
            && let Some(next) = self.listed_chats(cx).into_iter().find(|other| other != sid)
        {
            self.open(&next, window, cx);
        }
    }
}

fn render_mark(mark: Mark, theme: &Theme) -> AnyElement {
    match mark {
        Mark::Blocked => ui::dot(theme.working).into_any_element(),
        Mark::Working => ui::working("working", theme).into_any_element(),
        Mark::Unseen => ui::dot(theme.accent).into_any_element(),
    }
}

/// Lets an empty part of the window move it, as a title bar would.
pub fn drag_window(event: &MouseDownEvent, window: &mut Window, _: &mut gpui::App) {
    if event.click_count == 2 {
        #[cfg(mac)]
        window.titlebar_double_click();
        #[cfg(not(mac))]
        window.zoom_window();
    } else {
        window.start_window_move();
    }
}

#[cfg(test)]
mod tests {
    use super::doing;

    #[test]
    fn says_what_a_command_is_for() {
        assert_eq!(doing("cd /a/b && export X=1; cargo test"), "cargo test");
        assert_eq!(doing("cd /a/very/long/pa…"), "Running a command");
        assert_eq!(doing("Editing main.rs"), "Editing main.rs");
        assert_eq!(doing(""), "Working");
    }
}
