//! What `mac.rs` does with views of the system, drawn by GPUI for Windows and
//! Linux. It is the same to the rest of the app, except that the composer has to
//! be put among the elements of the window: see [`Composer::element`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures::channel::mpsc::UnboundedSender;
use gpui::{
    AnyElement, App, Bounds, ClipboardEntry, Entity, Focusable as _, NativeView, Pixels, Subscription, Window, div,
    prelude::*, px,
};

use crate::glass::{Glass, Material as _};
use crate::input::{self, InputEvent, TextInput};
use crate::theme::Theme;
use crate::ui::Hinted as _;
use crate::{keys, ui};

/// One line of text with the controls below it.
const MIN_HEIGHT: f32 = 88.;
const MAX_HEIGHT: f32 = 320.;
/// Everything but the text.
const AROUND: f32 = 66.;
const STEPS: usize = 200;

pub enum ComposerEvent {
    Changed,
    Send(String),
    Stop,
    /// The text took the keyboard.
    Focused,
    /// A key for the menu open above the composer.
    Menu(MenuKey),
    /// Paste was pressed with something other than text on the clipboard.
    PasteFiles,
    /// Tab, to whatever comes next; or with shift, before.
    Leave {
        back: bool,
    },
    Control(Control),
}

#[derive(Clone, Copy, PartialEq)]
pub enum MenuKey {
    Up,
    Down,
    Choose,
    Complete,
    Close,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Control {
    Add,
    Model,
    Thinking,
    Access,
    Voice,
}

/// Only views of the system take the keyboard from GPUI.
pub fn take_keyboard(_: &Window) {}

pub fn deselect(_: &Window) {}
/// Only on a Mac does the system move windows by what is at their top.
pub fn hold_window(_: &Window, _: bool) {}

/// Mica on Windows 11, and what is behind the window, blurred, on KDE. Others do not blur, and what is
/// only seen through is hard to read upon, so there the frame has its color.
pub fn sidebar_glass(blur: &str, window: &mut Window, _: &mut App) -> Option<NativeView> {
    let material = backdrop().filter(|_| blur != "none");
    window.set_background_appearance(material.unwrap_or(gpui::WindowBackgroundAppearance::Opaque));
    crate::theme::set_backdrop(material.is_some());
    None
}

fn backdrop() -> Option<gpui::WindowBackgroundAppearance> {
    use gpui::WindowBackgroundAppearance::{Blurred, MicaAltBackdrop};
    static FOUND: std::sync::LazyLock<Option<gpui::WindowBackgroundAppearance>> = std::sync::LazyLock::new(|| {
        if cfg!(windows) {
            return is_new_windows(&tive_core::service::said_by("cmd", &["/c", "ver"])?).then_some(MicaAltBackdrop);
        }
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let is_kde = desktop.split(':').any(|name| name == "KDE") && std::env::var_os("WAYLAND_DISPLAY").is_some();
        is_kde.then_some(Blurred)
    });
    *FOUND
}

/// "Microsoft Windows [Version 10.0.22631.4460]": from 22621 on, a window can have Mica.
fn is_new_windows(version: &str) -> bool {
    let build =
        version.split(['[', ']', ' ']).find_map(|word| word.strip_prefix("10.0.")?.split('.').next()?.parse().ok());
    build.is_some_and(|build: u32| build >= 22621)
}

#[cfg(test)]
mod tests {
    #[test]
    fn mica_is_only_where_windows_has_it() {
        assert!(super::is_new_windows("\r\nMicrosoft Windows [Version 10.0.22631.4460]\r\n"));
        assert!(!super::is_new_windows("Microsoft Windows [Version 10.0.19045.5131]"));
        assert!(!super::is_new_windows(""));
    }
}

/// The clipboard here only takes text.
pub fn copy_html(_: &str, _: &str) -> bool {
    false
}

pub fn tick() {}

pub const BLURS: &[(&str, &str)] = &[("None", "none"), ("Usual", "usual")];

pub fn has_glass() -> bool {
    backdrop().is_some()
}

/// Screen readers here hear of what changes by the tree of the window alone.
pub fn announce(_: &str) {}

pub fn wants_contrast() -> bool {
    false
}

pub fn wants_stillness() -> bool {
    false
}

/// The icon here is that of the program.
pub fn set_icon(_: Option<&[u8]>) {}

/// Text fields are ours here, so all keys come by us anyway.
pub fn keys_first(_: crate::key_file::KeyFile) {}

/// Nothing here says when the user last did something.
pub fn idle() -> Option<f64> {
    None
}

/// There is no such number on the icon here.
pub fn badge(_: usize) {}

pub fn set_appearance(dark: Option<bool>) {
    crate::theme::choose(dark);
}

/// Text and cursor as they should be. The field is brought in line when it is
/// drawn, as only then it can be changed.
#[derive(Default)]
struct State {
    /// Of the text, once the settings said so.
    text_size: Cell<f32>,
    text: RefCell<String>,
    caret: Cell<usize>,
    /// Changed here, and not yet in the field.
    is_ahead: Cell<bool>,
    wants_keyboard: Cell<Option<bool>>,
    has_keyboard: Cell<bool>,
    before: RefCell<Vec<String>>,
    /// When a letter was last typed, as words go back together.
    typed: Cell<Option<std::time::Instant>>,
    after: RefCell<Vec<String>>,
    height: Cell<f32>,
    bounds: Cell<Bounds<Pixels>>,
    is_visible: Cell<bool>,
    is_busy: Cell<bool>,
    menu_open: Cell<bool>,
    return_sends: Cell<bool>,
    labels: RefCell<[String; 3]>,
    ends: Cell<[f32; 5]>,
}

impl State {
    fn put(&self, text: String, caret: usize) {
        let old = self.text.replace(text);
        self.remember(old);
        self.caret.set(caret);
        self.is_ahead.set(true);
    }

