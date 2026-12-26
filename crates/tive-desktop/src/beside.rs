//! Several chats next to each other. Each has a connection and a transcript of
//! its own, so all of them stay live. One is looked at: the message box, the
//! panel and the shortcuts are about that one, and `Workspace::transcript` is its.

use gpui::{
    AnyElement, App, Context, DragMoveEvent, Entity, FontWeight, MouseButton, Render, Window, div, linear_color_stop,
    linear_gradient, prelude::*, px,
};
use serde_json::{Value, json};
use tive_core::client::{Client, Event};
use tive_core::replica::Change;
use tokio::sync::mpsc::UnboundedSender;

use crate::computers::Connected;
use crate::glass::{Glass, Material as _};
use crate::motion::Glide;
use crate::palette::{folder_name, tidy_title};
use crate::sidebar::drag_window;
use crate::theme::{COLUMN, Theme};
use crate::transcript::Transcript;
use crate::ui;
use crate::waiting::Asked;
use crate::workspace::{Attachment, MARGIN, Page, RADIUS, TITLE, Workspace};

/// More would leave no room to read any.
const MOST: usize = 4;
/// Narrower ones cannot be read, so some make way until there is room.
const NARROWEST: f32 = 300.;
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
    /// 1 once it has its full share of the room.
    share: Glide,
    /// It closes, and is gone once it has no room left.
    leaving: bool,
}

/// Where a column is, from the left of the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub id: u64,
    pub left: f32,
    pub width: f32,
    /// Its width once nothing moves any more; its content already has it.
    pub resting: f32,
}

/// Which of `count` columns there is room for, with the one looked at among them.
fn fitting(count: usize, looked_at: usize, room: f32) -> std::ops::Range<usize> {
    let fits = ((room / NARROWEST) as usize).clamp(1, count.max(1));
    let from = looked_at.saturating_sub(fits - 1).min(count.saturating_sub(fits));
    from..from + fits
}

