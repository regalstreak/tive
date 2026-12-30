//! The tabs of a project and what one does to its blocks besides dragging them:
//! by key, by name, and back again. The layout itself belongs to the bridge, one
//! for each project; this follows it and tells it what a person changed.

use std::time::{Duration, Instant};

use gpui::{AnimationExt as _, Context, MouseButton, Render, Window, div, prelude::*, px};
use serde_json::{Value, json};
use tive_core::layout::{Layout, Rect, Side, Spot};

use crate::blocks::Block;
use crate::glass::Material as _;
use crate::keys::BlockAction;
use crate::lang::tr;
use crate::motion;
use crate::palette::Kind;
use crate::panel::{Held, Tool};
use crate::prefs::Prefs;
use crate::theme::Theme;
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::workspace::{Page, Workspace};

/// The strip with the tabs, which is only there when there are several.
pub const BAR: f32 = 38.;
/// The same where they are below each other.
const COLUMN: f32 = 176.;
/// So close to an edge, the mouse brings what hides there.
const NEAR: f32 = 4.;
const MOST_UNDO: usize = 20;

/// What came because the mouse is at its edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Peek {
    List,
    Tabs,
}

/// The layout of the bridge that this window follows.
#[derive(Default)]
pub struct Followed {
    folder: String,
    /// What the bridge will have reached once it heard all that was sent.
    rev: u64,
    /// As it is there.
    layout: Option<Layout>,
}

/// Something that was closed.
pub struct Closed {
    at: Instant,
    /// Where everything was, and what is left.
    before: Layout,
    after: Layout,
    /// A terminal that goes on for a while.
    shell: Option<String>,
    /// A web page that is kept for a while.
    page: Option<String>,
}

/// What the menu of a tab offers.
#[derive(Clone, Debug)]
enum TabDo {
    Rename,
    Window,
    Save,
    /// To another project, by its folder.
    To(String),
    Join,
    Close,
    Others,
}

/// A tab that is held.
#[derive(Clone)]
pub struct HeldTab {
    at: usize,
    title: String,
}

impl Render for HeldTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.title.clone();
        cx.new(|_| Held { id: String::new(), title, icon: "panel", others: Vec::new() })
    }
}

impl Workspace {
    // --- the layout of the bridge ---

    /// The folder of the chat that is looked at, as the bridge knows it.
    fn layout_folder(&self, cx: &gpui::App) -> Option<String> {
        self.transcript.read(cx).replica.meta.cwd.clone()
    }

    /// What the bridge has for a project. None from one that keeps no layouts.
    fn known_layout(&self, folder: &str, cx: &gpui::App) -> Option<(u64, Option<Layout>)> {
        let home = self.columns.iter().find(|column| column.id == self.home)?;
        let replica = &home.transcript.read(cx).replica;
        replica.layouts_known.then(|| {
            let one = replica.layouts.iter().find(|one| one["folder"] == *folder);
            let layout = one.and_then(|one| serde_json::from_value(one["layout"].clone()).ok());
            (one.map_or(0, |one| one["rev"].as_u64().unwrap_or(0)), layout)
        })
    }