    fn remember(&self, old: String) {
        let mut before = self.before.borrow_mut();
        if before.last() != Some(&old) {
            before.push(old);
        }
        if before.len() > STEPS {
            before.remove(0);
        }
        self.after.borrow_mut().clear();
    }
}

struct Field {
    input: Entity<TextInput>,
    _changes: Subscription,
}

pub struct Composer {
    state: Rc<State>,
    events: UnboundedSender<ComposerEvent>,
    field: RefCell<Option<Field>>,
}

impl Composer {
    pub fn new(_: &Window, events: UnboundedSender<ComposerEvent>) -> Option<Self> {
        let state = State {
            return_sends: Cell::new(true),
            is_visible: Cell::new(true),
            text_size: Cell::new(14.),
            ..State::default()
        };
        Some(Self { state: Rc::new(state), events, field: RefCell::new(None) })
    }

    pub fn set_dark(&self, _: bool) {}

    pub fn set_text_size(&self, size: f64) {
        self.state.text_size.set(size as f32);
    }

    /// Hidden, it keeps the keyboard here.
    pub fn lost_keyboard(&self) -> bool {
        false
    }

    /// What grows over it is drawn above it here.
    pub fn set_opacity(&self, _: f32) {}

    pub fn set_visible(&self, visible: bool) {
        self.state.is_visible.set(visible);
    }

    pub fn set_labels(&self, model: &str, thinking: &str, access: &str) {
        *self.state.labels.borrow_mut() = [model, thinking, access].map(str::to_owned);
    }

    pub fn set_menu_open(&self, open: bool) {
        self.state.menu_open.set(open);
    }

    pub fn set_return_sends(&self, sends: bool) {
        self.state.return_sends.set(sends);
    }

    pub fn text(&self) -> String {
        self.state.text.borrow().clone()
    }

    pub fn set_text(&self, text: &str) {
        self.state.put(text.to_owned(), text.len());
        self.changed();
    }

    /// Types text where the cursor is.
    pub fn insert(&self, text: &str) {
        self.replace_before(0, text);
    }

    /// Windows and Linux have nothing to ask for; their own shortcuts work.
    pub fn dictate(&self) {
        self.focus();
    }

    /// The word up to the cursor.
    pub fn word(&self) -> String {
        let text = self.state.text.borrow();
        let before = &text[..text.floor_char_boundary(self.state.caret.get())];
        before.rsplit(char::is_whitespace).next().unwrap_or_default().to_owned()
    }

    /// Puts something in the place of the word up to the cursor.
    pub fn replace_word(&self, with: &str) {
        self.replace_before(self.word().len(), with);
    }

    fn replace_before(&self, length: usize, with: &str) {
        let mut text = self.text();
        let caret = text.floor_char_boundary(self.state.caret.get());
        let start = caret - length;
        text.replace_range(start..caret, with);
        self.state.put(text, start + with.len());
        self.changed();
    }

    fn changed(&self) {
        self.events.unbounded_send(ComposerEvent::Changed).ok();
    }

    pub fn submit(&self) {
        submit(&self.state, &self.events);
    }

    pub fn undo(&self, redo: bool) {
        let (from, to) = match redo {
            true => (&self.state.after, &self.state.before),
            false => (&self.state.before, &self.state.after),
        };
        let Some(text) = from.borrow_mut().pop() else { return };
        self.state.caret.set(text.len());
        to.borrow_mut().push(self.state.text.replace(text));
        self.state.is_ahead.set(true);
        self.changed();
    }

    pub fn set_busy(&self, busy: bool) {
        self.state.is_busy.set(busy);
    }

