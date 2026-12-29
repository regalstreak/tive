//! Chats and files that lie in a view of a plugin: each with all it needs to be used there, as
//! large or small as the ground is looked at.

use std::time::{Duration, Instant};

use gpui::{AnyElement, Context, Entity, Focusable as _, Subscription, Window, div, prelude::*, px};
use serde_json::{Value, json};
use tive_core::client::Client;
use tokio::sync::mpsc::UnboundedSender;

use crate::computers::Connected;
use crate::glass::Material as _;
use crate::input::{InputEvent, TextInput};
use crate::lang::tr;
use crate::theme::{MONO, Theme};
use crate::transcript::Transcript;
use crate::ui::{self, Hinted as _};
use crate::waiting::Asked;
use crate::workspace::Workspace;

/// Each has a connection of its own and all that was said.
const MOST_CHATS: usize = 12;
/// Larger ones are for the Files tool, or one that only reads.
const MOST_TEXT: usize = 400_000;

/// A chat with a message box of its own.
pub struct HeldChat {
    transcript: Entity<Transcript>,
    commands: tive_core::client::Commands,
    input: Entity<TextInput>,
    _wake: Option<UnboundedSender<()>>,
    _tunnels: Option<tive_core::remote::Tunnels>,
    _events: Vec<Subscription>,
}

/// A text of the project, to be changed where it lies.
pub struct HeldFile {
    /// As it was read, or was saved last.
    text: Option<String>,
    modified: u64,
    problem: Option<String>,
    /// It was changed elsewhere since.
    is_behind: bool,
    input: Entity<TextInput>,
    asked: Instant,
    scroll: gpui::ScrollHandle,
    is_changed: bool,
    _events: Subscription,
}

impl HeldFile {
    pub fn is_unsaved(&self) -> bool {
        self.is_changed
    }
}

impl HeldChat {
    /// Hands on what the transcript wants of the bridge.
    fn flush(&self, cx: &mut Context<Workspace>) {
        for command in self.transcript.update(cx, |transcript, _| transcript.replica.take_outbox()) {
            self.commands.send(command).ok();
        }
    }
}

