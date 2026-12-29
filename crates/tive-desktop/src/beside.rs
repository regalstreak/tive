//! Several chats next to each other. Each has a connection and a transcript of
//! its own, so all of them stay live. One is looked at: the message box, the
//! panel and the shortcuts are about that one, and `Workspace::transcript` is its.

use gpui::{
    AnyElement, App, Context, Entity, FontWeight, MouseButton, Render, Window, div, linear_color_stop, linear_gradient,
    prelude::*, px,
};
use serde_json::{Value, json};
use tive_core::client::{Client, Event};
use tive_core::replica::Change;
use tokio::sync::mpsc::UnboundedSender;

use crate::blocks::Block;
use crate::computers::Connected;
use crate::glass::{Glass, Material as _};
use crate::lang::tr;
use crate::palette::{folder_name, tidy_title};
use crate::panel::{Held, Tool};
use crate::sidebar::drag_window;
use crate::theme::{COLUMN, Theme};
use crate::transcript::Transcript;
use crate::ui::{self, Hinted as _};
use crate::waiting::Asked;
use crate::workspace::{Attachment, MARGIN, Page, RADIUS, TITLE, Workspace};
use tive_core::layout::{Layout, Side, Spot};

/// More would leave no room to read any.
const MOST: usize = 4;
/// Of what stands in for the message box in the chats not looked at.
const STAND_IN: f32 = 48.;

pub struct Column {
    pub id: u64,
    /// The one its chat is on; none is this one.
    pub computer: Option<String>,
    pub transcript: Entity<Transcript>,
    commands: tive_core::client::Commands,
    pub wake: Option<UnboundedSender<()>>,
    pub tunnels: Option<tive_core::remote::Tunnels>,
    /// What waits in the message box while another chat has it.
    typed: String,
    attachments: Vec<Attachment>,
}

/// A chat taken from the sidebar.
#[derive(Clone)]
pub struct Dragged {
    pub sid: String,
    pub title: String,
}

impl Render for Dragged {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(window.appearance());
        div()
            .max_w(px(240.))
            .px_3()
            .py(px(6.))
            .glass(Glass::Menu, 9., &theme)
            .text_size(ui::words(13.))
            .text_color(theme.text)
            .truncate()
            .child(self.title.clone())
    }
}

/// Messages pass under the message box and are gone below it.
pub fn fades(theme: &Theme) -> [gpui::Div; 2] {
    let height = MARGIN + 36.;
    let fade = |angle, solid_at| {
        div().absolute().left_0().right_0().bg(linear_gradient(
            angle,
            linear_color_stop(theme.canvas.opacity(0.), 0.),
            linear_color_stop(theme.canvas, solid_at),
        ))
    };
    [fade(0., 1.).top_0().h(ui::row(28.)), fade(180., 36. / height).bottom_0().h(px(height)).rounded_b(px(RADIUS - 1.))]
}

/// What a chat is taken by, in its header.
pub fn chat_handle(id: u64, title: &str) -> gpui::Stateful<gpui::Div> {
    let held = Held { id: Block::Chat(id).id(), title: title.to_owned(), icon: "chat", others: Vec::new() };
    div()
        .id(("chat-handle", id))
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_drag(held, |held, _, _, cx| cx.new(|_| held.clone()))
}

