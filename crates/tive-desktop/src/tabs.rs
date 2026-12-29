//! The tabs of a project and what one does to its blocks besides dragging them:
//! by key, by name, and back again. The layout itself belongs to the bridge, one
//! for each project; this follows it and tells it what a person changed.

use std::time::{Duration, Instant};

use gpui::{AnimationExt as _, Context, MouseButton, Render, Window, div, prelude::*, px};
use serde_json::{Value, json};
use tive_core::layout::{Layout, Side, Spot};

use crate::blocks::Block;
use crate::keys::BlockAction;
use crate::motion;
use crate::palette::Kind;
use crate::panel::{Held, Tool};
use crate::prefs::Prefs;
use crate::theme::Theme;
use crate::ui;
use crate::workspace::{Page, Workspace};

/// The strip with the tabs, which is only there when there are several.
pub const BAR: f32 = 38.;
/// So long the bridge keeps a terminal that was closed.
pub const UNDO: Duration = Duration::from_secs(60);
const MOST_UNDO: usize = 20;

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

/// A tab that is held.
#[derive(Clone)]
pub struct HeldTab {
    at: usize,
    title: String,
}

impl Render for HeldTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.title.clone();
        cx.new(|_| Held { id: String::new(), title, icon: "panel" })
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
        match layout.filter(|layout| !layout.is_empty()) {
            Some(layout) => self.take_layout(layout, window, cx),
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
        let Ok(layout) = serde_json::from_value::<Layout>(frame["layout"].clone()) else { return };
        self.followed.rev = rev;
        if self.followed.layout.as_ref() == Some(&layout) {
            return;
        }
        self.followed.layout = Some(layout.clone());
        if !self.is_split() {
            self.take_layout(layout, window, cx);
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
        let Some(tab) = self.blocks.layout.tabs().get(at) else { return String::new() };
        if !tab.name.is_empty() {
            return tab.name.clone();
        }
        let blocks = tab.blocks();
        let is_chat = |id: &&String| matches!(Block::parse(id), Some(Block::Chat(_)));
        match blocks.iter().find(is_chat).or(blocks.first()) {
            Some(id) if is_chat(&id) => "Chat".into(),
            Some(id) => self.name_of(id, cx).0,
            None => "New tab".into(),
        }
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
        // The chat is always somewhere.
        let chat = Block::Chat(self.active).id();
        if !self.blocks.layout.has(&chat) {
            self.blocks.layout.place(&chat, &Spot::Edge(Side::Left));
        }
        self.tab_shown(window, cx);
        if !was_empty {
            self.remember_closed(before, None);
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
        let tabs = (0..layout.tabs().len()).map(|at| {
            let title = self.tab_name(at, cx);
            let close = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                this.close_tab_at(at, window, cx);
            });
            let held = HeldTab { at, title: title.clone() };
            ui::open_tab(("tab-of-project", at), title, at == layout.active(), "Close this tab", close, &theme)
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
                    if event.click_count() == 2 {
                        return this.show_palette(Kind::RenameTab(at), window, cx);
                    }
                    this.show_tab(at, window, cx);
                }))
        });
        let tabs: Vec<_> = tabs.collect();
        div()
            .size_full()
            .pl(px(6. + beside_buttons))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(2.))
            .text_size(px(12.5))
            .border_b_1()
            .border_color(theme.hairline)
            .on_mouse_down(MouseButton::Left, crate::sidebar::drag_window)
            .children(tabs)
            .child(
                ui::icon_button("add-tab", "plus", &theme)
                    .size(px(24.))
                    .tooltip(ui::tip_of(crate::sidebar::tip("project-tab", cx)))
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
            ("Plugins", "puzzle", Some(Tool::Plugins)),
            ("The chat", "chat", None),
        ];
        let rows = kinds.into_iter().enumerate().map(|(ix, (name, icon, tool))| {
            div()
                .id(("start", ix))
                .w(px(220.))
                .h(px(34.))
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
        div().size_full().flex().items_center().justify_center().text_size(px(13.)).child(list).into_any_element()
    }

    // --- closing, and back ---

    pub fn remember_closed(&mut self, before: Layout, shell: Option<String>) {
        let mut after = before.clone();
        match &shell {
            Some(shell) => {
                after.remove(&Block::Shell(shell.clone()).id());
                after.leave_empty();
            }
            None => after = self.blocks.kept(self.active),
        }
        self.closed.push(Closed { at: Instant::now(), before, after, shell, page: None });
        if self.closed.len() > MOST_UNDO {
            self.closed.remove(0);
        }
    }

    pub fn remember_page(&mut self, before: Layout, page: String) {
        self.remember_closed(before, None);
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
        self.closed.retain(|closed| (closed.shell.is_none() && closed.page.is_none()) || closed.at.elapsed() < UNDO);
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
            self.reopen_page(page, cx);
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
    fn block_in_use(&self, window: &Window, cx: &Context<Self>) -> String {
        if let Some(shell) = self.shell_in_use(window, cx) {
            return Block::Shell(shell).id();
        }
        if let Some(page) = self.page_in_use(window, cx) {
            return Block::Page(page).id();
        }
        let in_tool = |tool| self.shows_tool(tool);
        let block = match () {
            () if self.has_terminal_focus(window, cx) => Block::Tool(Tool::Terminal),
            () if self.is_in_browser(window, cx) => Block::Tool(Tool::Browser),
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
            Some(Block::Shell(_) | Block::Page(_) | Block::Tool(Tool::Terminal)) => {}
            Some(Block::Tool(Tool::Browser)) => self.focus_address(window, cx),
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
        use BlockAction as Do;
        self.page = Page::Chat;
        let id = self.block_in_use(window, cx);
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
                self.remember_closed(before, None);
            }
            Do::Back => layout.lower(&id),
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
            Do::ShellBeside => {
                // The one of the tool gets a place of its own, or a new one does.
                let Some(shell) = self.shown_in_tool(cx) else {
                    return self.new_shell(Some(id), Some(Side::Right), cx);
                };
                let anchor = Block::Tool(Tool::Terminal).id();
                self.blocks.show_shell(&shell, Some(&anchor), Side::Right, self.active);
                self.choose_block(&Block::Shell(shell).id(), window, cx);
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

    /// The room above the blocks for the tabs.
    pub fn bar(&self) -> f32 {
        if self.page == Page::Chat && self.blocks.layout.tabs().len() > 1 { BAR } else { 0. }
    }
}
