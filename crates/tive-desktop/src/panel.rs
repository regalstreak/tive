//! The frame around blocks: heads with tabs to take them by, edges between
//! them, layers that float above, and where a held one would go.

use gpui::{
    AnyElement, Context, CursorStyle, DragMoveEvent, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, Render,
    Window, div, prelude::*, px,
};
use tive_core::layout::{Edge, Rect, Side, Spot};

use crate::beside::Dragged;
use crate::blocks::{Block, Drawn, HEAD};
use crate::glass::{Glass, Material as _};
use crate::lang::tr;
use crate::prefs::Prefs;
use crate::theme::Theme;
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::workspace::{Page, Workspace};

pub const WIDTH: f32 = 440.;
/// From its edges to whatever is marked in it, in every row alike.
pub const EDGE: f32 = 8.;
/// A stack this wide names all of its tools.
const NAMED: f32 = 500.;
/// A narrower one has only its own tabs, and fewer buttons.
const ROOMY: f32 = 380.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tool {
    #[default]
    Changes,
    Files,
    Browser,
    Terminal,
    Plugins,
}

/// Tool, its shortcut and icon, and its name.
const TOOLS: [(Tool, &str, &str, &str); 5] = [
    (Tool::Changes, "changes", "changes", "Changes"),
    (Tool::Files, "files", "folder", "Files"),
    (Tool::Browser, "browser", "globe", "Browser"),
    (Tool::Terminal, "terminal-panel", "terminal", "Terminal"),
    (Tool::Plugins, "plugins", "puzzle", "Blocks"),
];

/// The tool that a terminal or a page is behind, in the panel.
fn group_of(id: &str) -> Option<Tool> {
    match Block::parse(id) {
        Some(Block::Shell(_)) => Some(Tool::Terminal),
        Some(Block::Page(_)) => Some(Tool::Browser),
        _ => None,
    }
}

/// A block that is held by its tab.
#[derive(Clone)]
pub struct Held {
    pub id: String,
    pub title: String,
    pub icon: &'static str,
    /// What comes along: the other terminals or pages behind the same tab.
    pub others: Vec<String>,
}

impl Render for Held {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(window.appearance());
        div()
            .max_w(px(240.))
            .px_3()
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(7.))
            .glass(Glass::Menu, 9., &theme)
            .text_size(ui::words(13.))
            .text_color(theme.text)
            .child(ui::icon(self.icon, &theme).size(px(14.)).text_color(theme.text))
            .child(div().min_w_0().truncate().child(self.title.clone()))
    }
}

pub fn placed(at: Rect) -> gpui::Div {
    div().absolute().left(px(at.x)).top(px(at.y)).w(px(at.w)).h(px(at.h))
}

impl Workspace {
    pub fn shows_tool(&self, tool: Tool) -> bool {
        // Each terminal and each web page is a block of its own; the tool is all of them.
        let has_own = match tool {
            Tool::Terminal => !self.shells_in_sight().is_empty(),
            Tool::Browser => !self.pages_in_sight().is_empty(),
            _ => false,
        };
        self.page == Page::Chat && (has_own || self.blocks.shows(&Block::Tool(tool)))
    }

    pub fn shows_a_tool(&self) -> bool {
        TOOLS.iter().any(|(tool, ..)| self.shows_tool(*tool))
    }

