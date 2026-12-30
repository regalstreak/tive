//! What was committed and what was put aside, as a page of the Changes tool, and what to
//! do about a merge that is not finished.

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Datelike as _, Local};
use gpui::{
    AnimationExt as _, AnyElement, Context, FontWeight, ListAlignment, ListState, RenderImage, div, img, list,
    prelude::*, px,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tive_core::replica::DEVICE;

use crate::changes::{Changes, File};
use crate::glass::{Glass, Material as _};
use crate::sidebar::ago;
use crate::theme::{MONO, Theme};
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::workspace::Workspace;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
struct Commit {
    id: String,
    short: String,
    title: String,
    by: String,
    /// By which GitHub knows whose it is. Older bridges do not say.
    email: String,
    at: f64,
    names: Vec<String>,
    /// None if there is nowhere to push to.
    pushed: Option<bool>,
}

/// Changes that wait somewhere else until they are wanted.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
struct Aside {
    id: String,
    title: String,
    branch: String,
    at: f64,
}

/// One of them, whose files are looked at.
#[derive(Clone, Debug, Default)]
pub struct Opened {
    pub id: String,
    title: String,
    /// All of what is said in it.
    text: String,
    about: String,
    is_aside: bool,
    /// The last one, and nowhere else yet.
    can_go: bool,
}

pub struct Past {
    is_loading: bool,
    commits: Vec<Commit>,
    asides: Vec<Aside>,
    has_more: bool,
    list: ListState,
    /// By the address of whoever it is.
    faces: Faces,
    pub open: Option<Opened>,
}

impl Past {
    fn count(&self) -> usize {
        self.asides.len() + self.commits.len() + usize::from(self.has_more)
    }
}

/// The pictures of people, as far as GitHub has any.
type Faces = HashMap<String, Arc<RenderImage>>;

/// Asked to be sure about these. No file is called that.
const GIVE_UP: &str = "\0give up";
const DROP: &str = "\0drop";

impl Workspace {
    fn changes_of(&mut self) -> Option<&mut Changes> {
        self.changes.as_mut()
    }

    pub fn show_past(&mut self, cx: &mut Context<Self>) {
        let Some(changes) = self.changes_of() else { return };
        (changes.pulls, changes.confirming, changes.loading) = (false, None, false);
        let faces = changes.past.take().map(|past| past.faces).unwrap_or_default();
        changes.past = Some(Past {
            faces,
            is_loading: true,
            commits: Vec::new(),
            asides: Vec::new(),
            has_more: false,
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            open: None,
        });
        self.ask_past(0, cx);
        cx.notify();
    }

    pub fn ask_past(&mut self, skip: usize, cx: &mut Context<Self>) {
        self.command("git_log", json!({"skip": skip}), cx);
    }

    /// What was asked for is here: the list, or the files of one.
    pub fn past_told(&mut self, frame: &Value, cx: &mut Context<Self>) {
        let Some(changes) = self.changes_of() else { return };
        let Some(past) = &mut changes.past else { return };
        if frame["type"] == "faces" {
            for one in frame["people"].as_array().into_iter().flatten() {
                let picture = one["picture"].as_str().and_then(|data| STANDARD.decode(data).ok());
                let picture = picture.and_then(|bytes| crate::transcript::picture_of(&bytes, (FACE, FACE)));
                if let (Some(email), Some(picture)) = (one["email"].as_str(), picture) {
                    past.faces.insert(email.to_owned(), picture);
                }
            }
            return cx.notify();
        }
        if frame["type"] == "git_log" {
            let commits: Vec<Commit> = Deserialize::deserialize(&frame["commits"]).unwrap_or_default();
            let skip = frame["skip"].as_u64().unwrap_or(0) as usize;
            // Asked for twice, or for a list that began anew meanwhile.
            if skip > past.commits.len() {
                return;
            }
            past.commits.truncate(skip);
            past.commits.extend(commits);
            past.asides = Deserialize::deserialize(&frame["stashes"]).unwrap_or_default();
            (past.has_more, past.is_loading) = (frame["more"] == true, false);
            let at = past.list.logical_scroll_top();
            past.list.reset(past.count());
            if at.item_ix < past.count() {
                past.list.scroll_to(at);
            }
            let new = &past.commits[skip.min(past.commits.len())..];
            if new.iter().any(|one| !one.email.is_empty() && !past.faces.contains_key(&one.email)) {
                self.command("faces", json!({"skip": skip}), cx);
            }
            return cx.notify();
        }
        let Some(open) = past.open.as_mut().filter(|open| frame["commit"] == *open.id) else { return };
        open.text = frame["text"].as_str().unwrap_or_default().to_owned();
        let files: Vec<File> = Deserialize::deserialize(&frame["files"]).unwrap_or_default();
        changes.standing.files = files;
        changes.standing.more = frame["more"].as_u64().unwrap_or(0) as u32;
        changes.loading = false;
        changes.rebuild();
        cx.notify();
    }

    fn open_past(&mut self, open: Opened, cx: &mut Context<Self>) {
        let Some(changes) = self.changes_of() else { return };
        let Some(past) = &mut changes.past else { return };
        let id = open.id.clone();
        past.open = Some(open);
        changes.confirming = None;
        changes.loading = true;
        self.forget_files();
        self.command("commit_files", json!({"commit": id}), cx);
        cx.notify();
    }

    fn close_past(&mut self, cx: &mut Context<Self>) {
        let Some(changes) = self.changes_of() else { return };
        (changes.confirming, changes.loading) = (None, false);
        if let Some(past) = &mut changes.past {
            past.open = None;
        }
        self.forget_files();
        self.ask_past(0, cx);
        cx.notify();
    }

    /// The files on the page are of something else now.
    fn forget_files(&mut self) {
        let Some(changes) = self.changes_of() else { return };
        changes.standing.files.clear();
        changes.standing.more = 0;
        changes.open.clear();
        changes.diffs.clear();
        changes.pictures.clear();
        changes.rebuild();
    }

    /// Asks once more before what cannot be taken back.
    fn is_sure(&mut self, about: &str, cx: &mut Context<Self>) -> bool {
        let Some(changes) = self.changes_of() else { return false };
        if changes.confirming.as_deref() == Some(about) {
            changes.confirming = None;
            return true;
        }
        changes.confirming = Some(about.to_owned());
        cx.notify();
        false
    }

    pub fn put_aside(&mut self, cx: &mut Context<Self>) {
        self.git_works("put_aside", json!({}), cx);
    }

    pub fn bring_in(&mut self, branch: &str, cx: &mut Context<Self>) {
        self.git_works("bring_in", json!({"branch": branch}), cx);
    }

    fn git_works(&mut self, what: &str, with: Value, cx: &mut Context<Self>) {
        if let Some(changes) = self.changes_of() {
            changes.working = true;
        }
        self.command(what, with, cx);
        cx.notify();
    }

    // --- drawing ---

    pub fn render_past(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(past) = self.changes.as_ref().and_then(|changes| changes.past.as_ref()) else {
            return div().into_any_element();
        };
        let empty = |what: &'static str| {
            let page = div().flex_1().flex().items_center().justify_center().text_size(ui::words(12.5));
            page.text_color(theme.faint).child(what).into_any_element()
        };
        if past.count() == 0 {
            return empty(if past.is_loading { "Reading the history…" } else { "Nothing was committed yet" });
        }
        let whose = self.drawn_there;
        let row = cx.processor(move |this: &mut Self, ix, _, cx| {
            let gone = div().into_any_element();
            this.as_drawn(whose, |this| this.render_past_row(ix, theme, cx), gone)
        });
        div().flex_1().min_h_0().child(list(past.list.clone(), row).size_full()).into_any_element()
    }

    fn render_past_row(&mut self, ix: usize, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(past) = self.changes.as_ref().and_then(|changes| changes.past.as_ref()) else {
            return div().into_any_element();
        };
        let asides = past.asides.len();
        let Some(at) = ix.checked_sub(asides) else {
            let one = past.asides[ix].clone();
            let title = if one.title.is_empty() { format!("Changes on {}", one.branch) } else { one.title.clone() };
            let about = format!("Put aside · {}", ago(one.at));
            let sign = ui::icon("archive", &theme).size(px(14.)).text_color(theme.muted);
            let sign = div().flex_none().size(px(FACE)).flex().items_center().justify_center().child(sign);
            let row = row(ix, sign, &title, Vec::new(), about.clone(), &theme);
            let open = Opened { id: one.id, title, about, is_aside: true, ..Opened::default() };
            let row = row.on_click(cx.listener(move |this, _, _, cx| this.open_past(open.clone(), cx)));
            return div().w_full().child(row).into_any_element();
        };
        let Some(one) = past.commits.get(at).cloned() else {
            let count = past.commits.len();
            let more = ui::button("past-more", "Earlier ones", &theme)
                .on_click(cx.listener(move |this, _, _, cx| this.ask_past(count, cx)));
            return div().py(px(8.)).flex().justify_center().child(more).into_any_element();
        };
        let plain = |name: &String| name.trim_start_matches("HEAD -> ").trim_start_matches("tag: ").to_owned();
        let all: Vec<_> = one.names.iter().map(plain).collect();
        // Where it was pushed to says nothing new if the branch is here as well.
        let says_more = |name: &String| {
            let twice = name.split_once('/').is_some_and(|(_, end)| all.iter().any(|other| other == end));
            !twice && !name.ends_with("/HEAD")
        };
        let names = all.iter().filter(|name| says_more(name)).take(2).cloned().map(|name| {
            div()
                .flex_none()
                .max_w(px(130.))
                .truncate()
                .px(px(6.))
                .rounded(px(5.))
                .bg(theme.active)
                .text_size(ui::words(11.))
                .text_color(theme.soft)
                .child(name)
        });
        let waits = one.pushed == Some(false);
        let names = names.map(IntoElement::into_any_element).collect();
        let is_there = past.faces.get(&one.email).cloned();
        let says = format!("{} · {}", one.by, one.short);
        let line = row(ix, face(&one, is_there, &theme), &one.title, names, says, &theme)
            .when(waits, |d| d.child(ui::icon("up", &theme).size(px(11.)).text_color(theme.accent)))
            .when(waits, |d| d.hint("Not pushed yet"))
            .child(faint(time(one.at), &theme));
        // Each day has a heading.
        let day = day(one.at);
        let before = at.checked_sub(1).and_then(|before| past.commits.get(before));
        let heads = before.is_none_or(|before| self::day(before.at) != day).then(|| {
            let line = div().px(px(2. * crate::panel::EDGE)).pt(px(if ix == 0 { 6. } else { 16. })).pb(px(5.));
            line.text_size(ui::words(12.)).font_weight(FontWeight::MEDIUM).text_color(theme.muted).child(day)
        });
        let about = format!("{} · {} · {}", one.short, one.by, ago(one.at));
        let can_go = at == 0 && one.pushed != Some(true);
        let open = Opened { id: one.id, title: one.title, about, can_go, ..Opened::default() };
        let line = line.on_click(cx.listener(move |this, _, _, cx| this.open_past(open.clone(), cx)));
        div().w_full().children(heads).child(line).into_any_element()
    }

    /// Above the files of one: what it is, and what can be done with it.
    pub fn render_past_head(&self, one: &Opened, theme: Theme, cx: &Context<Self>) -> AnyElement {
        let confirming = self.changes.as_ref().and_then(|changes| changes.confirming.as_deref());
        let id = one.id.clone();
        let [back, gone] = [id.clone(), id];
        let more = one.text.strip_prefix(&*one.title).unwrap_or_default().trim().to_owned();
        let buttons = div()
            .flex_none()
            .flex()
            .gap(px(6.))
            .when(one.is_aside, |d| {
                let sure = confirming == Some(DROP);
                d.child(
                    ui::button("aside-drop", if sure { "Click again to remove" } else { "Remove" }, &theme)
                        .when(sure, |d| d.text_color(theme.removed))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.is_sure(DROP, cx) {
                                this.close_past(cx);
                                this.git_works("drop_aside", json!({"commit": gone}), cx);
                            }
                        })),
                )
                .child(ui::primary("aside-back", "Bring back", &theme).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.close_past(cx);
                        this.git_works("bring_out", json!({"commit": back}), cx);
                    },
                )))
            })
            .when(one.can_go, |d| {
                d.child(
                    ui::button("uncommit", "Take back", &theme).hint("No longer committed; the changes stay").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.close_past(cx);
                            this.git_works("uncommit", json!({}), cx);
                        }),
                    ),
                )
            });
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(ui::words(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text)
                    .child(one.title.clone()),
            )
            .child(div().text_size(ui::words(12.)).text_color(theme.faint).child(one.about.clone()))
            .when(!more.is_empty(), |d| {
                d.child(
                    div()
                        .id("past-text")
                        .mt(px(4.))
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .text_size(ui::words(12.5))
                        .text_color(theme.soft)
                        .font_family(MONO)
                        .child(more),
                )
            });
        div()
            .flex_none()
            .px(px(10.))
            .py(px(8.))
            .flex()
            .items_start()
            .gap(px(8.))
            .child(
                ui::icon_button("past-back", "back", &theme)
                    .size(px(24.))
                    .hint("All commits")
                    .on_click(cx.listener(|this, _, _, cx| this.close_past(cx))),
            )
            .child(words)
            .child(buttons)
            .into_any_element()
    }

    /// Which of two versions a file is to have.
    pub fn render_sides(&self, at: usize, path: &str, theme: &Theme, cx: &Context<Self>) -> gpui::Div {
        let side = |id: &'static str, label: &'static str, tip: &'static str, theirs: bool| {
            let path = path.to_owned();
            ui::button((id, at), label, theme).h(ui::row(22.)).text_size(ui::words(12.)).hint(tip).on_click(
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.command("take_side", json!({"path": path, "theirs": theirs}), cx);
                }),
            )
        };
        div()
            .flex_none()
            .flex()
            .gap(px(4.))
            .child(side("side-ours", "Ours", "The file as this branch has it", false))
            .child(side("side-theirs", "Theirs", "The file as it comes in", true))
    }

    /// Says that a merge or the like waits for decisions, and ends it.
    pub fn render_unfinished(&self, theme: Theme, cx: &Context<Self>) -> Option<AnyElement> {
        let changes = self.changes.as_ref()?;
        let what = changes.standing.unfinished.clone().or((changes.standing.conflicts() > 0).then(|| "merge".into()))?;
        let is_in_git = changes.standing.unfinished.is_some();
        let count = changes.standing.conflicts();
        let says = match count {
            0 => format!("This {what} can go on"),
            1 => "1 file does not fit together".into(),
            _ => format!("{count} files do not fit together"),
        };
        let sure = changes.confirming.as_deref() == Some(GIVE_UP);
        let bar = div()
            .flex_none()
            .mx(px(10.))
            .my(px(8.))
            .min_h(px(40.))
            .pl(px(13.))
            .pr(px(6.))
            .py(px(6.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .glass(Glass::Card, 14., &theme)
            .text_size(ui::words(12.5))
            .text_color(theme.soft)
            .child(ui::dot(if count > 0 { theme.working } else { theme.added }))
            .child(says)
            .child(div().flex_1())
            .when(is_in_git, |d| {
                d.child(
                    ui::button("give-up", if sure { "Click again to give up" } else { "Give up" }, &theme)
                        .when(sure, |d| d.text_color(theme.removed))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.is_sure(GIVE_UP, cx) {
                                this.git_works("git_finish", json!({"gives_up": true}), cx);
                            }
                        })),
                )
            })
            .when(count > 0, |d| {
                d.child(ui::primary("solve", "Ask the agent", &theme).on_click(cx.listener(|this, _, _, cx| {
                    this.command("conflict_task", json!({"from": DEVICE}), cx);
                })))
            })
            .when(count == 0 && is_in_git, |d| {
                d.child(ui::primary("go-on", "Go on", &theme).on_click(cx.listener(|this, _, _, cx| {
                    this.git_works("git_finish", json!({}), cx);
                })))
            });
        Some(bar.into_any_element())
    }
}

