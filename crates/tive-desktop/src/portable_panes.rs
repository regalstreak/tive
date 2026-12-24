//! What `panes.rs` does with views of the system, for Windows and Linux: an
//! editor drawn by GPUI, and pages that open in the browser of the system.

use std::cell::{Cell, RefCell};

use futures::channel::mpsc::UnboundedSender;
use gpui::{App, Bounds, Entity, Focusable as _, IntoElement, Pixels, Window, div, prelude::*, px};

use crate::input::TextInput;

pub struct Editor {
    /// What the field starts with, until it is there.
    start: RefCell<Option<String>>,
    input: RefCell<Option<Entity<TextInput>>>,
    /// Kept beside the field, which cannot be read without the app.
    text: std::rc::Rc<RefCell<String>>,
    changes: RefCell<Option<gpui::Subscription>>,
    is_visible: Cell<bool>,
    wants_keyboard: Cell<bool>,
    has_keyboard: Cell<bool>,
}

impl Editor {
    pub fn new(_: &Window) -> Option<Self> {
        Some(Self {
            start: RefCell::new(None),
            input: RefCell::new(None),
            text: std::rc::Rc::default(),
            changes: RefCell::new(None),
            is_visible: Cell::new(false),
            wants_keyboard: Cell::new(false),
            has_keyboard: Cell::new(false),
        })
    }

    pub fn text(&self) -> String {
        self.text.borrow().clone()
    }

    pub fn set_text(&self, text: &str) {
        *self.text.borrow_mut() = text.to_owned();
        *self.start.borrow_mut() = Some(text.to_owned());
    }

    pub fn undo(&self, _: bool) {}

    pub fn place(&self, _: Bounds<Pixels>, _: &Window) {}

    pub fn set_visible(&self, visible: bool) {
        self.is_visible.set(visible);
    }

    pub fn has_keyboard(&self) -> bool {
        self.is_visible.get() && self.has_keyboard.get()
    }

    pub fn focus(&self) {
        self.wants_keyboard.set(true);
    }

    fn element(&self, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let input = self.input.borrow().clone().unwrap_or_else(|| {
            let input = cx.new(|cx| TextInput::new("", "", cx).multiline());
            let text = self.text.clone();
            let changes = cx.observe(&input, move |input, cx| *text.borrow_mut() = input.read(cx).text().to_owned());
            *self.changes.borrow_mut() = Some(changes);
            *self.input.borrow_mut() = Some(input.clone());
            input
        });
        if let Some(text) = self.start.take() {
            input.update(cx, |input, cx| input.put(&text, 0, cx));
        }
        let focus = input.focus_handle(cx);
        if self.wants_keyboard.take() {
            window.focus(&focus, cx);
        }
        self.has_keyboard.set(focus.is_focused(window));
        let page = div().id("editor").size_full().overflow_y_scroll().px(px(14.)).py(px(8.));
        let page = page.text_color(crate::theme::Theme::new(window.appearance()).text);
        page.text_size(px(12.)).line_height(px(18.)).font_family(crate::theme::MONO).child(input)
    }
}

/// The field itself, to fill the room it is put in.
#[derive(IntoElement)]
pub struct EditorField(pub std::rc::Rc<Editor>);

impl RenderOnce for EditorField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.0.element(window, cx)
    }
}

/// What the bar above a page has to know.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Visit {
    pub address: String,
    pub title: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

/// A page that another one opened, which there is none of here.
pub struct Page;

/// What a page wants of the tabs.
#[allow(dead_code)]
pub enum Wish {
    Open(Page),
    Close(Page),
    Visit(String),
    Failed(Page, String),
    Say(String),
}

const ELSEWHERE: &str = "on this system Tive opens pages in your own browser, which agents cannot use";

/// Hands pages to the browser of the system.
pub struct Web {
    wishes: UnboundedSender<Wish>,
}

impl Web {
    pub fn new(wishes: UnboundedSender<Wish>, _: &Window) -> Option<Self> {
        Some(Self { wishes })
    }

    pub fn of(_: Page, _: UnboundedSender<Wish>, _: &Window) -> Option<Self> {
        None
    }

    pub fn is(&self, _: &Page) -> bool {
        false
    }

    pub fn load(&self, address: &str) {
        // Nothing but pages: the system would start programs just as well.
        if !address.starts_with("http://") && !address.starts_with("https://") {
            return;
        }
        #[cfg(windows)]
        let opened = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", address]).spawn();
        #[cfg(not(windows))]
        let opened = std::process::Command::new("xdg-open").arg(address).spawn();
        let said = match opened {
            Ok(_) => format!("Opened {address} in your browser"),
            Err(error) => format!("Could not open your browser: {error}"),
        };
        self.wishes.unbounded_send(Wish::Say(said)).ok();
    }

    pub fn visit(&self) -> Visit {
        Visit::default()
    }

    pub fn run(&self, _: &str) {}

    pub fn ask(&self, _: &str, _: bool, done: impl Fn(Result<String, String>) + 'static) {
        done(Err(ELSEWHERE.into()));
    }

    pub fn describe(&self) -> String {
        "in the browser of the system".into()
    }

    pub fn back(&self) {}

    pub fn forward(&self) {}

    pub fn reload(&self) {}

    pub fn set_phone(&self, _: bool) {}

    pub fn zoom(&self, _: f64) {}

    pub fn focus(&self) {}

    /// Dropped without an answer, which whoever asked takes as a no.
    pub fn picture(&self, _: impl Fn(Vec<u8>) + 'static) {}

    pub fn place(&self, _: Bounds<Pixels>, _: &Window) {}

    pub fn set_opacity(&self, _: f32) {}

    pub fn set_visible(&self, _: bool) {}

    pub fn has_keyboard(&self) -> bool {
        false
    }
}