    /// Shows the layout of the project looked at, if that is another one than before.
    pub fn sync_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.layout_folder(cx).filter(|folder| *folder != self.followed.folder) else { return };
        let Some((rev, layout)) = self.known_layout(&folder, cx) else { return };
        let is_first = self.followed.folder.is_empty();
        self.followed = Followed { folder, rev, layout: layout.clone() };
        // Several chats, maybe of several projects: they stay as they are.
        if self.is_split() {
            return;
        }
        self.closed.clear();
        self.put_away = None;
        self.tabs_picked.clear();
        let first = self.tab_first.take();
        match layout.filter(|layout| !layout.is_empty()) {
            Some(mut layout) => {
                // A window that was opened for one tab.
                first.into_iter().for_each(|at| layout.show_tab(at));
                self.take_layout(layout, window, cx);
            }
            // A project that nobody arranged looks like the last one, without what belongs to that.
            None if !is_first => {
                let mut kept = self.blocks.kept(self.active);
                kept.only_tab_of("chat:0");
                for id in kept.blocks() {
                    if matches!(Block::parse(&id), Some(Block::Shell(_) | Block::View(_) | Block::Page(_))) {
                        kept.remove(&id);
                    }
                }
                self.take_layout(kept, window, cx);
            }
            // What was here at the last start may be of another project: its pages are not of this one.
            None => {
                let mut kept = self.blocks.kept(self.active);
                let pages = kept.blocks().into_iter().filter(|id| matches!(Block::parse(id), Some(Block::Page(_))));
                let pages: Vec<_> = pages.collect();
                if !pages.is_empty() {
                    pages.iter().for_each(|id| kept.remove(id));
                    kept.leave_empty();
                    self.take_layout(kept, window, cx);
                }
            }
        }
    }

    pub fn looks_at_layout_of(&self, folder: &str) -> bool {
        self.followed.folder == folder
    }

    /// What is looked at is the layout of the open project, and not yet that of the one before.
    pub fn has_its_layout(&self, cx: &gpui::App) -> bool {
        let folder = self.layout_folder(cx);
        let is_known = folder.as_ref().is_some_and(|folder| self.known_layout(folder, cx).is_some());
        !is_known || folder.as_ref() == Some(&self.followed.folder)
    }

    /// The bridge told all layouts, as it does for whoever is new.
    pub fn layouts_listed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.followed = Followed::default();
        self.sync_layout(window, cx);
    }

    /// The layout of a project changed: here, on another device, or by an agent.
    pub fn layout_said(&mut self, frame: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let rev = frame["rev"].as_u64().unwrap_or(0);
        // An older one comes back while newer changes of ours are on the way.
        if frame["folder"] != *self.followed.folder || rev < self.followed.rev {
            return;
        }
        let Ok(mut layout) = serde_json::from_value::<Layout>(frame["layout"].clone()) else { return };
        self.followed.rev = rev;
        // Another window or device may look at another tab. Only what is meant for the user
        // to see brings all of them there.
        if frame["looks"] != true {
            layout = layout.followed_from(&self.blocks.kept(self.active));
        }
        if self.followed.layout.as_ref() == Some(&layout) {
            return;
        }
        self.followed.layout = Some(layout.clone());
        if !self.is_split() {
            self.take_layout(layout, window, cx);
            self.show_wanted_block(window, cx);
            self.block_wanted = None;
        }
    }

    fn take_layout(&mut self, layout: Layout, window: &mut Window, cx: &mut Context<Self>) {
        self.blocks.bring_back(layout, self.active);
        Prefs::change(cx, |prefs| prefs.blocks = Some(self.blocks.kept(self.active)));
        self.tools_shown(window, cx);
        cx.notify();
    }

    /// Keeps what a person changed: with the bridge, and here for the next start.
    pub fn save_layout(&mut self, kept: Layout, cx: &mut Context<Self>) {
        if cx.global::<Prefs>().blocks.as_ref() != Some(&kept) {
            Prefs::change(cx, |prefs| prefs.blocks = Some(kept.clone()));
        }
        let followed = &mut self.followed;
        if followed.folder.is_empty() || followed.layout.as_ref() == Some(&kept) {
            return;
        }
        let set = json!({"type": "layout_set", "folder": followed.folder, "rev": followed.rev, "layout": kept});
        followed.rev += 1;
        followed.layout = Some(kept);
        self.request_home(set);
    }

    // --- tabs ---

    pub fn tab_name(&self, at: usize, cx: &gpui::App) -> String {
        self.tab_says(at, cx).0
    }

    /// What a tab is called, by the user or else by what is in it, and the icon of that.
    fn tab_says(&self, at: usize, cx: &gpui::App) -> (String, &'static str) {
        let Some(tab) = self.blocks.layout.tabs().get(at) else { return (String::new(), "panel") };
        let blocks = tab.blocks();
        // The chat first, then what runs, and the tools last, which every project has.
        let first = blocks.iter().min_by_key(|id| match Block::parse(id) {
            Some(Block::Chat(_)) => 0,
            Some(Block::Shell(_) | Block::Page(_) | Block::View(_)) => 1,
            _ => 2,
        });
        let (name, icon) = first.map_or_else(|| ("New tab".into(), "plus"), |id| self.name_of(id, cx));
        let name = match () {
            () if !tab.name.is_empty() => tab.name.clone(),
            () if name.trim().is_empty() => "Chat".into(),
            () if blocks.len() > 1 && icon != "chat" => format!("{name} +{}", blocks.len() - 1),
            () => name,
        };
        (name, icon)
    }

    /// Whether anything in a tab works, or waits for the user.
    fn tab_stands(&self, at: usize, cx: &gpui::App) -> Option<&'static str> {
        let home = self.columns.iter().find(|column| column.id == self.home)?;
        let board = &home.transcript.read(cx).replica.board;
        let blocks = self.blocks.layout.tabs().get(at)?.blocks();
        let states = blocks.iter().filter_map(|id| {
            let id = id.split_once(':').filter(|(kind, _)| *kind != "chat").map(|(_, id)| id)?;
            board.by_id(id).map(|card| &*card.state)
        });
        let states: Vec<_> = states.collect();
        ["waiting", "failed", "working"].into_iter().find(|state| states.contains(state))
    }

    /// Takes a tab that was emptied away, unless the user wants it to stay.
    pub fn leave_empty(&mut self, cx: &gpui::App) {
        if !cx.global::<Prefs>().keeps_tabs {
            self.blocks.layout.leave_empty();
        }
    }

    /// Which tabs something is done to: those that were picked, if this is one of them.
    fn picked(&self, at: usize) -> Vec<usize> {
        match self.tabs_picked.contains(&at) {
            true => self.tabs_picked.iter().copied().filter(|at| *at < self.blocks.layout.tabs().len()).collect(),
            false => vec![at],
        }
    }

    fn close_tabs(&mut self, which: &[usize], window: &mut Window, cx: &mut Context<Self>) {
        if let [one] = which {
            return self.close_tab_at(*one, window, cx);
        }
        let before = self.blocks.kept(self.active);
        self.blocks.layout.close_tabs(which);
        self.keep_chat();
        self.tab_shown(window, cx);
        self.remember_closed(before, None, cx);
        self.show_toast_undo(format!("Closed {} tabs", which.len()), cx);
    }

    /// The chat is always somewhere.
    fn keep_chat(&mut self) {
        let chat = Block::Chat(self.active).id();
        if !self.blocks.layout.has(&chat) {
            self.blocks.layout.place(&chat, &Spot::Edge(Side::Left));
        }
    }

    /// What can be done to a tab, or to all that were picked.
    pub fn render_tab_menu(&self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (at, place) = self.tab_menu?;
        let which = self.picked(at);
        let count = which.len();
        let tabs = self.blocks.layout.tabs().len();
        let mut items: Vec<(String, TabDo)> = Vec::new();
        if count == 1 {
            items.push(("Rename…".into(), TabDo::Rename));
            items.push(("Open in a window of its own".into(), TabDo::Window));
            items.push(("Save to use again…".into(), TabDo::Save));
            let here = self.layout_folder(cx);
            let replica = &self.transcript.read(cx).replica;
            let mut folders: Vec<_> = Vec::new();
            for folder in replica.sessions.iter().filter_map(|row| row.cwd.clone()) {
                let folder = folder.trim_end_matches('/').to_owned();
                let is_project = !folder.is_empty() && !tive_core::replica::Replica::is_scratch(&folder);
                if is_project && Some(&folder) != here.as_ref() && !folders.contains(&folder) {
                    folders.push(folder);
                }
            }
            let name = |folder: &String| folder.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
            items.extend(folders.into_iter().take(5).map(|to| (format!("Move to {}", name(&to)), TabDo::To(to))));
        } else {
            items.push((format!("Put {count} tabs together"), TabDo::Join));
        }
        if tabs > 1 {
            items.push((if count == 1 { "Close".into() } else { format!("Close {count} tabs") }, TabDo::Close));
        }
        if tabs > count {
            items.push(("Close all others".into(), TabDo::Others));
        }
        let width = 230.;
        let size = window.viewport_size();
        let left = f32::from(place.x).min(f32::from(size.width) - width - 8.).max(8.);
        let menu = div()
            .absolute()
            .left(px(left))
            .top(px(f32::from(place.y)))
            .w(px(width))
            .p_1()
            .occlude()
            .glass(crate::glass::Glass::Menu, 12., &theme)
            .text_size(ui::words(13.))
            .text_color(theme.text)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.tab_menu = None;
                cx.notify();
            }));
        let items = items.into_iter().enumerate().map(|(ix, (label, does))| {
            div()
                .id(("tab-menu", ix))
                .when(ix == 0, |d| d.track_focus(&self.menu_focus))
                .reachable(&theme)
                .aria_label(tr(label.clone()))
                .px(px(9.))
                .h(ui::row(30.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .cursor_pointer()
                .hover(move |s| s.bg(theme.active))
                .child(div().min_w_0().truncate().child(tr(label)))
                .on_click(cx.listener(move |this, _, window, cx| this.do_to_tab(at, &does, window, cx)))
        });
        Some(crate::motion::opens(("tab-menu-in", at), menu.children(items)))
    }

    /// The same by keyboard, for the tab that is looked at.
    pub fn show_tab_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.iter().for_each(|composer| composer.blur());
        let at = gpui::point(px(self.page_at.0 + 16.), px(self.page_at.1 + BAR));
        self.tab_menu = Some((self.blocks.layout.active(), at));
        window.focus(&self.menu_focus, cx);
        cx.notify();
    }

    fn do_to_tab(&mut self, at: usize, does: &TabDo, window: &mut Window, cx: &mut Context<Self>) {
        let which = self.picked(at);
        self.tab_menu = None;
        self.tabs_picked.clear();
        match does {
            TabDo::Rename => self.show_palette(Kind::RenameTab(at), window, cx),
            TabDo::Save => {
                self.show_tab(at, window, cx);
                self.show_palette(Kind::SaveTab, window, cx);
            }
            TabDo::Window => {
                let sid = self.transcript.read(cx).replica.open.clone();
                crate::open_window_at(sid, self.computer.clone(), at, cx);
            }
            TabDo::To(folder) => {
                let from = self.followed.folder.clone();
                self.request_home(json!({"type": "tab_to", "folder": from, "at": at, "to": folder}));
            }
            TabDo::Join => {
                self.blocks.layout.join_tabs(&which);
                self.tab_shown(window, cx);
            }
            TabDo::Close => self.close_tabs(&which, window, cx),
            TabDo::Others => {
                let others: Vec<_> =
                    (0..self.blocks.layout.tabs().len()).filter(|other| !which.contains(other)).collect();
                self.close_tabs(&others, window, cx);
            }
        }
        cx.notify();
    }

    pub fn show_tab(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.blocks.layout.show_tab(at);
        self.tab_shown(window, cx);
    }

    fn tab_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Chat;
        self.keep_layout(cx);
        self.tools_shown(window, cx);
        self.focus_main(window, cx);
        cx.notify();
    }

    fn add_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // An empty one is what was asked for.
        if !self.blocks.layout.tab().is_empty() {
            self.blocks.layout.add_tab("");
        }
        self.tab_shown(window, cx);
    }

    fn close_tab_at(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.blocks.kept(self.active);
        let name = self.tab_name(at, cx);
        let was_empty = before.tabs().get(at).is_some_and(|tab| tab.is_empty());
        if !self.blocks.layout.close_tab(at) {
            return;
        }
        self.keep_chat();
        self.tab_shown(window, cx);
        if !was_empty {
            self.remember_closed(before, None, cx);
            self.show_toast_undo(format!("Closed the tab {name}"), cx);
        }
    }

    pub fn rename_tab(&mut self, at: usize, name: &str, cx: &mut Context<Self>) {
        self.blocks.layout.name_tab(at, name);
        self.keep_layout(cx);
        cx.notify();
    }

    pub fn render_tabs(&self, beside_buttons: f32, theme: Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let layout = &self.blocks.layout;
        let side = cx.global::<Prefs>().tabs_at.clone();
        let is_column = matches!(&*side, "left" | "right");
        let tabs = (0..layout.tabs().len()).map(|at| {
            let (title, icon) = self.tab_says(at, cx);
            let card = self.tab_card(at, cx);
            let mark = match self.tab_stands(at, cx) {
                Some("working") => Some(ui::working(("tab-works", at), &theme).into_any_element()),
                Some("waiting") => Some(ui::dot(theme.working).into_any_element()),
                Some(_) => Some(ui::dot(theme.removed).into_any_element()),
                None => None,
            };
            let is_picked = self.tabs_picked.contains(&at);
            let close = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                this.close_tab_at(at, window, cx);
            });
            let held = HeldTab { at, title: title.clone() };
            ui::project_tab(("tab-of-project", at), (icon, title), at == layout.active(), mark, close, &theme)
                .when(is_column, |d| d.w_full().max_w_full())
                .tooltip(card)
                .when(is_picked, |d| d.border_1().border_color(theme.accent.opacity(0.7)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                        this.tab_menu = Some((at, event.position));
                        cx.notify();
                    }),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_drag(held, |held, _, _, cx| cx.new(|_| held.clone()))
                .drag_over::<HeldTab>(move |s, _, _, _| s.bg(theme.hover))
                .drag_over::<Held>(move |s, _, _, _| s.bg(theme.accent.opacity(0.2)))
                .on_drop(cx.listener(move |this, held: &HeldTab, window, cx| {
                    this.blocks.layout.move_tab(held.at, at);
                    this.tab_shown(window, cx);
                }))
                .on_drop(cx.listener(move |this, held: &Held, window, cx| {
                    if this.blocks.layout.move_block_to_tab(&held.id, at) {
                        this.choose_block(&held.id, window, cx);
                        this.tools_shown(window, cx);
                    }
                }))
                .on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    // As in a list: with the command key several are picked.
                    if event.modifiers().secondary(cx) {
                        if this.tabs_picked.is_empty() {
                            this.tabs_picked.insert(this.blocks.layout.active());
                        }
                        if !this.tabs_picked.remove(&at) {
                            this.tabs_picked.insert(at);
                        }
                        return cx.notify();
                    }
                    this.tabs_picked.clear();
                    if event.click_count() == 2 {
                        return this.show_palette(Kind::RenameTab(at), window, cx);
                    }
                    this.show_tab(at, window, cx);
                }))
        });
        let tabs: Vec<_> = tabs.collect();
        div()
            .size_full()
            .flex()
            .gap(px(2.))
            .text_size(ui::words(12.5))
            .border_color(theme.hairline)
            .map(|d| match is_column {
                // Below the buttons of the window, if those are here.
                true => d.flex_col().px(px(6.)).pt(px(if beside_buttons > 0. { 46. } else { 6. })),
                false => d.items_center().pl(px(6. + beside_buttons)).pr(px(6.)),
            })
            .map(|d| match &*side {
                "bottom" => d.border_t_1(),
                "left" => d.border_r_1(),
                "right" => d.border_l_1(),
                _ => d.border_b_1(),
            })
            .on_mouse_down(MouseButton::Left, crate::sidebar::drag_window)
            .child(
                div()
                    .relative()
                    .min_w_0()
                    .flex()
                    .gap(px(2.))
                    .when(is_column, |d| d.flex_col())
                    .child(ui::gliding("project-tabs", crate::glass::Glass::Row, 7., &theme))
                    .children(tabs),
            )
            .child(
                ui::icon_button("add-tab", "plus", &theme)
                    .size(px(24.))
                    .hint(crate::sidebar::tip("project-tab", cx))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, window, cx| this.add_tab(window, cx))),
            )
            .into_any_element()
    }

    /// What a tab offers while nothing is in it.
    pub fn render_empty_tab(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let kinds: [(&str, &str, Option<Tool>); 6] = [
            ("Terminal", "terminal", None),
            ("Files", "folder", Some(Tool::Files)),
            ("Browser", "globe", Some(Tool::Browser)),
            ("Changes", "changes", Some(Tool::Changes)),
            ("The chat", "chat", None),
            ("Another block…", "plus", None),
        ];
        let rows = kinds.into_iter().enumerate().map(|(ix, (name, icon, tool))| {
            div()
                .id(("start", ix))
                .w(px(220.))
                .h(ui::row(34.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(9.))
                .cursor_pointer()
                .text_color(theme.muted)
                .hover(move |s| s.bg(theme.hover).text_color(theme.text))
                .child(ui::icon(icon, &theme).size(px(15.)))
                .child(name)
                .on_click(cx.listener(move |this, _, window, cx| match tool {
                    Some(tool) => {
                        // From wherever it was.
                        this.blocks.layout.place(&Block::Tool(tool).id(), &Spot::Edge(Side::Left));
                        this.choose_block(&Block::Tool(tool).id(), window, cx);
                    }
                    None if icon == "plus" => this.offer_blocks(None, window, cx),
                    None if icon == "terminal" => this.new_shell(None, Some(Side::Right), cx),
                    None => {
                        let chat = Block::Chat(this.active).id();
                        this.blocks.layout.place(&chat, &Spot::Edge(Side::Left));
                        this.tab_shown(window, cx);
                    }
                }))
        });
        let list = div().flex().flex_col().gap(px(2.)).children(rows);
        let list = list.with_animation("empty-tab", motion::fade(), |d, t| d.opacity(t));
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(ui::words(13.))
            .child(list)
            .into_any_element()
    }

    // --- closing, and back ---

    /// So long the bridge keeps what was closed.
    pub fn undo_time(&self, cx: &gpui::App) -> Duration {
        Duration::from_secs(self.transcript.read(cx).replica.undo_for.unwrap_or(60))
    }

    pub fn remember_closed(&mut self, before: Layout, shell: Option<String>, cx: &gpui::App) {
        let mut after = before.clone();
        match &shell {
            Some(shell) => {
                after.remove(&Block::Shell(shell.clone()).id());
                if !cx.global::<Prefs>().keeps_tabs {
                    after.leave_empty();
                }
            }
            None => after = self.blocks.kept(self.active),
        }
        self.closed.push(Closed { at: Instant::now(), before, after, shell, page: None });
        if self.closed.len() > MOST_UNDO {
            self.closed.remove(0);
        }
    }

    pub fn remember_page(&mut self, before: Layout, page: String, cx: &gpui::App) {
        self.remember_closed(before, None, cx);
        if let Some(closed) = self.closed.last_mut() {
            closed.page = Some(page);
        }
    }

    /// Remembers which chat and which tab is looked at, for the way back.
    pub fn note_place(&mut self, cx: &Context<Self>) {
        if self.page == Page::Chat
            && let Some(sid) = self.transcript.read(cx).replica.open.clone()
        {
            self.trail.note((sid, self.blocks.layout.active()));
        }
    }

    fn go_along(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Chat {
            self.page = Page::Chat;
            return self.focus_main(window, cx);
        }
        let replica = &self.transcript.read(cx).replica;
        let place = self.trail.go(forward, |(sid, _)| replica.sessions.iter().any(|row| row.sid == *sid)).cloned();
        let Some((sid, tab)) = place else {
            let end = if forward { "There is nothing ahead" } else { "There is nothing before this" };
            return self.show_toast(end.into(), cx);
        };
        if replica.open.as_ref() != Some(&sid) {
            self.open(&sid, window, cx);
        }
        if tab != self.blocks.layout.active() && tab < self.blocks.layout.tabs().len() {
            self.show_tab(tab, window, cx);
        }
        cx.notify();
    }

    /// Brings back what was closed last, or one terminal, to where it was.
    pub fn undo_close(&mut self, shell: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let time = self.undo_time(cx);
        self.closed.retain(|closed| (closed.shell.is_none() && closed.page.is_none()) || closed.at.elapsed() < time);
        let at = match shell {
            Some(shell) => self.closed.iter().rposition(|closed| closed.shell.as_deref() == Some(shell)),
            None => self.closed.len().checked_sub(1),
        };
        let Some(closed) = at.map(|at| self.closed.remove(at)) else {
            return match shell {
                Some(shell) => self.request(json!({"type": "terminal_reopen", "terminal": shell}), cx),
                None => self.show_toast("Nothing was closed here lately".into(), cx),
            };
        };
        if let Some(shell) = &closed.shell {
            self.request(json!({"type": "terminal_reopen", "terminal": shell}), cx);
        }
        if let Some(page) = &closed.page {
            self.reopen_page(page);
        }
        for id in closed.before.blocks() {
            if let Some(Block::View(view)) = Block::parse(&id).filter(|_| !closed.after.has(&id)) {
                self.request(json!({"type": "view_reopen", "view": view}), cx);
            }
        }
        self.page = Page::Chat;
        // Only what is missing, if it was arranged differently since.
        if self.blocks.kept(self.active) == closed.after {
            self.blocks.bring_back(closed.before, self.active);
        } else {
            let here = self.blocks.layout.blocks();
            for id in closed.before.blocks().into_iter().filter(|id| id != "chat:0" && !here.contains(id)) {
                self.blocks.layout.place(&id, &Spot::Edge(Side::Right));
            }
        }
        self.keep_layout(cx);
        self.tools_shown(window, cx);
        cx.notify();
    }

    // --- by key and by name ---

    /// The block that has the keyboard.
    pub fn block_in_use(&self, window: &Window, cx: &Context<Self>) -> String {
        if let Some(shell) = self.shell_in_use(window, cx) {
            return Block::Shell(shell).id();
        }
        if let Some(page) = self.page_in_use(window, cx) {
            return Block::Page(page).id();
        }
        let in_tool = |tool| self.shows_tool(tool);
        let block = match () {
            () if in_tool(Tool::Files) && self.files.as_ref().is_some_and(|files| files.is_typing(window, cx)) => {
                Block::Tool(Tool::Files)
            }
            () => match self.typed_view(window, cx) {
                Some(view) => Block::View(view),
                None => Block::Chat(self.active),
            },
        };
        let id = block.id();
        // The chat may be in another tab.
        let here = self.blocks.layout.tab().blocks();
        if here.contains(&id) { id } else { here.first().cloned().unwrap_or(id) }
    }

    pub fn go_to_block(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_block(id, window, cx);
        match Block::parse(id) {
            Some(Block::Shell(_) | Block::Page(_) | Block::Tool(Tool::Terminal | Tool::Browser)) => {}
            _ => self.focus_main(window, cx),
        }
    }

    /// The mouse moved: the block it is over now is typed in, if the user wants that.
    pub fn follow_mouse(&mut self, at: gpui::Point<gpui::Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let is_busy =
            self.palette.is_some() || self.icon_panel.is_some() || self.find.is_some() || self.voice.is_some();
        if !cx.global::<Prefs>().focus_follows || self.page != Page::Chat || is_busy || !window.is_window_active() {
            return;
        }
        let (x, y) = self.on_page(at);
        // What floats is drawn last, and lies above the others.
        let (placed, _) = self.blocks.layout.places(self.blocks.room());
        let over = placed.iter().rev().find(|stack| stack.bounds.has(x, y)).map(|stack| stack.shown().to_owned());
        if std::mem::replace(&mut self.pointed, over.clone()) == over {
            return;
        }
        if let Some(id) = over.filter(|id| *id != self.block_in_use(window, cx)) {
            self.go_to_block(&id, window, cx);
        }
    }

    /// To the block beside this one. False if there is none.
    pub fn go_beside(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let from = self.block_in_use(window, cx);
        let next = self.blocks.layout.next_to(&from, side, self.blocks.room());
        next.inspect(|id| self.go_to_block(id, window, cx)).is_some()
    }

    pub fn act_on_block(&mut self, action: BlockAction, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.block_in_use(window, cx);
        self.act_on(id, action, window, cx);
    }

    /// The same for one that need not have the keyboard.
    /// Moves a block to what another window of this project looks at. Without one, it gets a tab
    /// of its own, and a window that looks at that.
    fn to_window(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (folder, here) = (self.followed.folder.clone(), window.window_handle());
        let is_alone = self.blocks.layout.blocks().len() < 2;
        if folder.is_empty() || is_alone {
            return self.show_toast("There is nothing else in this window".into(), cx);
        }
        let others = cx.windows().into_iter().filter(|other| *other != here);
        let others: Vec<_> = others.filter_map(|other| other.downcast::<Self>()).collect();
        let other = others.into_iter().find_map(|other| {
            let looks_at = other.read_with(cx, |other, _| {
                let is_same = other.followed.folder == folder && other.computer == self.computer && !other.is_split();
                is_same.then(|| other.blocks.layout.tab().blocks())
            });
            Some((other, looks_at.ok()??))
        });
        let beside = other.as_ref().and_then(|(_, blocks)| blocks.iter().find(|one| *one != id).cloned());
        let Some(at) = self.blocks.layout.send_away(id, beside.as_deref()) else { return };
        self.keep_layout(cx);
        match other {
            Some((other, _)) => {
                let block = id.to_owned();
                other
                    .update(cx, |other, window, cx| {
                        other.block_wanted = Some(block);
                        cx.notify();
                        window.activate_window();
                    })
                    .ok();
            }
            None => {
                let sid = self.transcript.read(cx).replica.open.clone();
                crate::open_window_at(sid, self.computer.clone(), at, cx);
            }
        }
        self.tools_shown(window, cx);
        cx.notify();
    }

    /// One that comes from another window is shown as soon as the bridge says where it is now.
    fn show_wanted_block(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.block_wanted.as_ref().and_then(|id| self.blocks.layout.tab_of(id)) else { return };
        if at != self.blocks.layout.active() {
            self.show_tab(at, window, cx);
        }
    }

    pub fn act_on(&mut self, id: String, action: BlockAction, window: &mut Window, cx: &mut Context<Self>) {
        use BlockAction as Do;
        self.page = Page::Chat;
        let room = self.blocks.room();
        let layout = &mut self.blocks.layout;
        match action {
            Do::AddTab => return self.add_tab(window, cx),
            Do::CloseTab => return self.close_tab_at(self.blocks.layout.active(), window, cx),
            Do::NextTab | Do::PreviousTab => {
                let (at, count) = (layout.active(), layout.tabs().len());
                let next = if action == Do::NextTab { at + 1 } else { at + count - 1 } % count;
                return self.show_tab(next, window, cx);
            }
            Do::ToNewTab => {
                if layout.tab().blocks().len() < 2 {
                    return self.show_toast("It has this tab for itself".into(), cx);
                }
                layout.add_tab("");
                layout.place(&id, &Spot::Edge(Side::Left));
            }
            Do::WentBack | Do::WentForward => return self.go_along(action == Do::WentForward, window, cx),
            Do::UndoClose => return self.undo_close(None, window, cx),
            Do::Fill => layout.toggle_zoom(&id),
            Do::Float => return self.toggle_float(&id, cx),
            Do::Even => layout.even(),
            Do::Only => {
                let before = self.blocks.kept(self.active);
                self.blocks.layout.only(&id);
                self.remember_closed(before, None, cx);
            }
            Do::Back => layout.lower(&id),
            Do::Front => layout.choose(&id),
            Do::Small => match layout.layer_of(&id) {
                Some(layer) => layout.set_small(layer, true),
                None => return self.show_toast("Only what floats can be made small".into(), cx),
            },
            Do::AllSmall => layout.all_small(),
            Do::MoveLeft | Do::MoveRight | Do::MoveUp | Do::MoveDown => {
                let side = match action {
                    Do::MoveLeft => Side::Left,
                    Do::MoveRight => Side::Right,
                    Do::MoveUp => Side::Top,
                    _ => Side::Bottom,
                };
                layout.move_towards(&id, side, room);
            }
            Do::ToNextTab | Do::ToPreviousTab => {
                let (at, count) = (layout.active(), layout.tabs().len());
                if count < 2 {
                    return self.act_on(id, Do::ToNewTab, window, cx);
                }
                let next = if action == Do::ToNextTab { at + 1 } else { at + count - 1 } % count;
                // The tab it leaves may go, and then the others move up.
                let goal = layout.tabs()[next].blocks();
                layout.move_block_to_tab(&id, next);
                if let Some(tab) = goal.first().and_then(|one| layout.tab_of(one)) {
                    layout.show_tab(tab);
                }
            }
            Do::ToWindow => return self.to_window(&id, window, cx),
            Do::FloatNew => return self.new_floating_shell(cx),
            Do::Wider | Do::Narrower => {
                return self.resize_block(if action == Do::Wider { 0.05 } else { -0.05 }, window, cx);
            }
            Do::SwapLeft | Do::SwapRight | Do::SwapUp | Do::SwapDown => {
                let side = match action {
                    Do::SwapLeft => Side::Left,
                    Do::SwapRight => Side::Right,
                    Do::SwapUp => Side::Top,
                    _ => Side::Bottom,
                };
                let Some(other) = layout.next_to(&id, side, room) else { return };
                layout.swap(&id, &other);
            }
            Do::GoUp | Do::GoDown => {
                let side = if action == Do::GoUp { Side::Top } else { Side::Bottom };
                self.go_beside(side, window, cx);
                return;
            }
            Do::KeepInSight => return self.keep_in_sight(&id, cx),
            Do::ShellBeside => {
                return self.new_shell(Some(id), Some(Side::Right), cx);
            }
        }
        self.keep_layout(cx);
        self.tools_shown(window, cx);
        cx.notify();
    }

    /// The block in use gets so much more of the room it shares.
    pub fn resize_block(&mut self, by: f32, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.block_in_use(window, cx);
        let room = self.blocks.room();
        let layout = &mut self.blocks.layout;
        let at = layout.places(room).0.into_iter().find(|one| one.blocks.contains(&id)).map(|one| one.bounds);
        let Some(at) = at else { return };
        let part = if at.w < room.w - 2. { at.w / room.w } else { at.h / room.h };
        layout.give(&id, part + by);
        self.keep_layout(cx);
        self.tools_shown(window, cx);
        cx.notify();
    }

    /// Where the tabs of the project are in this frame, and what is left for the blocks.
    pub fn bar(&self, page: Rect, prefs: &Prefs) -> (Option<Rect>, Rect) {
        if self.page != Page::Chat || self.blocks.layout.tabs().len() < 2 {
            return (None, page);
        }
        let Rect { x, y, w, h } = page;
        let (bar, rest) = match &*prefs.tabs_at {
            "bottom" => (Rect::new(x, y + h - BAR, w, BAR), Rect::new(x, y, w, h - BAR)),
            "left" => (Rect::new(x, y, COLUMN, h), Rect::new(x + COLUMN, y, w - COLUMN, h)),
            "right" => (Rect::new(x + w - COLUMN, y, COLUMN, h), Rect::new(x, y, w - COLUMN, h)),
            _ => (Rect::new(x, y, w, BAR), Rect::new(x, y + BAR, w, h - BAR)),
        };
        match (prefs.tabs_hide, self.peeks == Some(Peek::Tabs)) {
            (false, _) => (Some(bar), rest),
            // Over the blocks, which stay as they are.
            (true, true) => (Some(bar), page),
            (true, false) => (None, page),
        }
    }

    /// The mouse went to an edge behind which something hides, or away from what came.
    pub fn mind_edges(&mut self, at: gpui::Point<gpui::Pixels>, window: &Window, cx: &mut Context<Self>) {
        let prefs = cx.global::<Prefs>();
        let size = window.viewport_size();
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let from_list = if prefs.sidebar_right { w - x } else { x };
        let from_tabs = match &*prefs.tabs_at {
            "bottom" => h - y,
            "left" => x - self.page_at.0,
            "right" => w - x,
            _ => y,
        };
        let deep = if matches!(&*prefs.tabs_at, "left" | "right") { COLUMN } else { BAR };
        let hides_list = prefs.sidebar_hidden && prefs.sidebar_peeks && !self.has_list_block();
        let hides_tabs = prefs.tabs_hide && self.blocks.layout.tabs().len() > 1;
        let now = match self.peeks {
            _ if self.page != Page::Chat => None,
            Some(Peek::List) if hides_list && from_list < prefs.sidebar_width + 24. => Some(Peek::List),
            Some(Peek::Tabs) if hides_tabs && from_tabs < deep + 24. => Some(Peek::Tabs),
            _ if hides_list && from_list < NEAR => Some(Peek::List),
            // The page begins a little inside of the window.
            _ if hides_tabs && (0. ..NEAR + 8.).contains(&from_tabs) => Some(Peek::Tabs),
            _ => None,
        };
        if std::mem::replace(&mut self.peeks, now) != now {
            cx.notify();
        }
    }

    /// The list of chats has a place among the blocks of this tab.
    pub fn has_list_block(&self) -> bool {
        self.blocks.layout.tab().has(&Block::List.id())
    }

    pub fn toggle_list_block(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Chat;
        let id = Block::List.id();
        if self.has_list_block() {
            self.blocks.layout.remove(&id);
            self.leave_empty(cx);
        } else {
            let side = if cx.global::<Prefs>().sidebar_right { Side::Right } else { Side::Left };
            self.blocks.layout.place(&id, &Spot::Edge(side));
            let share = cx.global::<Prefs>().sidebar_width / self.blocks.room().w.max(1.);
            self.blocks.layout.give(&id, share.clamp(0.1, 0.5));
        }
        self.keep_layout(cx);
        self.tools_shown(window, cx);
        cx.notify();
    }
}