    /// Shows a tool, or puts it away if it is in sight.
    pub fn toggle_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        if self.shows_tool(tool) {
            return self.hide_tool(tool, window, cx);
        }
        self.show_tool(tool, window, cx);
    }

    pub fn show_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Chat;
        let had_terminal = self.shows_tool(Tool::Terminal) && self.has_terminal_focus(window, cx);
        if self.tool_back(tool, cx) {
            return self.tools_shown(window, cx);
        }
        if let Some(own) = &self.nearest_of(tool, cx) {
            self.last_tool = tool;
            return self.choose_block(own, window, cx);
        }
        let share = cx.global::<Prefs>().changes_width / self.blocks.room().w.max(1.);
        self.blocks.show_tool(tool, self.active, share.clamp(0.2, 0.6));
        // The keyboard must not stay in what is gone.
        if had_terminal && !self.shows_tool(Tool::Terminal) {
            self.focus_main(window, cx);
        }
        self.tool_shown(tool, window, cx);
        self.keep_layout(cx);
    }

    /// It is in sight now, and fetches what it shows.
    fn tool_shown(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.last_tool = tool;
        match tool {
            Tool::Changes => self.show_changes(window, cx),
            Tool::Files => self.show_files_tool(window, cx),
            Tool::Browser => self.show_browser(window, cx),
            Tool::Terminal => self.show_terminal(),
            Tool::Plugins => self.show_plugins(cx),
        }
        cx.notify();
    }

    /// Puts away a tool and those behind its other tabs.
    pub fn hide_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.blocks.kept(self.active);
        // All terminals or pages of the tab go, wherever they are in it. They go on, and come back together.
        let own = self.own_of(tool);
        let stack = if own.is_empty() { self.blocks.stack_of(&Block::Tool(tool).id()) } else { own.clone() };
        for block in stack.iter().filter(|block| !matches!(Block::parse(block), Some(Block::Chat(_)))) {
            self.blocks.layout.remove(block);
        }
        self.leave_empty(cx);
        if !own.is_empty() {
            self.tool_away = Some((tool, before.clone(), self.blocks.kept(self.active)));
        }
        self.remember_closed(before, None, cx);
        self.tools_shown(window, cx);
        self.focus_main(window, cx);
        self.keep_layout(cx);
        cx.notify();
    }

    /// The terminals or the pages of this tab, the one used last first. The other tools are one block.
    fn own_of(&self, tool: Tool) -> Vec<String> {
        let (last, mut all): (_, Vec<_>) = match tool {
            Tool::Terminal => (
                self.last_shell().map(|id| Block::Shell(id).id()),
                self.shells_here().into_iter().map(|id| Block::Shell(id).id()).collect(),
            ),
            Tool::Browser => (
                self.last_page().map(|id| Block::Page(id).id()),
                self.pages_here().into_iter().map(|id| Block::Page(id).id()).collect(),
            ),
            _ => return Vec::new(),
        };
        all.retain(|id| Some(id) != last.as_ref());
        last.into_iter().chain(all).collect()
    }

    /// The terminal or page to go to: one of this tab, or of another one if none is without a place.
    pub fn nearest_of(&self, tool: Tool, cx: &gpui::App) -> Option<String> {
        if let Some(own) = self.own_of(tool).into_iter().next() {
            return Some(own);
        }
        let layout = &self.blocks.layout;
        let is_one = |id: &String| match Block::parse(id) {
            Some(Block::Shell(_)) => tool == Tool::Terminal,
            Some(Block::Page(_)) => tool == Tool::Browser,
            _ => false,
        };
        let waits = match tool {
            Tool::Terminal => {
                let mut shells = self.transcript.read(cx).replica.shells();
                shells.any(|shell| !layout.has(&Block::Shell(shell.id.clone()).id()))
            }
            _ => !self.pages_unseen().is_empty(),
        };
        layout.blocks().into_iter().find(is_one).filter(|_| !waits)
    }

    /// What was put away comes back as it lay, if nothing else was moved since.
    pub fn tool_back(&mut self, tool: Tool, cx: &mut Context<Self>) -> bool {
        let here = self.blocks.kept(self.active);
        let Some((_, before, _)) = self.tool_away.take().filter(|(of, _, after)| *of == tool && *after == here) else {
            return false;
        };
        let running = |id: &String| match Block::parse(id) {
            Some(Block::Shell(shell)) => self.transcript.read(cx).replica.terminals.iter().any(|one| one.id == shell),
            _ => true,
        };
        if !before.blocks().iter().all(running) {
            return false;
        }
        self.blocks.bring_back(before, self.active);
        self.keep_layout(cx);
        if tool == Tool::Terminal {
            self.show_terminal();
        }
        cx.notify();
        true
    }

    pub fn render_panel_button(&self, theme: Theme, cx: &Context<Self>) -> impl IntoElement + use<> {
        ui::icon_button("panel", "panel", &theme)
            .glass(if self.has_tools() { Glass::Row } else { Glass::Quiet }, 9., &theme)
            .hint(crate::sidebar::tip("panel", cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| this.toggle_panel(window, cx)))
    }

    fn has_tools(&self) -> bool {
        self.blocks.layout.tab().blocks().iter().any(|id| !matches!(Block::parse(id), Some(Block::Chat(_))))
    }

    /// Leaves only the chats, or brings back what was beside them.
    pub fn toggle_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Chat;
        // Elsewhere there may be no chat that would be left.
        let chat = Block::Chat(self.active).id();
        if !self.blocks.layout.tab().has(&chat) {
            return self.choose_block(&chat, window, cx);
        }
        if self.has_tools() {
            self.put_away = Some(self.blocks.kept(self.active));
            for id in self.blocks.layout.tab().blocks() {
                if !matches!(Block::parse(&id), Some(Block::Chat(_))) {
                    self.blocks.layout.remove(&id);
                }
            }
            self.focus_main(window, cx);
            self.keep_layout(cx);
            return cx.notify();
        }
        // With several chats, there is no telling where the rest was.
        match self.put_away.take().filter(|_| !self.is_split()) {
            Some(kept) => {
                self.blocks.bring_back(kept, self.active);
                self.tools_shown(window, cx);
                self.keep_layout(cx);
            }
            None => self.show_tool(self.last_tool, window, cx),
        }
    }

    /// Whatever came into sight fetches what it shows: after a start, or when
    /// what was in front of it is somewhere else now.
    pub fn tools_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (tool, ..) in TOOLS {
            let is_new = match tool {
                Tool::Changes => self.changes.is_none(),
                Tool::Files => self.files.is_none(),
                Tool::Plugins => true,
                // They fetch what they show once they are drawn.
                Tool::Terminal | Tool::Browser => false,
            };
            if is_new && self.shows_tool(tool) {
                let last = self.last_tool;
                self.tool_shown(tool, window, cx);
                self.last_tool = last;
            }
        }
        if self.changes.is_none() && self.has_pull_block() {
            self.show_changes(window, cx);
        }
        self.refresh_panel(cx);
    }

    pub fn keep_layout(&mut self, cx: &mut Context<Self>) {
        if cx.global::<Prefs>().keeps_even {
            // Only when something came or went, not when an edge was dragged.
            let mut now = self.blocks.layout.tab().blocks();
            now.sort();
            if std::mem::replace(&mut self.blocks.evened, now.clone()) != now {
                self.blocks.layout.even();
            }
        }
        let kept = self.blocks.kept(self.active);
        self.save_layout(kept, cx);
    }

    pub fn choose_block(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.blocks.layout.choose(id);
        match Block::parse(id) {
            Some(Block::Tool(tool)) => self.tool_shown(tool, window, cx),
            Some(Block::Chat(column)) => self.look_at(column, window, cx),
            Some(Block::Shell(shell)) => self.focus_shell(shell),
            Some(Block::Page(page)) => self.focus_page(&page, window, cx),
            _ => {}
        }
        self.keep_layout(cx);
        cx.notify();
    }

    pub fn close_block(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Block::Chat(column)) = Block::parse(id) {
            self.close_column(column, window, cx);
            return;
        }
        if let Some(Block::View(view)) = Block::parse(id) {
            return self.close_view(&view, window, cx);
        }
        if let Some(Block::Shell(shell)) = Block::parse(id) {
            return self.close_terminals(vec![shell], window, cx);
        }
        if let Some(Block::Page(page)) = Block::parse(id) {
            return self.close_page_block(&page, window, cx);
        }
        if let Some(Block::There(chat, tool)) = Block::parse(id) {
            self.close_there(chat, tool);
        }
        let before = self.blocks.kept(self.active);
        self.blocks.layout.remove(id);
        self.forget_aside();
        self.leave_empty(cx);
        self.remember_closed(before, None, cx);
        self.tools_shown(window, cx);
        self.focus_main(window, cx);
        self.keep_layout(cx);
        cx.notify();
    }

    /// What a tab says: the name of a block, and its icon.
    pub fn name_of(&self, id: &str, cx: &gpui::App) -> (String, &'static str) {
        match Block::parse(id) {
            Some(Block::Tool(tool)) => {
                let (.., icon, name) = TOOLS[tool as usize];
                (tr(name).to_string(), icon)
            }
            Some(Block::Chat(column)) => (self.title_of(column, cx), "chat"),
            Some(Block::There(chat, tool)) => {
                let (.., icon, name) = TOOLS[tool as usize];
                let computer = self.columns.iter().find(|column| column.id == chat);
                let computer = crate::computers::name_of(computer.and_then(|c| c.computer.as_deref()), cx);
                (format!("{} {}", tr(name), tr(format!("on {computer}"))), icon)
            }
            Some(Block::List) => (tr("Chats").to_string(), "sidebar"),
            Some(Block::Pull) => (tr("Pull request").to_string(), "branch"),
            Some(Block::View(id)) => {
                let Some(view) = self.view(&id, cx) else { return ("Closed".into(), "puzzle") };
                (view.title, ui::known_icon(&view.icon))
            }
            Some(Block::Shell(id)) => {
                let shells = &self.transcript.read(cx).replica.terminals;
                let shell = shells.iter().find(|shell| shell.id == id);
                let icon = shell.map_or("terminal", |shell| ui::known_icon(shell.icon()));
                (shell.map_or_else(|| "Terminal".into(), tive_core::replica::Shell::label), icon)
            }
            Some(Block::Page(page)) => {
                // What did not load has no name of its own here, but the bridge knows where it was to go.
                let board = &self.transcript.read(cx).replica.board;
                let known = board.by_id(&page).filter(|card| !card.title.is_empty());
                let name = self.page_name(&page);
                let is_named = !matches!(&*name, "New tab" | "Page");
                (known.filter(|_| !is_named).map_or(name, |card| card.title.clone()), "globe")
            }
            None => (String::new(), "puzzle"),
        }
    }

    /// Whether a stack is the panel: it always has the tabs of all tools, and one row more for the
    /// terminals or the pages. Others only have what was put there.
    pub fn is_panel(&self, stack: &tive_core::layout::Placed) -> bool {
        let holds = stack
            .blocks
            .iter()
            .any(|id| !matches!(Block::parse(id), Some(Block::Chat(_) | Block::List | Block::There(..)) | None));
        holds && stack.layer.is_none() && (self.blocks.offers(stack.shown()) || self.blocks.leaves(stack.shown()))
    }

    /// How far what a stack shows has come in, from the side its tab is at.
    pub fn turned(&self, drawn: &Drawn, window: &Window, cx: &gpui::App) -> (f32, f32) {
        let stack = &drawn.stack;
        let (shown, tool) = (stack.shown(), group_of(stack.shown()));
        let own = match Block::parse(shown) {
            Some(Block::Tool(tool)) => Some(tool),
            _ => tool,
        };
        let is_tool = own.filter(|_| self.is_panel(stack));
        let rank = is_tool.map_or(100, |tool| TOOLS.iter().position(|(one, ..)| *one == tool).unwrap_or(9));
        let slide = self.blocks.slide(shown);
        let mut turn = slide.turn.borrow_mut();
        // A terminal or a page takes the place of the tool once it is there.
        let starts = tool.map(|tool| Block::Tool(tool).id());
        if starts.is_some() && turn.shown() == starts.as_deref() {
            turn.renamed(shown);
        }
        turn.to(shown, rank * 1000 + stack.chosen, window, cx)
    }

    /// The terminals or pages behind one tab of the panel, and those of the project that are nowhere.
    fn within(&self, tool: Tool, stack: &[String], cx: &gpui::App) -> Vec<String> {
        let mut all: Vec<_> = stack.iter().filter(|id| group_of(id) == Some(tool)).cloned().collect();
        match tool {
            Tool::Terminal => {
                let shells = self.transcript.read(cx).replica.shells().map(|shell| Block::Shell(shell.id.clone()).id());
                all.extend(shells.filter(|id| !self.blocks.layout.has(id)).collect::<Vec<_>>());
            }
            Tool::Browser => all.extend(self.pages_unseen().into_iter().map(|(id, _)| id)),
            _ => {}
        }
        all
    }

    /// Goes to a tool of the panel: to what was used last behind its tab, or to a new one.
    fn open_in_panel(&mut self, tool: Tool, anchor: &str, window: &mut Window, cx: &mut Context<Self>) {
        let stack = self.blocks.stack_of(anchor);
        let here: Vec<_> = stack.into_iter().filter(|id| group_of(id) == Some(tool)).collect();
        let last = self.own_of(tool).into_iter().find(|id| here.contains(id)).or_else(|| here.first().cloned());
        if let Some(last) = last {
            return self.choose_block(&last, window, cx);
        }
        let is_one = |id: &String| group_of(id) == Some(tool);
        // Those that were taken elsewhere stay there.
        let all_taken = self.within(tool, &[], cx).is_empty() && self.blocks.layout.blocks().iter().any(is_one);
        match tool {
            Tool::Terminal if all_taken => return self.new_shell(Some(anchor.to_owned()), None, cx),
            Tool::Browser if all_taken => return self.new_page_with(anchor, window, cx),
            _ => {}
        }
        let id = Block::Tool(tool).id();
        // Wherever it was: whoever clicks here wants it here.
        self.blocks.layout.place(&id, &Spot::With(anchor.to_owned()));
        self.choose_block(&id, window, cx);
    }

    /// Puts the panel away with all that is in it, which goes on. The button for it brings it back.
    fn put_away_panel(&mut self, anchor: &str, window: &mut Window, cx: &mut Context<Self>) {
        let kept = self.blocks.kept(self.active);
        for id in self.blocks.stack_of(anchor) {
            if !matches!(Block::parse(&id), Some(Block::Chat(_))) {
                self.blocks.layout.remove(&id);
            }
        }
        self.leave_empty(cx);
        self.put_away = Some(kept);
        self.focus_main(window, cx);
        self.keep_layout(cx);
        cx.notify();
    }

    /// The row in the panel with a tab for each terminal, or for each page.
    fn render_within(
        &self,
        tool: Tool,
        stack: &[String],
        shown: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shells = &self.transcript.read(cx).replica.terminals;
        let rang: Vec<_> =
            shells.iter().filter(|shell| shell.rang).map(|shell| Block::Shell(shell.id.clone()).id()).collect();
        let theme = *theme;
        let mark = gpui::SharedString::from(format!("within {tool:?}"));
        let tabs = self.within(tool, stack, cx).into_iter().map(|id| {
            let (title, icon) = self.name_of(&id, cx);
            let chosen = id == shown;
            let held = Held { id: id.clone(), title: title.clone(), icon, others: Vec::new() };
            let group = gpui::SharedString::from(format!("within {id}"));
            let (menu, closes, anchor) = (id.clone(), id.clone(), shown.to_owned());
            let close = ui::icon_button(gpui::ElementId::Name(format!("close {id}").into()), "close", &theme)
                .size(px(18.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.close_block(&closes, window, cx);
                }));
            let rings = !chosen && rang.contains(&id);
            div()
                .id(gpui::ElementId::Name(format!("within {id}").into()))
                .reachable(&theme)
                .aria_label(title.clone())
                .group(group.clone())
                .flex_none()
                .h(ui::row(26.))
                .max_w(px(190.))
                .pl(px(9.))
                .pr(px(4.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(px(7.))
                .cursor_pointer()
                .text_color(if chosen { theme.text } else { theme.muted })
                .hover(move |s| s.text_color(theme.text))
                .when(chosen, |d| d.relative().child(ui::chosen_here(mark.clone())))
                .on_hover(|over, window, _| crate::mac::hold_window(window, *over))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        if this.blocks.layout.has(&menu) {
                            this.show_block_menu(menu.clone(), event.position, cx);
                        }
                    }),
                )
                .child(div().min_w_0().truncate().child(title))
                .children(rings.then(|| ui::dot(theme.working)))
                .child(
                    div().flex_none().when(!chosen, |d| d.invisible().group_hover(group, |s| s.visible())).child(close),
                )
                .on_drag(held, |held, _, _, cx| cx.new(|_| held.clone()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !this.blocks.layout.has(&id) {
                        this.blocks.layout.place(&id, &Spot::With(anchor.clone()));
                    }
                    this.choose_block(&id, window, cx);
                }))
        });
        let tabs: Vec<_> = tabs.collect();
        let anchor = shown.to_owned();
        let add = ui::icon_button("add-within", "plus", &theme)
            .size(px(24.))
            .hint(if tool == Tool::Terminal { "New terminal" } else { "New page" })
            .on_click(cx.listener(move |this, _, window, cx| match tool {
                Tool::Terminal => this.new_shell(Some(anchor.clone()), None, cx),
                _ => this.new_page_with(&anchor, window, cx),
            }));
        let buttons = match Block::parse(shown) {
            Some(Block::Shell(id)) => self.render_shell_buttons(&id, &theme, cx),
            _ => Vec::new(),
        };
        div()
            .flex_none()
            .h(px(34.))
            .w_full()
            .pl(px(EDGE))
            .pr(px(4.))
            .flex()
            .items_center()
            .gap(px(2.))
            .text_size(ui::words(12.5))
            .child(
                div().id("tabs-within").min_w_0().overflow_x_scroll().child(
                    div()
                        .relative()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .child(ui::gliding(mark.clone(), Glass::Quiet, 7., &theme))
                        .children(tabs),
                ),
            )
            .child(add.flex_none())
            .child(div().flex_1())
            .children(buttons)
            .into_any_element()
    }

    /// The tabs of a stack, by which its blocks are taken elsewhere, and what
    /// can be done to it. In the panel, each tool has one, whatever is open.
    pub fn render_head(
        &self,
        drawn: &Drawn,
        beside_buttons: f32,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let stack = &drawn.stack;
        let shown = stack.shown().to_owned();
        let is_panel = self.is_panel(stack);
        let is_tool =
            |id: &String| matches!(Block::parse(id), Some(Block::Tool(_))) || is_panel && group_of(id).is_some();
        // Tools are always in the same order, wherever they were dropped, and the first ones in the panel.
        let others: Vec<_> = stack.blocks.iter().filter(|id| !is_tool(id)).cloned().collect();
        let tools = TOOLS.iter().map(|(tool, ..)| *tool);
        let is_there = |tool: &Tool| stack.blocks.contains(&Block::Tool(*tool).id());
        let tools = tools.filter(|tool| is_there(tool) || is_panel && *tool != Tool::Plugins);
        let tools = tools.map(|tool| Block::Tool(tool).id());
        let ids: Vec<_> =
            if is_panel { tools.chain(others).collect() } else { others.into_iter().chain(tools).collect() };
        let add = self.render_offer(&shown, &theme, cx);
        let named = stack.bounds.w >= if is_panel { ROOMY } else { NAMED };
        let shells = self.transcript.read(cx).replica.terminals.clone();
        let slide = self.blocks.slide(&shown);
        let tabs = ids.into_iter().map(|id| {
            let tool = match Block::parse(&id) {
                Some(Block::Tool(tool)) if is_panel => Some(tool),
                _ => None,
            };
            let (title, icon) = self.name_of(&id, cx);
            let chosen = id == shown || tool.is_some() && group_of(&shown) == tool;
            // The tab of a tool takes along all that is behind it.
            let mut behind: Vec<_> = stack.blocks.iter().filter(|_| tool.is_some()).cloned().collect();
            behind.retain(|one| group_of(one) == tool);
            let first = behind.iter().position(|one| *one == shown).unwrap_or(0);
            let held = match behind.is_empty() {
                true => Held { id: id.clone(), title: title.clone(), icon, others: Vec::new() },
                false => Held { id: behind.remove(first), title: title.clone(), icon, others: behind },
            };
            let tip = match Block::parse(&id) {
                Some(Block::Tool(tool)) => crate::sidebar::tip(TOOLS[tool as usize].1, cx),
                _ => title.clone(),
            };
            let anchor = shown.clone();
            let view = match Block::parse(&id) {
                Some(Block::View(view)) => self.view(&view, cx),
                _ => None,
            };
            let shell = match Block::parse(&id) {
                Some(Block::Shell(id)) => shells.iter().find(|shell| shell.id == id),
                _ => None,
            };
            // It rang, and nobody has looked there yet.
            let rang = shell.is_some_and(|shell| shell.rang && !chosen);
            let tip = shell.and_then(|shell| shell.says.as_ref()?.message.clone()).unwrap_or(tip);
            let mark = match view.as_ref().map(|view| &*view.state) {
                Some("working") => Some(ui::working("view-working", &theme).into_any_element()),
                Some("waiting") => Some(ui::dot(theme.working).into_any_element()),
                Some("failed") => Some(ui::dot(theme.removed).into_any_element()),
                _ => rang.then(|| ui::dot(theme.working).into_any_element()),
            };
            div()
                .id(gpui::ElementId::Name(format!("block {id}").into()))
                .reachable(&theme)
                .aria_label(title.clone())
                .relative()
                .flex_none()
                .h(ui::row(28.))
                .max_w(px(190.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(8.))
                .cursor_pointer()
                .text_color(if chosen { theme.text } else { theme.muted })
                .hover(move |s| s.text_color(theme.text))
                .when(chosen, |d| d.font_weight(FontWeight::MEDIUM).child(slide.chosen(cx.entity_id())))
                .hint(tip)
                .on_hover(|over, window, _| crate::mac::hold_window(window, *over))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, {
                    let id = held.id.clone();
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        if this.blocks.layout.has(&id) {
                            this.show_block_menu(id.clone(), event.position, cx);
                        }
                    })
                })
                .child(ui::icon(icon, &theme).size(px(14.)).when(chosen, |d| d.text_color(theme.text)))
                .when(named || chosen, |d| d.child(div().min_w_0().truncate().child(title)))
                .children(mark)
                .on_drag(held, |held, _, _, cx| cx.new(|_| held.clone()))
                .on_click(cx.listener(move |this, _, window, cx| match tool {
                    Some(tool) => this.open_in_panel(tool, &anchor, window, cx),
                    None => this.choose_block(&id, window, cx),
                }))
        });
        let tabs: Vec<_> = tabs.collect();
        let is_full = self.blocks.layout.is_zoomed();
        let is_roomy = stack.bounds.w >= 300.;
        // The names of all tools come first; floating is in the menu of a tab as well.
        let is_tight = is_panel && stack.bounds.w < NAMED;
        let row = group_of(&shown).filter(|_| is_panel);
        let row = row.map(|tool| self.render_within(tool, &stack.blocks, &shown, &theme, cx));
        let (zooms, floats, closes) = (shown.clone(), shown.clone(), shown);
        let layer = stack.layer;
        let float = ui::icon_button("float", if layer.is_some() { "dock" } else { "float" }, &theme)
            .hint(if layer.is_some() { "Put it beside the chat" } else { "Let it float" })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.toggle_float(&floats, cx);
                this.tools_shown(window, cx);
            }));
        let small = layer.map(|layer| {
            ui::icon_button("small", "down", &theme).hint("Make it small").on_click(cx.listener(
                move |this, _, _, cx| {
                    this.blocks.layout.set_small(layer, true);
                    this.keep_layout(cx);
                    cx.notify();
                },
            ))
        });
        let grow = ui::icon_button("full-panel", if is_full { "shrink" } else { "grow" }, &theme)
            .hint(if is_full { "Back beside the others" } else { "Fill the window" })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.blocks.layout.toggle_zoom(&zooms);
                this.keep_layout(cx);
                cx.notify();
            }));
        // What runs in this terminal can be seen beside it.
        let port = match Block::parse(&closes) {
            Some(Block::Shell(id)) => self.port_of(&id, cx),
            _ => None,
        };
        let offers = match Block::parse(&closes) {
            Some(Block::View(view)) => self.view_menu(&view, &theme, cx),
            _ => None,
        };
        let beside = closes.clone();
        let of_shell = match Block::parse(&closes) {
            Some(Block::Shell(id)) if is_roomy && !is_panel => self.render_shell_buttons(&id, &theme, cx),
            _ => Vec::new(),
        };
        let page = port.map(|port| {
            ui::icon_button("open-port", "globe", &theme).hint(format!("Open localhost:{port}")).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.open_page_beside(&beside, &format!("http://localhost:{port}"), window, cx);
                },
            ))
        });
        let close =
            ui::icon_button("close-panel", "close", &theme).on_click(cx.listener(move |this, _, window, cx| {
                match Block::parse(&closes) {
                    _ if is_panel => this.put_away_panel(&closes, window, cx),
                    Some(Block::Tool(tool)) => this.hide_tool(tool, window, cx),
                    _ => this.close_block(&closes, window, cx),
                }
            }));
        let buttons = [
            offers,
            page,
            small,
            (!is_full && (is_roomy && !is_tight || layer.is_some())).then_some(float),
            Some(grow),
            Some(close),
        ]
        .into_iter()
        .flatten();
        let buttons = of_shell.into_iter().chain(buttons);
        let buttons = buttons.map(|button| button.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()));
        let head = div()
            .flex_none()
            .h(px(HEAD))
            .w_full()
            .pl(px(EDGE + beside_buttons))
            .pr(px(4.))
            .flex()
            .items_center()
            .gap(px(2.))
            .text_size(ui::words(12.5));
        // Beside its tabs, it moves the layer, or the window at the top of it.
        let head = match layer {
            Some(layer) => head.cursor(CursorStyle::OpenHand).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let (x, y) = this.on_page(event.position);
                    this.blocks.take_layer(layer, false, x, y);
                    cx.notify();
                }),
            ),
            None => head.on_mouse_down(MouseButton::Left, crate::sidebar::drag_window),
        };
        let mark = slide.mark(&theme, window, cx);
        let head = head
            .child(
                div()
                    .relative()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(mark)
                    .children(tabs),
            )
            .child(add.flex_none().size(px(24.)))
            .child(div().flex_1())
            .children(buttons);
        div().flex_none().w_full().flex().flex_col().child(head).children(row).into_any_element()
    }

    pub fn toggle_float(&mut self, id: &str, cx: &mut Context<Self>) {
        let layout = &mut self.blocks.layout;
        if layout.layer_of(id).is_none() {
            let step = 0.03 * layout.layers().len() as f32;
            layout.place(id, &Spot::Float(Rect::new(0.28 + step, 0.14 + step, 0.46, 0.62)));
        } else {
            let below = layout.tab().blocks().into_iter().find(|one| one != id && layout.layer_of(one).is_none());
            let spot = below.map_or(Spot::Edge(Side::Left), |below| Spot::Beside(below, Side::Right));
            layout.place(id, &spot);
        }
        self.keep_layout(cx);
        cx.notify();
    }

    /// What is in a block that is a tool, for as much room.
    pub fn render_tool(
        &mut self,
        tool: Tool,
        width: f32,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match tool {
            Tool::Changes => self.render_changes(theme, window, cx),
            Tool::Files => self.render_files(width, theme, cx),
            // Terminals and pages are blocks a moment later.
            Tool::Terminal | Tool::Browser => Self::render_terminal_starts(&theme),
            Tool::Plugins => self.render_launcher(&theme, cx),
        }
    }

    fn render_edge_between(&self, ix: usize, edge: &Edge, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Rect { x, y, w, h } = edge.whole;
        let (line, handle, cursor) = match edge.across {
            true => {
                let at = x + edge.at;
                (Rect::new(at, y, 1., h), Rect::new(at - 4., y, 9., h), CursorStyle::ResizeLeftRight)
            }
            false => {
                let at = y + edge.at;
                (Rect::new(x, at, w, 1.), Rect::new(x, at - 4., w, 9.), CursorStyle::ResizeUpDown)
            }
        };
        let taken = edge.clone();
        let handle = placed(handle).id(("edge", ix)).occlude().cursor(cursor).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.blocks.dragging = Some(taken.clone());
                cx.notify();
            }),
        );
        // Between cards there is room instead of a line.
        let has_line = edge.layer.is_some() || cx.global::<Prefs>().block_gap == 0.;
        let line = has_line.then(|| placed(line).bg(theme.hairline));
        div().children(line).child(handle).into_any_element()
    }

    /// Between blocks side by side, or in layers, which lie above those.
    pub fn render_edges(
        &self,
        drawn: &[Drawn],
        in_layers: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if !drawn.iter().all(|one| one.rests) {
            return Vec::new();
        }
        let edges = self.blocks.edges.iter().enumerate().filter(|(_, edge)| edge.layer.is_some() == in_layers);
        edges.map(|(ix, edge)| self.render_edge_between(ix, edge, &theme, cx)).collect()
    }

    /// Edges to drag, corners of layers, where a held block would go, and what
    /// listens to the hand meanwhile. All of it lies above the blocks.
    pub fn render_frame(&mut self, drawn: &[Drawn], theme: Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut all = self.render_edges(drawn, true, theme, cx);
        for layer in self.blocks.layout.layers().iter().filter(|layer| !layer.small) {
            let (id, at) = (layer.id, self.blocks.in_page(layer.bounds));
            let corner = placed(Rect::new(at.x + at.w - 14., at.y + at.h - 14., 16., 16.))
                .id(("corner", id as usize))
                .occlude()
                .cursor(CursorStyle::ResizeUpLeftDownRight)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        let (x, y) = this.on_page(event.position);
                        this.blocks.take_layer(id, true, x, y);
                        cx.notify();
                    }),
                );
            all.push(corner.into_any_element());
        }
        // Those that are small are names in the corner, which bring them back.
        let small: Vec<_> = self.blocks.layout.layers().iter().filter(|layer| layer.small).collect();
        let room = self.blocks.room();
        for (ix, layer) in small.iter().enumerate() {
            let Some(id) = layer.blocks().first().cloned() else { continue };
            let (title, icon) = self.name_of(&id, cx);
            let layer = layer.id;
            let at = Rect::new(room.x + room.w - 196., room.y + room.h - 40. * (ix as f32 + 1.) - 6., 186., 34.);
            let chip = placed(at)
                .id(("small", layer as usize))
                .occlude()
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(7.))
                .glass(Glass::Menu, 10., &theme)
                .cursor_pointer()
                .text_size(ui::words(12.5))
                .text_color(theme.text)
                .hint("Bring it back")
                .child(ui::icon(icon, &theme).size(px(14.)))
                .child(div().min_w_0().truncate().child(title))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.blocks.layout.raise(layer);
                    this.choose_block(&id, window, cx);
                    this.tools_shown(window, cx);
                }));
            all.push(chip.into_any_element());
        }
        if !cx.has_active_drag() {
            self.blocks.target = None;
        }
        if let Some((_, at)) = &self.blocks.target {
            let at = Rect::new(at.x + 4., at.y + 4., at.w - 8., at.h - 8.);
            let shade = placed(at).rounded(px(10.)).bg(theme.accent.opacity(0.14)).border_2();
            all.push(shade.border_color(theme.accent.opacity(0.6)).into_any_element());
        }
        let takes = div()
            .absolute()
            .inset_0()
            .on_drag_move(cx.listener(|this, moved: &DragMoveEvent<Held>, _, cx| {
                let id = moved.drag(cx).id.clone();
                this.hold_block(&id, moved.event.position, cx);
            }))
            .on_drag_move(cx.listener(|this, moved: &DragMoveEvent<Dragged>, _, cx| {
                this.hold_block("a chat of the list", moved.event.position, cx);
            }))
            .on_drop(cx.listener(|this, held: &Held, window, cx| {
                if this.blocks.release(&held.id) {
                    for other in &held.others {
                        this.blocks.layout.place(other, &Spot::With(held.id.clone()));
                    }
                    this.choose_block(&held.id, window, cx);
                    this.tools_shown(window, cx);
                }
            }))
            .on_drop(cx.listener(|this, dragged: &Dragged, window, cx| {
                let spot = this.blocks.target.take().map(|(spot, _)| spot);
                this.open_at(Some(&dragged.sid), spot, window, cx);
            }));
        all.push(takes.into_any_element());
        if let Some(cursor) = self.blocks.hand() {
            let listens = div().id("hand").absolute().inset_0().occlude().cursor(cursor);
            let listens = listens
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    let (x, y) = this.on_page(event.position);
                    this.blocks.follow(x, y);
                    cx.notify();
                }))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.let_go(cx)))
                .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.let_go(cx)));
            all.push(listens.into_any_element());
        }
        all
    }

    fn hold_block(&mut self, id: &str, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let (x, y) = self.on_page(at);
        if self.blocks.hold(id, x, y) {
            if self.blocks.target.is_some() {
                crate::mac::tick();
            }
            cx.notify();
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        (self.blocks.dragging, self.blocks.moving) = (None, None);
        self.keep_layout(cx);
        cx.notify();
    }

    /// A point of the window, from the corner of the page.
    pub fn on_page(&self, at: gpui::Point<gpui::Pixels>) -> (f32, f32) {
        (f32::from(at.x) - self.page_at.0, f32::from(at.y) - self.page_at.1)
    }
}