impl Workspace {
    fn hold_chat(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut known = self.transcript.read(cx).replica.keep();
        for of_the_chat in ["sid", "meta", "messages", "start"] {
            known.as_object_mut().map(|known| known.remove(of_the_chat));
        }
        let of = sid.to_owned();
        let transcript = cx.new(|cx| {
            let mut transcript = Transcript::new(cx);
            transcript.set_bottom_inset(px(8.));
            let open = |replica: &mut tive_core::replica::Replica| {
                replica.restore(known);
                replica.open(&of)
            };
            transcript.update(open, cx);
            transcript
        });
        let Connected { client: Client { commands, mut events }, wake, tunnels } =
            crate::computers::connect(self.computer.as_deref(), cx);
        let events = futures::stream::poll_fn(move |cx| events.poll_recv(cx));
        let of = sid.to_owned();
        Self::listen(events, window, cx, move |this, event, _, cx| {
            let Some(chat) = this.held.chats.get(&of) else { return };
            chat.transcript.update(cx, |transcript, cx| transcript.update(|replica| replica.hear(event), cx));
            chat.flush(cx);
            cx.notify();
        });
        let of = sid.to_owned();
        let changes = cx.observe(&transcript, move |this, transcript, cx| {
            this.held.chats.get(&of).into_iter().for_each(|chat| chat.flush(cx));
            if transcript.update(cx, |transcript, _| std::mem::take(&mut transcript.news)) {
                cx.notify();
            }
        });
        let of = sid.to_owned();
        let asks = cx.subscribe_in(&transcript, window, move |this, _, asked: &Asked, window, cx| match asked {
            Asked::Copied => this.show_toast("Copied".into(), cx),
            Asked::Larger => cx.notify(),
            Asked::Continue => this.say_in_held(&of, "Continue", cx),
            Asked::File(path) => this.open_path(path, window, cx),
            Asked::Save(path) => this.save_copy(path, cx),
            Asked::Play { key, path } => {
                if let Some(chat) = this.held.chats.get(&of) {
                    let transcript = chat.transcript.clone();
                    this.play_song(&transcript, key, path, window, cx);
                }
            }
            Asked::Agent(sid) => this.open_beside(Some(sid), window, cx),
            // To go back, to branch and to write again there is the message box of the page.
            _ => this.open_at(Some(&of), None, window, cx),
        });
        let input = cx.new(|cx| TextInput::new("Message", "", cx).sending());
        let of = sid.to_owned();
        let typed = cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Submit) {
                let text = input.update(cx, |input, cx| {
                    let text = input.text().trim().to_owned();
                    input.set_text("", cx);
                    text
                });
                if !text.is_empty() {
                    this.say_in_held(&of, &text, cx);
                }
            }
        });
        let chat = HeldChat {
            transcript,
            commands,
            input,
            _wake: wake,
            _tunnels: tunnels,
            _events: vec![changes, asks, typed],
        };
        self.held.chats.insert(sid.to_owned(), chat);
    }

    /// Whether someone writes in a chat or a file that lies in a view.
    pub fn is_typing_in_held(&self, window: &Window, cx: &gpui::App) -> bool {
        let chats = self.held.chats.values().map(|chat| &chat.input);
        let files = self.held.files.values().map(|file| &file.input);
        chats.chain(files).any(|input| input.focus_handle(cx).is_focused(window))
    }

    /// Saves the one that is written in, if there is one.
    pub fn save_held(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let files = self.held.files.iter();
        let mut written = files.filter(|(_, file)| file.input.focus_handle(cx).is_focused(window));
        let Some(path) = written.next().map(|(path, _)| path.clone()) else { return false };
        self.save_held_file(&path, cx);
        true
    }

    fn say_in_held(&mut self, sid: &str, text: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.held.chats.get(sid) else { return };
        chat.transcript.update(cx, |transcript, cx| {
            transcript.update(|replica| replica.send(text, Vec::new()), cx);
            transcript.list.scroll_to_end();
        });
        chat.flush(cx);
        cx.notify();
    }

    pub fn render_held_chat(
        &mut self,
        id: &str,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sid = id.trim_start_matches("chat:").to_owned();
        if self.is_shown(&sid, cx) {
            return self.stand_in(id, "Is open beside this", theme, cx);
        }
        if !self.held.chats.contains_key(&sid) {
            if !self.transcript.read(cx).replica.sessions.iter().any(|row| row.sid == sid) {
                return self.stand_in(id, "Is not there", theme, cx);
            }
            if self.held.chats.len() >= MOST_CHATS {
                return self.stand_in(id, "Press to open it", theme, cx);
            }
            self.hold_chat(&sid, window, cx);
        }
        let Some(chat) = self.held.chats.get(&sid) else { return div().into_any_element() };
        let is_busy = chat.transcript.read(cx).replica.meta.busy;
        let is_empty = chat.input.read(cx).text().trim().is_empty();
        let (input, focus) = (chat.input.clone(), chat.input.focus_handle(cx));
        let stops = is_busy && is_empty;
        let (icon, tip) = if stops { ("stop", "Stop") } else { ("arrow-up", "Send") };
        let act = ui::icon_button("held-send", icon, theme).size(px(26.)).flex_none().hint(tip);
        let act = act.when(!stops && is_empty, |d| d.opacity(0.35)).on_click(cx.listener(move |this, _, _, cx| {
            let Some(chat) = this.held.chats.get(&sid) else { return };
            if stops {
                chat.transcript.update(cx, |transcript, _| transcript.replica.command("abort", Value::Null));
                return chat.flush(cx);
            }
            chat.input.update(cx, |_, cx| cx.emit(InputEvent::Submit));
        }));
        let words = div().id("held-words").flex_1().min_w_0().max_h(px(140.)).overflow_y_scroll().child(input.clone());
        let field = div()
            .flex_none()
            .mx(px(10.))
            .mb(px(10.))
            .pl(px(13.))
            .pr(px(5.))
            .py(px(5.))
            .flex()
            .items_center()
            .gap(px(6.))
            .well(&input, 18., theme)
            .text_size(ui::words(13.5))
            .line_height(ui::words(20.))
            .cursor_text()
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| window.focus(&focus, cx))
            .child(words)
            .child(act);
        let said = div().flex_1().min_h_0().relative().child(chat.transcript.clone());
        div()
            .id(gpui::ElementId::Name(id.to_owned().into()))
            .size_full()
            .bg(theme.canvas)
            .flex()
            .flex_col()
            .child(said)
            .child(field)
            .into_any_element()
    }

    /// Files are named from the root of the project, or by all of their path in it.
    fn ask_held_file(&mut self, path: &str, cx: &mut Context<Self>) {
        self.command("read_file", json!({"path": path, "id": format!("held {path}")}), cx);
    }

    fn within_project(&self, path: &str, cx: &Context<Self>) -> String {
        let project = self.transcript.read(cx).replica.meta.cwd.clone().unwrap_or_default();
        let inside = path.strip_prefix(&*project).and_then(|rest| rest.strip_prefix('/'));
        inside.unwrap_or(path).to_owned()
    }

    fn save_held_file(&mut self, id: &str, cx: &mut Context<Self>) {
        let path = self.within_project(id, cx);
        let Some(file) = self.held.files.get(id) else { return };
        // The second time one knows that it is over what someone else wrote.
        let (text, anyway) = (file.input.read(cx).text().to_owned(), file.is_behind);
        let command = json!({"path": path, "text": text, "modified": file.modified, "anyway": anyway,
            "id": format!("held {path}")});
        self.command("write_file", command, cx);
    }

    /// Whether this was about one that lies in a view.
    pub fn held_file_answered(&mut self, frame: &Value, cx: &mut Context<Self>) -> bool {
        let Some(path) = frame["id"].as_str().and_then(|id| id.strip_prefix("held ")) else { return false };
        let ids: Vec<_> = self.held.files.keys().cloned().collect();
        let Some(id) = ids.into_iter().find(|id| self.within_project(id, cx) == path) else { return true };
        let Some(file) = self.held.files.get_mut(&id) else { return true };
        let problem = frame["problem"].as_str().map(str::to_owned);
        if frame["type"] == "file_saved" {
            file.is_behind = frame["changed"] == true;
            if problem.is_none() {
                file.modified = frame["modified"].as_u64().unwrap_or(0);
                file.text = Some(file.input.read(cx).text().to_owned());
                file.is_changed = false;
            }
            file.problem = problem;
        } else {
            let text = frame["text"].as_str().filter(|text| text.len() <= MOST_TEXT);
            match text {
                // Nobody's writing is replaced by what is new on the disk.
                Some(text) if !file.is_changed => {
                    file.modified = frame["modified"].as_u64().unwrap_or(0);
                    if file.text.as_deref() != Some(text) {
                        file.text = Some(text.to_owned());
                        file.input.update(cx, |input, cx| input.put(text, 0, cx));
                    }
                    file.problem = None;
                }
                Some(_) => {}
                None => file.problem = Some(problem.unwrap_or_else(|| "It is no text, or too long for here".into())),
            }
        }
        cx.notify();
        true
    }

    pub fn render_held_file(&mut self, id: &str, theme: &Theme, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let whole = id.trim_start_matches("file:").to_owned();
        if !self.held.files.contains_key(&whole) {
            let input = cx.new(|cx| TextInput::new("", "", cx).multiline().keeping_tab());
            let of = whole.clone();
            let events = cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                let Some(file) = this.held.files.get_mut(&of) else { return };
                match event {
                    InputEvent::Changed => {
                        file.is_changed = file.text.as_deref().is_some_and(|text| text != input.read(cx).text());
                        cx.notify();
                    }
                    InputEvent::Tab => input.update(cx, |input, cx| input.put_in("    ", cx)),
                    _ => {}
                }
            });
            let file = HeldFile {
                text: None,
                modified: 0,
                problem: None,
                is_behind: false,
                input,
                asked: Instant::now(),
                scroll: Default::default(),
                is_changed: false,
                _events: events,
            };
            self.held.files.insert(whole.clone(), file);
            let path = self.within_project(&whole, cx);
            self.ask_held_file(&path, cx);
        }
        // An agent may write it as well.
        let is_old = self.held.files.get(&whole).is_some_and(|file| file.asked.elapsed() > Duration::from_secs(3));
        if is_old {
            self.held.files.get_mut(&whole).into_iter().for_each(|file| file.asked = Instant::now());
            let path = self.within_project(&whole, cx);
            self.ask_held_file(&path, cx);
        }
        let Some(file) = self.held.files.get(&whole) else { return div().into_any_element() };
        if file.text.is_none() {
            return match file.problem {
                Some(_) => self.stand_in(id, "Cannot be written here", theme, cx),
                None => div().into_any_element(),
            };
        }
        let foot = (file.is_changed || file.problem.is_some()).then(|| {
            let label = if file.is_behind { "Save over it" } else { "Save" };
            let save = ui::button("held-save", label, theme).h(px(24.)).text_size(px(12.)).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.save_held_file(&whole, cx);
                },
            ));
            let why = file.problem.clone().map_or_else(|| tr("Not saved yet"), Into::into);
            let why = div().flex_1().min_w_0().truncate().child(why);
            let foot = div().flex_none().px(px(12.)).py(px(6.)).flex().items_center().gap(px(8.));
            foot.border_t_1()
                .border_color(theme.hairline)
                .text_size(px(12.))
                .text_color(theme.muted)
                .child(why)
                .child(save)
        });
        let focus = file.input.focus_handle(cx);
        let page = div()
            .id(gpui::ElementId::Name(id.to_owned().into()))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&file.scroll)
            .px(px(12.))
            .py(px(8.))
            .cursor_text()
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| window.focus(&focus, cx))
            .text_size(px(12.5))
            .line_height(px(19.))
            .font_family(MONO)
            .text_color(theme.text)
            .child(file.input.clone());
        div().size_full().bg(theme.canvas).flex().flex_col().child(page).children(foot).into_any_element()
    }
}