fn faint(text: impl Into<gpui::SharedString>, theme: &Theme) -> gpui::Div {
    div().flex_none().text_size(ui::words(12.)).text_color(theme.faint).child(text.into())
}

/// How large a person is shown.
const FACE: f32 = 26.;

/// Whoever it was: a picture, or two letters in a color of their own.
fn face(one: &Commit, picture: Option<Arc<RenderImage>>, theme: &Theme) -> gpui::Div {
    let round = div().flex_none().size(px(FACE)).rounded_full().overflow_hidden();
    if let Some(picture) = picture {
        let picture = img(picture).size_full().rounded_full();
        let appears = gpui::ElementId::Name(format!("face {}", one.id).into());
        return round.child(picture.with_animation(appears, crate::motion::fade(), |d, t| d.opacity(t)));
    }
    let letters = crate::projects::initials(&one.by);
    let color = one.by.bytes().fold(7usize, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte.into()));
    let ink = crate::projects::ink(color % 10, theme.dark);
    let round = round.flex().items_center().justify_center().bg(ink.opacity(0.16)).text_color(ink);
    round.text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).child(letters)
}

fn when(at: f64) -> DateTime<Local> {
    DateTime::from_timestamp_millis(at as i64).unwrap_or_default().with_timezone(&Local)
}