    pub fn height(&self, _: f32) -> f32 {
        (self.state.height.get() + AROUND).clamp(MIN_HEIGHT, MAX_HEIGHT)
    }

    /// Where a control ends, from the composer's left edge.
    pub fn end_of(&self, control: Control) -> f32 {
        self.state.ends.get()[control as usize]
    }

    pub fn place(&self, bounds: Bounds<Pixels>, _: &Window) {
        self.state.bounds.set(bounds);
    }

    pub fn blur(&self) {
        self.state.wants_keyboard.set(Some(false));
        self.state.has_keyboard.set(false);
    }

    pub fn focus(&self) {
        self.state.wants_keyboard.set(Some(true));
        self.state.has_keyboard.set(true);
    }

    pub fn is_focused(&self) -> bool {
        self.state.has_keyboard.get()
    }

    /// For tests on a Mac, where events have to go by way of the system.
    pub fn click(&self, _: f64, _: f64, _: bool) -> impl FnOnce() + use<> {
        || {}
    }

    pub fn type_text(&self, text: String) -> impl FnOnce() -> String + use<> {
        self.insert(&text);
        || "the composer".into()
    }

    pub fn view_at(&self, _: f64, _: f64) -> impl FnOnce() -> String + use<> {
        || "GPUI".into()
    }

    pub fn press(&self, _: gpui::Keystroke) -> impl FnOnce() -> String + use<> {
        || "only on a Mac".into()
    }

    #[cfg(feature = "pictures")]
    pub fn picture(&self, _: &str) -> String {
        "part of the window".into()
    }

