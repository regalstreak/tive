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
use crate::palette::{folder_name, tidy_title};
use crate::panel::Held;
use crate::sidebar::drag_window;
use crate::theme::{COLUMN, Theme};
use crate::transcript::Transcript;
use crate::ui::{self, Hinted as _};
use crate::waiting::Asked;
use crate::workspace::{Attachment, MARGIN, Page, RADIUS, TITLE, Workspace};
use tive_core::layout::{Side, Spot};

/// More would leave no room to read any.
const MOST: usize = 4;
/// Of what stands in for the message box in the chats not looked at.
const STAND_IN: f32 = 44.;

pub struct Column {
    pub id: u64,
    pub transcript: Entity<Transcript>,
    commands: UnboundedSender<Value>,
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
    let held = Held { id: Block::Chat(id).id(), title: title.to_owned(), icon: "chat" };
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
pub fn stand_in(typed: String, theme: &Theme) -> gpui::Div {
    div().absolute().left(px(24.)).right(px(24.)).bottom(px(MARGIN)).flex().justify_center().child(
        div()
            .w_full()
            .max_w(px(COLUMN + 34.))
            .h(px(STAND_IN))
            .px(px(17.))
            .flex()
            .items_center()
            .glass(Glass::Card, STAND_IN / 2., theme)
            .text_size(ui::words(13.5))
            .text_color(if typed.is_empty() { theme.faint } else { theme.muted })
            .cursor_text()
            .child(div().min_w_0().truncate().child(if typed.is_empty() { "Message".into() } else { typed })),
    )
}

impl Workspace {
    /// Starts listening to a connection, for a column that is then to be placed.
    pub fn new_column(
        id: u64,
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
        Column { id, transcript, commands, wake, tunnels, typed: String::new(), attachments: Vec::new() }
    }

    /// Something for a chat that is not the one looked at.
    fn column_event(&mut self, id: u64, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        if id == self.home && matches!(event, Event::Connected) {
            self.forget_terminals();
            self.offer_browser(cx);
        }
        let Some(column) = self.columns.iter().find(|column| column.id == id) else { return };
        let changes = column.transcript.clone().update(cx, |t, cx| t.update(|replica| replica.hear(event), cx));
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
        self.active = id;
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
        self.chat_changed();
        self.mark_seen(cx);
        self.refresh_panel(cx);
        self.sync_layout(window, cx);
        self.focus_main(window, cx);
        cx.notify();
    }

    /// What a chat is called, wherever that is said.
    pub fn title_of(&self, id: u64, cx: &App) -> String {
        let Some(column) = self.columns.iter().find(|column| column.id == id) else { return String::new() };
        let meta = &column.transcript.read(cx).replica.meta;
        let title = meta.name.as_deref().or(meta.preview.as_deref()).map(tidy_title);
        title.unwrap_or_else(|| "New chat".into())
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
        if self.columns.len() >= MOST {
            return self.show_toast(
                format!("There is room for {MOST} chats. Close one with {}.", if cfg!(mac) { "⌘W" } else { "Ctrl+W" }),
                cx,
            );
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
        self.columns_made += 1;
        let id = self.columns_made;
        let connected = crate::computers::connect(self.computer.as_deref(), cx);
        let mut column = Self::new_column(id, transcript, connected, window, cx);
        column.typed = sid.as_ref().and_then(|sid| self.drafts.get(sid)).cloned().unwrap_or_default();
        let spot = spot.unwrap_or_else(|| Spot::Beside(Block::Chat(self.active).id(), Side::Right));
        self.blocks.layout.unzoom();
        self.blocks.layout.place(&Block::Chat(id).id(), &spot);
        let at = self.columns.iter().position(|column| column.id == self.active).map_or(0, |at| at + 1);
        self.columns.insert(at, column);
        self.look_at(id, window, cx);
        self.reveal_open(cx);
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
        let inset = px(STAND_IN + MARGIN + 24.);
        transcript.update(cx, |t, _| t.set_bottom_inset(inset));
        let meta = &transcript.read(cx).replica.meta;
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
                    ),
            )
            .child(div().flex_1())
            .child(self.render_close_column(id, theme, cx))
            .children(is_last.then(|| self.render_panel_button(theme, cx)));
        let typed = column.typed.lines().next().unwrap_or_default().to_owned();
        let stand_in = stand_in(typed, &theme);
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