fn time(at: f64) -> String {
    when(at).format("%H:%M").to_string()
}

/// "Today", "Yesterday", "Monday, 28 December", with the year if it is another one.
fn day(at: f64) -> String {
    let (day, today) = (when(at).date_naive(), Local::now().date_naive());
    match (today - day).num_days() {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ if day.year() == today.year() => day.format("%A, %-d %B").to_string(),
        _ => day.format("%-d %B %Y").to_string(),
    }
}

/// Two lines beside a sign: what it is, and whose.
fn row(
    ix: usize,
    sign: impl IntoElement,
    title: &str,
    names: Vec<AnyElement>,
    about: String,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    let theme = *theme;
    let title_line =
        div().min_w_0().truncate().text_size(ui::words(13.)).text_color(theme.text).child(title.to_owned());
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(div().flex().items_center().gap(px(6.)).child(title_line).children(names))
        .child(div().truncate().text_size(ui::words(11.5)).text_color(theme.faint).child(about));
    div()
        .id(("past", ix))
        .reachable(&theme)
        .aria_label(title.to_owned())
        .mx(px(crate::panel::EDGE))
        .h(ui::row(46.))
        .px(px(crate::panel::EDGE))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(px(9.))
        .cursor_pointer()
        .hover(move |s| s.bg(theme.hover))
        .active(move |s| s.bg(theme.pressed))
        .child(sign)
        .child(words)
}