    fn input(&self, cx: &mut App) -> Entity<TextInput> {
        if let Some(field) = &*self.field.borrow() {
            return field.input.clone();
        }
        let input = cx.new(|cx| TextInput::new("Message Tive", "", cx).multiline().leaves_undo());
        let (state, events) = (self.state.clone(), self.events.clone());
        let changes = cx.subscribe(&input, move |input, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Changed) || state.is_ahead.get() {
                return;
            }
            let input = input.read(cx);
            state.caret.set(input.caret());
            if *state.text.borrow() != input.text() {
                let old = state.text.replace(input.text().to_owned());
                let letter = input.text().chars().count() == old.chars().count() + 1
                    && !input.text()[..input.caret()].ends_with(char::is_whitespace);
                let now = std::time::Instant::now();
                let last = state.typed.replace(letter.then_some(now));
                if letter && last.is_some_and(|last| now - last < std::time::Duration::from_millis(700)) {
                    state.after.borrow_mut().clear();
                } else {
                    state.remember(old);
                }
                events.unbounded_send(ComposerEvent::Changed).ok();
            }
        });
        *self.field.borrow_mut() = Some(Field { input: input.clone(), _changes: changes });
        input
    }

    /// The composer itself, where [`Composer::place`] said.
    pub fn element(&self, theme: &Theme, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let input = self.input(cx);
        let state = &self.state;
        if state.is_ahead.get() {
            let (text, caret) = (self.text(), state.caret.get());
            input.update(cx, |input, cx| input.put(&text, caret, cx));
            // What the field says of this is no news.
            let state = state.clone();
            cx.defer(move |_| state.is_ahead.set(false));
        }
        let focus = input.focus_handle(cx);
        if state.wants_keyboard.take() == Some(true) {
            window.focus(&focus, cx);
        }
        let is_focused = focus.is_focused(window);
        if is_focused && !state.has_keyboard.get() {
            self.events.unbounded_send(ComposerEvent::Focused).ok();
        }
        state.has_keyboard.set(is_focused);
        let height = input.read(cx).height();
        if state.height.replace(height) != height {
            window.refresh();
        }
        if !state.is_visible.get() {
            return None;
        }
        Some(self.draw(input, theme))
    }

    fn draw(&self, input: Entity<TextInput>, theme: &Theme) -> AnyElement {
        let bounds = self.state.bounds.get();
        let button = |control: Control| {
            let (state, events) = (self.state.clone(), self.events.clone());
            let ends = gpui::canvas(
                move |place, _, _| {
                    let mut ends = state.ends.get();
                    ends[control as usize] = f32::from(place.right() - state.bounds.get().origin.x);
                    state.ends.set(ends);
                },
                |_, (), _, _| {},
            );
            let hover = theme.hover;
            div()
                .id(("control", control as usize))
                .relative()
                .h(ui::row(28.))
                .px_2()
                .flex()
                .items_center()
                .rounded(px(9.))
                .text_size(ui::words(12.5))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, _, _| drop(events.unbounded_send(ComposerEvent::Control(control))))
                .child(ends.absolute().size_full())
        };
        let labels = self.state.labels.borrow();
        let labelled = [Control::Model, Control::Thinking, Control::Access].into_iter().zip(labels.iter());
        let labelled = labelled.filter(|(_, label)| !label.is_empty()).map(|(control, label)| {
            let color = if control == Control::Model { theme.text } else { theme.muted };
            button(control).text_color(color).child(label.clone())
        });
        let stops = self.state.is_busy.get() && self.state.text.borrow().is_empty();
        let (state, events) = (self.state.clone(), self.events.clone());
        let send = div()
            .id("send")
            .size(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .relative()
            .cursor_pointer()
            .hover(|s| s.opacity(0.85))
            .hint(if stops { "Stop" } else { "Send message" })
            .on_click(move |_, _, _| match stops {
                true => drop(events.unbounded_send(ComposerEvent::Stop)),
                false => submit(&state, &events),
            })
            .child(gpui::img(ui::bead()).absolute().inset_0().size_full())
            .child(match stops {
                true => div().relative().size(px(11.)).rounded(px(2.)).bg(gpui::white()).into_any_element(),
                false => ui::icon("arrow-up", theme).relative().text_color(gpui::white()).into_any_element(),
            });
        let frame = div()
            .absolute()
            .left(bounds.origin.x)
            .top(bounds.origin.y)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .occlude()
            .flex()
            .flex_col()
            .p(px(10.))
            .gap(px(6.))
            .glass(Glass::Card, 22., theme)
            .text_color(theme.text)
            .text_size(px(self.state.text_size.get()))
            .line_height(px((self.state.text_size.get() * 1.43).round()));
        self.with_keys(frame)
            .child(div().id("composer-text").flex_1().min_h_0().px(px(6.)).pt(px(2.)).overflow_y_scroll().child(input))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(button(Control::Add).child(ui::icon("plus", theme)))
                    .children(labelled)
                    .child(div().flex_1())
                    .child(button(Control::Voice).hint("Dictate").child(ui::icon("mic", theme)))
                    .child(send),
            )
            .into_any_element()
    }

    /// Keys that mean something else here than in other fields.
    fn with_keys(&self, frame: gpui::Div) -> gpui::Div {
        let menu = |key: MenuKey| {
            let (state, events) = (self.state.clone(), self.events.clone());
            move |cx: &mut App| {
                if state.menu_open.get() {
                    events.unbounded_send(ComposerEvent::Menu(key)).ok();
                    cx.stop_propagation();
                }
                state.menu_open.get()
            }
        };
        let (up, down, choose) = (menu(MenuKey::Up), menu(MenuKey::Down), menu(MenuKey::Choose));
        let (complete, close) = (menu(MenuKey::Complete), menu(MenuKey::Close));
        let (state, events, pasted) = (self.state.clone(), self.events.clone(), self.events.clone());
        let (leaves, goes_back) = (self.events.clone(), self.events.clone());
        frame
            .capture_action(move |_: &input::Up, _, cx| {
                up(cx);
            })
            .capture_action(move |_: &input::Down, _, cx| {
                down(cx);
            })
            .capture_action(move |_: &input::Tab, _, cx| {
                if !complete(cx) {
                    leaves.unbounded_send(ComposerEvent::Leave { back: false }).ok();
                    cx.stop_propagation();
                }
            })
            .capture_action(move |_: &keys::FocusPrevious, _, cx| {
                goes_back.unbounded_send(ComposerEvent::Leave { back: true }).ok();
                cx.stop_propagation();
            })
            .capture_action(move |_: &input::Escape, _, cx| {
                close(cx);
            })
            .capture_action(move |_: &input::Enter, _, cx| {
                if !choose(cx) && state.return_sends.get() {
                    submit(&state, &events);
                    cx.stop_propagation();
                }
            })
            .capture_action(move |_: &keys::Paste, _, cx| {
                let entries = cx.read_from_clipboard().map(|item| item.into_entries().collect::<Vec<_>>());
                let is_text = |entry: &ClipboardEntry| matches!(entry, ClipboardEntry::String(_));
                if entries.is_some_and(|entries| !entries.is_empty() && !entries.iter().any(is_text)) {
                    pasted.unbounded_send(ComposerEvent::PasteFiles).ok();
                    cx.stop_propagation();
                }
            })
    }
}

fn submit(state: &State, events: &UnboundedSender<ComposerEvent>) {
    let text = state.text.borrow().trim().to_owned();
    // Sent even when empty: there may be attachments to go with it.
    events.unbounded_send(ComposerEvent::Send(text)).ok();
    state.put(String::new(), 0);
    events.unbounded_send(ComposerEvent::Changed).ok();
}

/// Nobody tells there.
pub fn saves_power() -> bool {
    false
}