/// In the place of the message box, which is somewhere else or has to make way.
/// It looks the same, with what the chat is set to, and has the line that says what works for it.
pub fn stand_in(
    typed: String,
    [model, thinking, access]: [String; 3],
    busy: bool,
    pill: Option<gpui::Stateful<gpui::Div>>,
    theme: &Theme,
) -> gpui::Div {
    let round = |icon: &'static str| {
        div()
            .flex_none()
            .size(px(28.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .child(ui::icon(icon, theme).size(px(14.)).text_color(theme.muted))
    };
    let said = [(model, theme.text), (thinking, theme.muted), (access, theme.muted)];
    let said = said.into_iter().filter(|(text, _)| !text.is_empty());
    let said = said.map(|(text, color)| div().flex_none().text_size(ui::words(12.)).text_color(color).child(text));
    let field = div()
        .w_full()
        .h(px(STAND_IN))
        .pl(px(10.))
        .pr(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .glass(Glass::Card, STAND_IN / 2., theme)
        .text_size(ui::words(14.))
        .text_color(if typed.is_empty() { theme.faint } else { theme.text })
        .cursor_text()
        .overflow_hidden()
        .child(round("plus").bg(theme.active))
        .child(div().flex_1().min_w(px(70.)).truncate().child(match typed.is_empty() {
            true => crate::lang::tr("Message Tive").to_string(),
            false => typed,
        }))
        .children(said)
        .child(round("mic"))
        .child(round(if busy { "stop" } else { "arrow-up" }).size(px(32.)).glass(Glass::Quiet, 16., theme));
    let all = div().w_full().max_w(px(COLUMN + 34.)).flex().flex_col().items_start().gap(px(6.));
    let all = all.children(pill).child(field);
    div().absolute().left(px(24.)).right(px(24.)).bottom(px(MARGIN)).flex().justify_center().child(all)
}

/// What was arranged around chats, with those there are now: the ones that went are gone from it, and
/// new ones stand at the right. One that `is_new` has nothing but the chats.
fn of_chats(mut layout: Layout, chats: &[String], is_new: bool) -> Layout {
    for id in layout.blocks() {
        let is_chat = id.starts_with("chat:");
        if if is_chat { !chats.contains(&id) } else { is_new } {
            layout.remove(&id);
        }
    }
    let mut last = layout.blocks().into_iter().rfind(|id| id.starts_with("chat:"));
    for id in chats {
        if !layout.has(id) {
            let spot = last.map_or(Spot::Edge(Side::Left), |last| Spot::Beside(last, Side::Right));
            layout.place(id, &spot);
        }
        last = Some(id.clone());
    }
    layout
}

impl Workspace {
    /// Starts listening to a connection, for a column that is then to be placed.
    pub fn new_column(
        id: u64,
        computer: Option<String>,
        transcript: Entity<Transcript>,
        connected: Connected,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Column {
        // Anything the transcript queued while drawing or answering.
        cx.observe(&transcript, move |this, transcript, cx| {
            this.flush_column(id, cx);
            // It is drawn anew along with all that it lies in. The sidebar is not.
            if transcript.update(cx, |transcript, _| std::mem::take(&mut transcript.news)) {
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&transcript, window, move |this, _, asked: &Asked, window, cx| {
            this.look_at(id, window, cx);
            this.transcript_asked(asked, window, cx);
        })
        .detach();
        let Connected { client: Client { commands, mut events }, wake, tunnels } = connected;
        let events = futures::stream::poll_fn(move |cx| events.poll_recv(cx));
        Self::listen(events, window, cx, move |this, event, window, cx| match this.active == id {
            true => this.bridge_event(event, window, cx),
            false => this.column_event(id, event, window, cx),
        });
        Column { id, computer, transcript, commands, wake, tunnels, typed: String::new(), attachments: Vec::new() }
    }

    /// Something for a chat that is not the one looked at.
    fn column_event(&mut self, id: u64, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        if id == self.home && matches!(event, Event::Connected) {
            self.forget_terminals();
            self.offer_browser(cx);
        }
        let Some(column) = self.columns.iter().find(|column| column.id == id) else { return };
        let changes = column.transcript.clone().update(cx, |t, cx| t.update(|replica| replica.hear(event), cx));
        self.aside_told(id, &changes, window, cx);
        for change in changes {
            match change {
                Change::Terminal(frame) if id == self.home => self.terminal_said(&frame, cx),
                Change::Pages if id == self.home => self.pages_listed(cx),
                Change::Layouts if id == self.home => self.layouts_listed(window, cx),
                Change::Layout(frame) if id == self.home => self.layout_said(&frame, window, cx),
                Change::Asked(frame) if id == self.home => self.device_asked(&frame, window, cx),
                Change::Board if id == self.home => self.board_told(window, cx),
                Change::Page(frame) if id == self.home => self.page_said(&frame, window, cx),
                Change::AppAsk(frame) if id == self.home => self.action_asked(&frame, window, cx),
                Change::BrowserAsk(frame) if id == self.home => self.browser_asked(frame, window, cx),
                Change::PictureAsk(frame) if id == self.home => self.picture_asked(frame, window, cx),
                Change::Toast(text) => self.show_toast(text, cx),
                Change::TerminalClosed(id, name) => self.show_closed(id, &name, cx),
                _ => {}
            }
        }
        self.flush_column(id, cx);
        cx.notify();
    }

    pub fn flush_column(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(column) = self.columns.iter().find(|column| column.id == id) else { return };
        for command in column.transcript.update(cx, |t, _| t.replica.take_outbox()) {
            column.commands.send(command).ok();
        }
    }

    /// Over the connection that has the terminals and the browser, whichever
    /// chat is looked at.
    pub fn request_home(&self, command: Value) {
        if let Some(column) = self.columns.iter().find(|column| column.id == self.home) {
            column.commands.send(command).ok();
        }
    }

    pub fn is_split(&self) -> bool {
        self.columns.len() > 1
    }

    /// The column a chat is in, if it is on screen.
    fn column_of(&self, sid: &str, cx: &App) -> Option<u64> {
        self.columns.iter().find(|c| c.transcript.read(cx).replica.open.as_deref() == Some(sid)).map(|column| column.id)
    }

    pub fn is_shown(&self, sid: &str, cx: &App) -> bool {
        self.column_of(sid, cx).is_some()
    }

    /// Looks at a chat where it already is. False if it is nowhere.
    pub fn look_at_chat(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let column = self.column_of(sid, cx).filter(|id| *id != self.active);
        column.inspect(|id| self.look_at(*id, window, cx)).is_some()
    }

    /// Moves the message box, and everything else about one chat, to another.
    pub fn look_at(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if id == self.active || !self.columns.iter().any(|column| column.id == id) {
            return;
        }
        // An earlier message being edited is not a draft.
        let typed = match self.editing.take() {
            Some(_) => String::new(),
            None => {
                self.stash_draft(cx);
                self.composer.as_ref().map(|composer| composer.text()).unwrap_or_default()
            }
        };
        let attachments = std::mem::take(&mut self.attachments);
        self.transcript.update(cx, |t, cx| {
            t.finding.clear();
            cx.notify();
        });
        if let Some(before) = self.columns.iter_mut().find(|column| column.id == self.active) {
            (before.typed, before.attachments) = (typed, attachments);
        }
        let from = std::mem::replace(&mut self.active, id);
        let there = self.columns.iter().find(|column| column.id == id).map(|column| column.computer.clone());
        let there = there.filter(|there| *there != self.computer);
        let is_across = there.is_some();
        if let Some(there) = there {
            self.cross_over(from, there, window, cx);
        }
        self.find = None;
        self.palette = None;
        self.slash = None;
        self.usage_open = false;
        if let Some(column) = self.columns.iter_mut().find(|column| column.id == id) {
            self.transcript = column.transcript.clone();
            self.attachments = std::mem::take(&mut column.attachments);
            let typed = std::mem::take(&mut column.typed);
            if let Some(composer) = &self.composer {
                composer.set_text(&typed);
            }
        }
        if self.home == id && !self.terminals.listed {
            // Its connection may be there for long, and has told already what there is.
            self.terminals.listed = self.transcript.read(cx).replica.connected;
            self.offer_browser(cx);
        }
        self.chat_changed();
        self.mark_seen(cx);
        match is_across {
            // Those that were not kept in sight start anew.
            true => self.tools_shown(window, cx),
            false => self.refresh_panel(cx),
        }
        self.sync_layout(window, cx);
        self.focus_main(window, cx);
        cx.notify();
    }

    /// The chat looked at is on another computer now. The tools, the list and all else are those of that one, and
    /// what was arranged around the chats before is there again when one looks back.
    fn cross_over(&mut self, from: u64, computer: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.computer, computer);
        self.home = self.active;
        self.arranged.insert(before.clone(), self.blocks.layout.clone());
        let chats: Vec<_> = self.columns.iter().map(|column| Block::Chat(column.id).id()).collect();
        let kept = self.arranged.remove(&self.computer);
        self.blocks.layout = match self.arranged_with_aside(from, kept.clone()) {
            Some(with_aside) => of_chats(with_aside, &chats, false),
            None => {
                let is_new = kept.is_none();
                of_chats(kept.unwrap_or_else(|| self.blocks.layout.clone()), &chats, is_new)
            }
        };
        self.lay_aside(from, before, window, cx);
        self.forget_computer();
        self.take_back();
        self.forget_aside();
        cx.notify();
    }

    /// The same, for a chat of any computer.
    pub fn open_there(&mut self, computer: Option<String>, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        if computer == self.computer || self.column_of(sid, cx).is_some() {
            return self.open_beside(Some(sid), window, cx);
        }
        self.page = Page::Chat;
        if !self.has_room(cx) {
            return;
        }
        let transcript = cx.new(|cx| {
            let mut transcript = Transcript::new(cx);
            transcript.update(|replica| replica.open(sid), cx);
            transcript
        });
        self.add_column(computer, transcript, None, window, cx);
    }

    /// Where a chat is, if those side by side are on several computers.
    fn computer_of(&self, id: u64, cx: &App) -> Option<String> {
        let column = self.columns.iter().find(|column| column.id == id)?;
        let is_mixed = self.columns.iter().any(|other| other.computer != column.computer);
        is_mixed.then(|| crate::computers::name_of(column.computer.as_deref(), cx))
    }

    /// What a chat is called, wherever that is said.
    pub fn title_of(&self, id: u64, cx: &App) -> String {
        let Some(column) = self.columns.iter().find(|column| column.id == id) else { return String::new() };
        let meta = &column.transcript.read(cx).replica.meta;
        let title = meta.name.as_deref().or(meta.preview.as_deref()).map(tidy_title);
        title.unwrap_or_else(|| "New chat".into())
    }

    /// Opens the chat of a helper: in the place of the one opened that way before, so that one can go
    /// through them. The first comes beside the chat.
    pub fn open_helper(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let is_there = |id: &u64| self.columns.iter().any(|column| column.id == *id);
        match self.side_chat.filter(|id| self.is_split() && is_there(id)) {
            Some(side) if self.column_of(sid, cx).is_none() => {
                self.page = Page::Chat;
                self.look_at(side, window, cx);
                self.open(sid, window, cx);
            }
            _ => {
                let made = self.columns_made;
                self.open_beside(Some(sid), window, cx);
                if self.columns_made > made {
                    self.side_chat = Some(self.columns_made);
                }
            }
        }
    }

    /// Opens a chat next to the one looked at, or a new one there.
    pub fn open_beside(&mut self, sid: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_at(sid, None, window, cx);
    }

    pub fn open_at(&mut self, sid: Option<&str>, spot: Option<Spot>, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Chat;
        if let Some(id) = sid.and_then(|sid| self.column_of(sid, cx)) {
            let block = Block::Chat(id).id();
            match spot {
                Some(spot) => drop(self.blocks.layout.place(&block, &spot)),
                None => self.blocks.layout.choose(&block),
            }
            cx.notify();
            return self.look_at(id, window, cx);
        }
        if !self.has_room(cx) {
            return;
        }
        let cwd = self.transcript.read(cx).replica.meta.cwd.clone();
        let start = self.chat_start(cwd, cx);
        // What all chats have in common need not be asked for first.
        let mut known = self.transcript.read(cx).replica.keep();
        for of_the_chat in ["sid", "meta", "messages", "start"] {
            known.as_object_mut().map(|known| known.remove(of_the_chat));
        }
        let sid = sid.map(str::to_owned);
        let transcript = cx.new(|cx| {
            let mut transcript = Transcript::new(cx);
            transcript.update(
                |replica| {
                    replica.restore(known);
                    match &sid {
                        Some(sid) => replica.open(sid),
                        None => replica.new_chat(start),
                    }
                },
                cx,
            );
            transcript
        });
        self.add_column(self.computer.clone(), transcript, spot, window, cx);
        self.reveal_open(cx);
    }

    fn has_room(&mut self, cx: &mut Context<Self>) -> bool {
        if self.columns.len() >= MOST {
            let key = if cfg!(mac) { "⌘W" } else { "Ctrl+W" };
            self.show_toast(format!("There is room for {MOST} chats. Close one with {key}."), cx);
        }
        self.columns.len() < MOST
    }

    fn add_column(
        &mut self,
        computer: Option<String>,
        transcript: Entity<Transcript>,
        spot: Option<Spot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.columns_made += 1;
        let id = self.columns_made;
        let connected = crate::computers::connect(computer.as_deref(), cx);
        let sid = transcript.read(cx).replica.open.clone();
        let mut column = Self::new_column(id, computer, transcript, connected, window, cx);
        column.typed = sid.as_ref().and_then(|sid| self.drafts.get(sid)).cloned().unwrap_or_default();
        let spot = spot.unwrap_or_else(|| Spot::Beside(Block::Chat(self.active).id(), Side::Right));
        self.blocks.layout.unzoom();
        self.blocks.layout.place(&Block::Chat(id).id(), &spot);
        let at = self.columns.iter().position(|column| column.id == self.active).map_or(0, |at| at + 1);
        self.columns.insert(at, column);
        self.look_at(id, window, cx);
    }

    /// False if it is the only one.
    pub fn close_column(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.is_split() {
            return false;
        }
        let staying: Vec<_> = self.columns.iter().map(|column| column.id).collect();
        let Some(at) = staying.iter().position(|other| *other == id) else { return false };
        if id == self.active {
            let next = if at == 0 { staying[1] } else { staying[at - 1] };
            self.look_at(next, window, cx);
        }
        self.columns.retain(|column| column.id != id);
        self.blocks.layout.remove(&Block::Chat(id).id());
        for tool in [Tool::Files, Tool::Changes] {
            self.blocks.layout.remove(&Block::There(id, tool).id());
        }
        self.forget_aside();
        if id == self.home {
            // The terminals come back over the other connection.
            self.home = self.active;
            self.forget_terminals();
            self.terminals.listed = self.transcript.read(cx).replica.connected;
            self.offer_browser(cx);
        }
        cx.notify();
        true
    }

    /// Closes the column of a chat that is put away. False if it has none, or
    /// if there is no other.
    pub fn close_chat(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.column_of(sid, cx).is_some_and(|id| self.close_column(id, window, cx))
    }

    pub fn step_column(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let staying: Vec<_> = self.columns.iter().map(|column| column.id).collect();
        let at = staying.iter().position(|id| *id == self.active).unwrap_or(0);
        if let Some(id) = at.checked_add_signed(by).and_then(|at| staying.get(at)) {
            self.look_at(*id, window, cx);
        }
    }

    pub fn render_close_column(&self, id: u64, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        ui::icon_button(("close-column", id), "close", &theme)
            .size(px(26.))
            .hint("Close this chat's column")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close_column(id, window, cx);
            }))
    }

    /// A chat that is on screen but not looked at. A click anywhere in it does.
    pub fn render_column(
        &self,
        id: u64,
        // With tabs above it that say what it is.
        has_head: bool,
        beside_buttons: f32,
        is_last: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let column = self.columns.iter().find(|column| column.id == id)?;
        let transcript = column.transcript.clone();
        let blocks = transcript.read(cx).replica.blocks();
        let pill = if blocks.is_empty() { 0. } else { crate::waiting::HEAD + 6. };
        let inset = px(STAND_IN + MARGIN + 24. + pill);
        transcript.update(cx, |t, _| t.set_bottom_inset(inset));
        let meta = &transcript.read(cx).replica.meta;
        let model = meta.model.as_ref().map_or_else(|| "Model".into(), |m| crate::palette::short_model(&m.label));
        let thinking = meta.thinking_level.as_deref().map(crate::palette::capitalized).unwrap_or_default();
        let access = meta.access.as_deref().map_or("", crate::palette::access_label);
        let busy = meta.busy;
        let title = self.title_of(id, cx);
        let folder = meta.worktree.as_ref().map(|tree| tree.project.clone()).or(meta.cwd.clone()).unwrap_or_default();
        let header = div()
            .flex_none()
            .h(px(TITLE))
            .pl(px(16. + beside_buttons))
            .pr(px(4.))
            .flex()
            .items_center()
            .gap_2()
            .text_size(ui::words(13.))
            .text_color(theme.faint)
            .on_mouse_down(MouseButton::Left, drag_window)
            .child(
                chat_handle(id, &title)
                    .child(self.project_icon(&folder, 16., &theme, cx))
                    .child(div().flex_none().max_w(px(120.)).truncate().child(folder_name(&folder).to_owned()))
                    .child(
                        div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(theme.muted).child(title),
                    )
                    .children(
                        self.computer_of(id, cx)
                            .map(|name| div().flex_none().max_w(px(140.)).truncate().child(tr(format!("on {name}")))),
                    ),
            )
            .child(div().flex_1())
            .child(self.render_close_column(id, theme, cx))
            .children(is_last.then(|| self.render_panel_button(theme, cx)));
        let typed = column.typed.lines().next().unwrap_or_default().to_owned();
        let says = [model, thinking, access.to_owned()];
        let pill = crate::waiting::pill(&blocks, &theme).map(|pill| {
            pill.on_click(cx.listener(move |this, _, window, cx| {
                this.look_at(id, window, cx);
                this.all_blocks = true;
                cx.notify();
            }))
        });
        let stand_in = stand_in(typed, says, busy, pill, &theme);
        let body = div()
            .flex_1()
            .min_h_0()
            .relative()
            .capture_any_mouse_down(cx.listener(move |this, _, window, cx| this.look_at(id, window, cx)))
            .child(transcript)
            .children(fades(&theme))
            .child(stand_in);
        let header = (!has_head).then_some(header);
        Some(div().flex_1().min_h_0().flex().flex_col().children(header).child(body).into_any_element())
    }

    /// Tells the bridge whether agents may use the browser of this window.
    pub fn offer_browser(&mut self, cx: &mut Context<Self>) {
        // Elsewhere, pages open in a browser that is not ours.
        let allowed = cx.global::<crate::prefs::Prefs>().agents_browse;
        let on = crate::panes::ARE_OURS && allowed;
        self.request_home(json!({"type": "browser_host", "on": on, "allowed": allowed, "draws": true}));
        self.offer_actions();
    }

    /// What is asked for with `tive action` comes to the window that said so last.
    pub fn offer_actions(&self) {
        self.request_home(json!({"type": "app_host"}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_stay_with_their_computer_and_chats_with_each_other() {
        let mut here = Layout::default();
        here.place("chat:0", &Spot::Edge(Side::Left));
        here.place("terminal:a", &Spot::Edge(Side::Right));
        here.place("chat:1", &Spot::Beside("chat:0".into(), Side::Right));
        let chats = ["chat:0".to_owned(), "chat:1".to_owned()];
        // Over there nothing is arranged yet.
        let there = of_chats(here.clone(), &chats, true);
        assert_eq!(there.blocks(), chats);
        // Back here the terminal is where it was; a chat that was closed there is gone, and a new one came.
        let back = of_chats(here, &["chat:0".to_owned(), "chat:2".to_owned()], false);
        let mut blocks = back.blocks();
        blocks.sort();
        assert_eq!(blocks, ["chat:0", "chat:2", "terminal:a"]);
    }
}