/// Divides the room by share. The last flag says which ones make way.
fn divide(columns: &[(u64, f32, bool)], room: f32) -> Vec<Place> {
    let total: f32 = columns.iter().map(|(_, share, _)| share).sum();
    let staying = columns.iter().filter(|(.., leaving)| !leaving).count().max(1) as f32;
    let mut left = 0.;
    let places = columns.iter().map(|(id, share, _)| {
        let width = room * share / total.max(0.001);
        let place = Place { id: *id, left, width, resting: room / staying };
        left += width;
        place
    });
    places.collect()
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
            .text_size(px(13.))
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
    [fade(0., 1.).top_0().h(px(28.)), fade(180., 36. / height).bottom_0().h(px(height)).rounded_b(px(RADIUS - 1.))]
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
        Column {
            id,
            transcript,
            commands,
            wake,
            tunnels,
            typed: String::new(),
            attachments: Vec::new(),
            share: Glide::default(),
            leaving: false,
        }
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
                Change::Page(frame) if id == self.home => self.page_said(&frame, window, cx),
                Change::BrowserAsk(frame) if id == self.home => self.browser_asked(frame, window, cx),
                Change::Toast(text) => self.show_toast(text, cx),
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
        self.columns.iter().filter(|column| !column.leaving).count() > 1
    }

    /// The column a chat is in, if it is on screen.
    fn column_of(&self, sid: &str, cx: &App) -> Option<u64> {
        let mut columns = self.columns.iter().filter(|column| !column.leaving);
        columns.find(|c| c.transcript.read(cx).replica.open.as_deref() == Some(sid)).map(|column| column.id)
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
        if id == self.active || !self.columns.iter().any(|column| column.id == id && !column.leaving) {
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
        self.focus_main(window, cx);
        cx.notify();
    }

    /// Opens a chat next to the one looked at, or a new one there.
    pub fn open_beside(&mut self, sid: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Chat;
        if let Some(id) = sid.and_then(|sid| self.column_of(sid, cx)) {
            return self.look_at(id, window, cx);
        }
        if self.columns.iter().filter(|column| !column.leaving).count() >= MOST {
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
        column.share = Glide::from(0.);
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
        let staying: Vec<_> = self.columns.iter().filter(|column| !column.leaving).map(|column| column.id).collect();
        let Some(at) = staying.iter().position(|other| *other == id) else { return false };
        if id == self.active {
            let next = if at == 0 { staying[1] } else { staying[at - 1] };
            self.look_at(next, window, cx);
        }
        if let Some(column) = self.columns.iter_mut().find(|column| column.id == id) {
            column.leaving = true;
        }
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
        let staying: Vec<_> = self.columns.iter().filter(|column| !column.leaving).map(|column| column.id).collect();
        let at = staying.iter().position(|id| *id == self.active).unwrap_or(0);
        if let Some(id) = at.checked_add_signed(by).and_then(|at| staying.get(at)) {
            self.look_at(*id, window, cx);
        }
    }

    /// Where everything is in this frame. Other pages have all the room.
    pub fn place_columns(&mut self, room: f32, window: &Window, cx: &App) -> Vec<Place> {
        if self.page != Page::Chat {
            return vec![Place { id: self.active, left: 0., width: room, resting: room }];
        }
        let staying: Vec<_> = self.columns.iter().filter(|column| !column.leaving).map(|column| column.id).collect();
        let at = staying.iter().position(|id| *id == self.active).unwrap_or(0);
        let shown = &staying[fitting(staying.len(), at, room)];
        let mut shares = Vec::new();
        for column in &mut self.columns {
            let makes_way = !shown.contains(&column.id);
            let share = column.share.to(if makes_way { 0. } else { 1. }, window, cx);
            shares.push((column.id, share, makes_way));
        }
        shares.retain(|(_, share, makes_way)| !makes_way || *share > 0.01);
        self.columns.retain(|column| !column.leaving || shares.iter().any(|(id, ..)| *id == column.id));
        divide(&shares, room)
    }

    pub fn render_close_column(&self, id: u64, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        ui::icon_button(("close-column", id), "close", &theme)
            .size(px(26.))
            .tooltip(ui::tip_of("Close this chat's column"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close_column(id, window, cx);
            }))
    }

    /// A chat that is on screen but not looked at. A click anywhere in it does.
    pub fn render_column(
        &self,
        place: Place,
        beside_buttons: f32,
        is_last: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let column = self.columns.iter().find(|column| column.id == place.id)?;
        let id = column.id;
        let transcript = column.transcript.clone();
        let inset = px(STAND_IN + MARGIN + 24.);
        transcript.update(cx, |t, _| t.set_bottom_inset(inset));
        let meta = &transcript.read(cx).replica.meta;
        let title = meta.name.as_deref().or(meta.preview.as_deref()).map(tidy_title);
        let title = title.unwrap_or_else(|| "New chat".into());
        let folder = meta.worktree.as_ref().map(|tree| tree.project.clone()).or(meta.cwd.clone()).unwrap_or_default();
        let header = div()
            .flex_none()
            .h(px(TITLE))
            .pl(px(16. + beside_buttons))
            .pr(px(4.))
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(13.))
            .text_color(theme.faint)
            .on_mouse_down(MouseButton::Left, drag_window)
            .child(self.project_icon(&folder, 16., &theme, cx))
            .child(div().flex_none().max_w(px(120.)).truncate().child(folder_name(&folder).to_owned()))
            .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(theme.muted).child(title))
            .child(div().flex_1())
            .child(self.render_close_column(id, theme, cx))
            .children(is_last.then(|| self.render_panel_button(theme, cx)));
        let typed = column.typed.lines().next().unwrap_or_default().to_owned();
        let stand_in = div().absolute().left(px(24.)).right(px(24.)).bottom(px(MARGIN)).flex().justify_center().child(
            div()
                .w_full()
                .max_w(px(COLUMN + 34.))
                .h(px(STAND_IN))
                .px(px(17.))
                .flex()
                .items_center()
                .glass(Glass::Card, STAND_IN / 2., &theme)
                .text_size(px(13.5))
                .text_color(if typed.is_empty() { theme.faint } else { theme.muted })
                .cursor_text()
                .child(div().min_w_0().truncate().child(if typed.is_empty() { "Message".into() } else { typed })),
        );
        let body = div()
            .flex_1()
            .min_h_0()
            .relative()
            .capture_any_mouse_down(cx.listener(move |this, _, window, cx| this.look_at(id, window, cx)))
            .child(transcript)
            .children(fades(&theme))
            .child(stand_in);
        let inner = div().w(px(place.width.max(place.resting))).h_full().flex().flex_col().child(header).child(body);
        Some(inner.into_any_element())
    }

    /// Chats dragged from the sidebar go to the right.
    pub fn render_drop(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(gpui::relative(0.5))
            .rounded(px(RADIUS - 1.))
            .drag_over::<Dragged>(move |style, _, _, _| {
                style.bg(theme.accent.opacity(0.14)).border_2().border_color(theme.accent.opacity(0.6))
            })
            .on_drag_move(cx.listener(|this, moved: &DragMoveEvent<Dragged>, _, _| {
                let is_over = moved.bounds.contains(&moved.event.position);
                if is_over && !std::mem::replace(&mut this.drags_over, is_over) {
                    crate::mac::tick();
                }
                this.drags_over = is_over;
            }))
            .on_drop(cx.listener(|this, dragged: &Dragged, window, cx| {
                this.drags_over = false;
                this.open_beside(Some(&dragged.sid), window, cx);
            }))
    }

    /// Tells the bridge whether agents may use the browser of this window.
    pub fn offer_browser(&mut self, cx: &mut Context<Self>) {
        // Elsewhere, pages open in a browser that is not ours.
        let allowed = cx.global::<crate::prefs::Prefs>().agents_browse;
        let on = crate::panes::ARE_OURS && allowed;
        self.request_home(json!({"type": "browser_host", "on": on, "allowed": allowed}));
    }
}

#[cfg(test)]
mod tests {
    use super::{divide, fitting};

    #[test]
    fn columns_make_way_when_it_is_narrow() {
        assert_eq!(fitting(3, 0, 1000.), 0..3);
        assert_eq!(fitting(3, 0, 700.), 0..2);
        assert_eq!(fitting(3, 2, 700.), 1..3);
        assert_eq!(fitting(3, 1, 200.), 1..2);
        assert_eq!(fitting(1, 0, 100.), 0..1);
    }

    #[test]
    fn columns_share_the_room() {
        let widths = |columns: &[(u64, f32, bool)]| divide(columns, 900.).iter().map(|p| p.width).collect::<Vec<_>>();
        assert_eq!(widths(&[(1, 1., false)]), [900.]);
        assert_eq!(widths(&[(1, 1., false), (2, 1., false), (3, 1., false)]), [300., 300., 300.]);
        // A new one takes its room little by little, and has its content laid out for all of it.
        let growing = divide(&[(1, 1., false), (2, 0.5, false)], 900.);
        assert_eq!((growing[1].left, growing[1].width, growing[1].resting), (600., 300., 450.));
        // The one that stays is laid out for the room it gets.
        assert_eq!(divide(&[(1, 1., false), (2, 0.5, true)], 900.)[0].resting, 900.);
    }
}
