//! What `panes.rs` does with views of the system, for Windows and Linux: an
//! editor drawn by GPUI, and pages of the bridge's own browser.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use futures::channel::mpsc::UnboundedSender;
use gpui::{
    App, Bounds, Entity, FocusHandle, Focusable as _, IntoElement, KeyDownEvent, Modifiers, MouseButton, ObjectFit,
    Pixels, Point, RenderImage, ScrollHandle, Window, div, img, prelude::*, px,
};
use serde_json::{Value, json};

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
    text_size: Cell<f32>,
    wants_find: Cell<bool>,
    /// Someone is done with it.
    ends_find: Rc<Cell<bool>>,
    /// What is looked for, and what goes in its place.
    finding: RefCell<Option<(Entity<TextInput>, Entity<TextInput>)>>,
    scroll: ScrollHandle,
}

impl Editor {
    pub fn set_text_size(&self, size: f64) {
        self.text_size.set(size as f32);
    }

    pub fn new(_: &Window) -> Option<Self> {
        Some(Self {
            start: RefCell::new(None),
            input: RefCell::new(None),
            text: std::rc::Rc::default(),
            changes: RefCell::new(None),
            is_visible: Cell::new(false),
            wants_keyboard: Cell::new(false),
            has_keyboard: Cell::new(false),
            text_size: Cell::new(12.),
            wants_find: Cell::new(false),
            ends_find: Rc::default(),
            finding: RefCell::default(),
            scroll: ScrollHandle::new(),
        })
    }

    pub fn text(&self) -> String {
        self.text.borrow().clone()
    }

    pub fn set_text(&self, text: &str) {
        *self.text.borrow_mut() = text.to_owned();
        *self.start.borrow_mut() = Some(text.to_owned());
    }

    /// Opens the bar above the text, or closes it.
    pub fn find(&self, _: bool) -> bool {
        self.wants_find.set(true);
        true
    }

    pub fn undo(&self, _: bool) {}

    pub fn set_visible(&self, visible: bool) {
        self.is_visible.set(visible);
    }

    /// Or it gets it as soon as it is drawn.
    pub fn has_keyboard(&self) -> bool {
        self.is_visible.get() && (self.has_keyboard.get() || self.wants_keyboard.get() || self.wants_find.get())
    }

    pub fn focus(&self) {
        self.wants_keyboard.set(true);
    }

    fn element(&self, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let known = self.input.borrow().clone();
        let input = known.unwrap_or_else(|| {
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
        let bar = self.find_bar(&input, window, cx);
        let fields = self.finding.borrow().clone();
        let in_bar = fields
            .is_some_and(|(find, with)| [find, with].iter().any(|field| field.focus_handle(cx).is_focused(window)));
        self.has_keyboard.set(in_bar || focus.is_focused(window));
        let page = div().id("editor").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scroll);
        let page = page.px(px(14.)).py(px(8.)).text_color(crate::theme::Theme::new(window.appearance()).text);
        let size = self.text_size.get();
        let page = page.text_size(px(size)).line_height(px((size * 1.5).round())).font_family(crate::theme::MONO);
        div().size_full().flex().flex_col().children(bar).child(page.child(input))
    }

    /// Search and replace, as the system has it on a Mac.
    fn find_bar(&self, input: &Entity<TextInput>, window: &mut Window, cx: &mut App) -> Option<gpui::Div> {
        use crate::input::InputEvent;
        let theme = crate::theme::Theme::new(window.appearance());
        if self.ends_find.take() {
            self.finding.take();
            window.focus(&input.focus_handle(cx), cx);
        }
        if self.wants_find.take() {
            let known = self.finding.borrow().clone();
            let (find, with) = known.unwrap_or_else(|| {
                let find = cx.new(|cx| TextInput::new("Find", "", cx).selecting_all());
                let with = cx.new(|cx| TextInput::new("Replace with", "", cx));
                let (text, scroll, ends) = (input.clone(), self.scroll.clone(), self.ends_find.clone());
                cx.subscribe(&find, move |find, event, cx| match event {
                    InputEvent::Submit | InputEvent::Down => step(&find, &text, 1, &scroll, cx),
                    InputEvent::Up => step(&find, &text, -1, &scroll, cx),
                    InputEvent::Cancel => {
                        ends.set(true);
                        cx.refresh_windows();
                    }
                    _ => {}
                })
                .detach();
                (find, with)
            });
            window.focus(&find.focus_handle(cx), cx);
            *self.finding.borrow_mut() = Some((find, with));
        }
        let (find, with) = self.finding.borrow().clone()?;
        let words = find.read(cx).text().to_owned();
        let count = crate::find::places(input.read(cx).text(), &words).len();
        let says = if words.is_empty() { String::new() } else { format!("{count} found") };
        let button = |id: &'static str, label: &'static str| {
            crate::ui::button(id, label, &theme).flex_none().h(crate::ui::row(24.)).text_size(crate::ui::words(12.))
        };
        let [next, one, all] = [(); 3].map(|()| (find.clone(), with.clone(), input.clone(), self.scroll.clone()));
        let bar =
            div().flex_none().px(px(8.)).py(px(5.)).flex().items_center().gap(px(5.)).text_size(crate::ui::words(12.));
        let field = |input: &Entity<TextInput>| crate::ui::field(input, &theme).py(px(2.));
        Some(
            bar.child(div().flex_1().min_w_0().child(field(&find)))
                .child(div().flex_1().min_w_0().child(field(&with)))
                .child(div().flex_none().text_color(theme.faint).child(says))
                .child(button("find-next", "Next").on_click(move |_, _, cx| step(&next.0, &next.2, 1, &next.3, cx)))
                .child(button("replace-one", "Replace").on_click(move |_, _, cx| {
                    let (words, new) = (one.0.read(cx).text().to_owned(), one.1.read(cx).text().to_owned());
                    one.2.update(cx, |input, cx| input.replace_chosen(&words, &new, cx));
                    step(&one.0, &one.2, 1, &one.3, cx);
                }))
                .child(button("replace-all", "All").on_click(move |_, _, cx| {
                    let (words, new) = (all.0.read(cx).text().to_owned(), all.1.read(cx).text().to_owned());
                    all.2.update(cx, |input, cx| input.replace_all(&words, &new, cx));
                }))
                .child({
                    let ends = self.ends_find.clone();
                    crate::ui::icon_button("find-ends", "close", &theme).size(px(22.)).on_click(move |_, _, cx| {
                        ends.set(true);
                        cx.refresh_windows();
                    })
                }),
        )
    }
}

/// To the next place with the words, or the one before, and round at the ends.
fn step(find: &Entity<TextInput>, input: &Entity<TextInput>, by: isize, scroll: &ScrollHandle, cx: &mut App) {
    let words = find.read(cx).text().to_owned();
    input.update(cx, |input, cx| input.choose_next(&words, by, cx));
    // A little above the middle, or not at all if it is in sight.
    let (Some(top), room) = (input.read(cx).cursor_top(), f32::from(scroll.bounds().size.height)) else { return };
    let above = -f32::from(scroll.offset().y);
    if top < above || top > above + room - 30. {
        scroll.set_offset(gpui::point(px(0.), px(-(top - room * 0.4).max(0.))));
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

/// Pages here are pictures from the bridge, whose own browser has them.
pub const ARE_OURS: bool = false;

/// A page that another one opened: the bridge lists it by itself.
pub struct Page;

/// What a page wants of the tabs.
#[allow(dead_code)]
pub enum Wish {
    Open(Page),
    Close(Page),
    Visit(String),
    Failed(Page, String),
    Say(String),
    Draw,
    /// For the bridge.
    Tell(Value),
}

/// How it is looked at: width, height and scale in hundredths, and as a phone.
type View = (u32, u32, u32, bool);

type Said = Box<dyn Fn(Result<String, String>)>;

/// A page in the browser of the bridge. It is drawn from the pictures that come,
/// and what is done to it goes back.
pub struct Web {
    /// What it is called until the bridge has a name for it.
    asked: String,
    id: RefCell<Option<String>>,
    /// What to tell once it has.
    waiting: RefCell<Vec<Value>>,
    wishes: UnboundedSender<Wish>,
    visit: RefCell<Visit>,
    picture: RefCell<Option<Arc<RenderImage>>>,
    /// Where it is drawn, and the size it was made for.
    at: Cell<Bounds<Pixels>>,
    size: Cell<(f32, f32)>,
    view: Cell<Option<View>>,
    is_visible: Cell<bool>,
    is_phone: Cell<bool>,
    /// The size of a screen it is shown at, in the middle of its room.
    screen: Cell<Option<(f32, f32)>>,
    /// Who waits for what a script says, by the number of the question.
    askers: RefCell<std::collections::HashMap<u64, Said>>,
    zoom: Cell<f32>,
    is_held: Cell<bool>,
    focus: RefCell<Option<FocusHandle>>,
    wants_keyboard: Cell<bool>,
    has_keyboard: Cell<bool>,
    /// Those who want a picture of it as a file.
    takers: RefCell<Vec<Box<dyn Fn(Vec<u8>)>>>,
}

fn visit_of(page: &tive_core::replica::Page) -> Visit {
    // An empty page has nothing to say.
    let address = if page.address == "about:blank" { String::new() } else { page.address.clone() };
    Visit {
        address,
        title: page.title.clone(),
        loading: page.loading,
        can_go_back: page.back,
        can_go_forward: page.forward,
    }
}

/// Nothing here plays films or shows PDFs; the system's own programs do.
pub struct Viewer;

impl Viewer {
    pub fn play(_: &str, _: &Window) -> Option<Self> {
        None
    }

    pub fn read(_: &[u8], _: &Window) -> Option<Self> {
        None
    }

    pub fn place(&self, _: Bounds<Pixels>, _: &Window) {}

    pub fn set_visible(&self, _: bool) {}

    pub fn set_opacity(&self, _: f32) {}

    pub fn rest(&self) {}

    pub fn describe(&self) -> String {
        String::new()
    }
}

impl Web {
    pub fn new(wishes: UnboundedSender<Wish>, _: Option<&str>, _: &Window) -> Option<Self> {
        let web = Self::empty(wishes);
        web.wishes.unbounded_send(Wish::Tell(json!({"type": "page_open", "id": web.asked}))).ok();
        Some(web)
    }

    pub fn of(_: Page, _: UnboundedSender<Wish>, _: &Window) -> Option<Self> {
        None
    }

    /// One that is there already.
    pub fn known(page: &tive_core::replica::Page, wishes: UnboundedSender<Wish>) -> Self {
        let web = Self::empty(wishes);
        *web.id.borrow_mut() = Some(page.id.clone());
        *web.visit.borrow_mut() = visit_of(page);
        web
    }

    fn empty(wishes: UnboundedSender<Wish>) -> Self {
        Self {
            asked: uuid::Uuid::new_v4().to_string(),
            id: RefCell::default(),
            waiting: RefCell::default(),
            wishes,
            visit: RefCell::default(),
            picture: RefCell::default(),
            at: Cell::default(),
            size: Cell::new((1., 1.)),
            view: Cell::new(None),
            is_visible: Cell::new(false),
            is_phone: Cell::new(false),
            screen: Cell::new(None),
            askers: RefCell::default(),
            zoom: Cell::new(1.),
            is_held: Cell::new(false),
            focus: RefCell::default(),
            wants_keyboard: Cell::new(false),
            has_keyboard: Cell::new(false),
            takers: RefCell::default(),
        }
    }

    pub fn is(&self, _: &Page) -> bool {
        false
    }

    pub fn is_called(&self, id: &str) -> bool {
        self.id.borrow().as_deref() == Some(id)
    }

    /// Whether this is about it.
    pub fn is_for(&self, frame: &Value) -> bool {
        frame["id"].as_str() == Some(&self.asked) || frame["page"].as_str().is_some_and(|id| self.is_called(id))
    }

    /// Whether the bridge had it and has it no more.
    pub fn is_gone(&self, pages: &[tive_core::replica::Page]) -> bool {
        self.id.borrow().as_ref().is_some_and(|id| pages.iter().all(|page| page.id != *id))
    }

    /// Takes what is new about it. False if that is another page.
    pub fn heard(&self, page: &tive_core::replica::Page) -> bool {
        // One that was just asked for has no name yet, and may be this.
        let is_it = self.is_called(&page.id) || (self.id.borrow().is_none() && page.by.is_none());
        if self.is_called(&page.id) {
            *self.visit.borrow_mut() = visit_of(page);
        }
        is_it
    }

    pub fn opened(&self, id: &str) {
        *self.id.borrow_mut() = Some(id.to_owned());
        for command in self.waiting.take() {
            self.tell(command);
        }
    }

    fn tell(&self, mut command: Value) {
        match &*self.id.borrow() {
            Some(id) => {
                command["page"] = id.clone().into();
                self.wishes.unbounded_send(Wish::Tell(command)).ok();
            }
            None => self.waiting.borrow_mut().push(command),
        }
    }

    pub fn close(&self) {
        self.tell(json!({"type": "page_close"}));
    }

    pub fn load(&self, address: &str) {
        self.visit.borrow_mut().loading = true;
        self.tell(json!({"type": "page_go", "address": address}));
    }

    pub fn visit(&self) -> Visit {
        self.visit.borrow().clone()
    }

    pub fn run(&self, _: &str) {}

    /// Pointing at a thing: `pick`, `picked` or `unpick`. The bridge has the page, and does nothing else for it.
    pub fn point(&self, what: &str, done: impl Fn(Result<String, String>) + 'static) {
        thread_local!(static LAST: Cell<u64> = const { Cell::new(0) });
        let id = LAST.get() + 1;
        LAST.set(id);
        self.askers.borrow_mut().insert(id, Box::new(done));
        self.tell(json!({"type": "page_point", "do": what, "ask": id}));
    }

    /// What the page asked, answered by the user.
    pub fn answer(&self, yes: bool) {
        self.tell(json!({"type": "page_answer", "yes": yes}));
    }

    pub fn pointed(&self, frame: &Value) {
        let asker = frame["ask"].as_u64().and_then(|id| self.askers.borrow_mut().remove(&id));
        if let Some(asker) = asker {
            asker(frame["said"].as_str().map(str::to_owned).ok_or_else(|| "the page did not answer".to_owned()));
        }
    }

    /// Agents ask the bridge, which has the page.
    pub fn ask(&self, _: &str, _: bool, done: impl Fn(Result<String, String>) + 'static) {
        done(Err("the bridge has this page".into()));
    }

    pub fn describe(&self) -> String {
        format!("{:?} seen {:?}", self.visit.borrow(), self.size.get())
    }

    pub fn back(&self) {
        self.tell(json!({"type": "page_go", "to": "back"}));
    }

    pub fn forward(&self) {
        self.tell(json!({"type": "page_go", "to": "forward"}));
    }

    pub fn reload(&self) {
        self.tell(json!({"type": "page_go", "to": "reload"}));
    }

    pub fn set_screen(&self, screen: Option<(f32, f32)>, phone: bool) {
        self.screen.set(screen);
        self.is_phone.set(phone);
        self.view.set(None);
    }

    pub fn zoom(&self, by: f64) {
        let zoom = if by == 0. { 1. } else { (self.zoom.get() * by as f32).clamp(0.5, 3.) };
        self.zoom.set(zoom);
        self.view.set(None);
    }

    pub fn focus(&self) {
        self.wants_keyboard.set(true);
    }

    /// The next picture that comes, as a file.
    pub fn picture(&self, taker: impl Fn(Vec<u8>) + 'static) {
        self.takers.borrow_mut().push(Box::new(taker));
        // One that does not change would never send another.
        self.view.set(None);
    }

    pub fn place(&self, bounds: Bounds<Pixels>, window: &Window) {
        let (bounds, scale) = crate::browser::within(bounds, self.screen.get());
        self.at.set(bounds);
        if !self.is_visible.get() {
            return;
        }
        let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let zoom = self.zoom.get() * scale;
        let is_phone = self.is_phone.get();
        let view =
            ((width / zoom) as u32, (height / zoom) as u32, (window.scale_factor() * zoom * 100.) as u32, is_phone);
        if view.0 > 0 && view.1 > 0 && self.view.replace(Some(view)) != Some(view) {
            self.tell(json!({"type": "page_view", "width": view.0, "height": view.1,
                "scale": f64::from(view.2) / 100., "phone": is_phone, "answers": true}));
        }
    }

    pub fn set_opacity(&self, _: f32) {}

    pub fn set_visible(&self, visible: bool) {
        if self.is_visible.replace(visible) && !visible {
            self.view.set(None);
            self.tell(json!({"type": "page_leave"}));
        }
    }

    /// It is a picture anyway, which everything can lie on.
    /// What it looked like last.
    pub fn glance(&self) -> Option<Arc<RenderImage>> {
        self.picture.borrow().clone()
    }

    pub fn stop_glancing(&self) {}

    pub fn place_zoomed(&self, _: Bounds<Pixels>, _: f32, _: &Window) {}

    pub fn set_covered(&self, _: bool) {}

    pub fn has_keyboard(&self) -> bool {
        self.is_visible.get() && self.has_keyboard.get()
    }

    /// A new picture is here, and the next may come.
    pub fn shows(&self, picture: Option<Arc<RenderImage>>, frame: &Value, window: &mut Window, cx: &mut App) {
        self.tell(json!({"type": "page_got"}));
        let Some(picture) = picture else { return };
        let side = |key: &str| frame[key].as_f64().unwrap_or(1.).max(1.) as f32;
        self.size.set((side("width"), side("height")));
        for taker in self.takers.take() {
            let data = frame["data"].as_str().unwrap_or_default();
            taker(base64::Engine::decode(&base64::prelude::BASE64_STANDARD, data).unwrap_or_default());
        }
        if let Some(old) = self.picture.replace(Some(picture)) {
            cx.drop_image(old, Some(window));
        }
    }

    /// Where on the page that is, if it is on it.
    fn spot(&self, at: Point<Pixels>) -> (f32, f32) {
        let (room, size) = (self.at.get(), self.size.get());
        let share = |at: Pixels, from: Pixels, side: Pixels| f32::from(at - from) / f32::from(side).max(1.);
        (share(at.x, room.origin.x, room.size.width) * size.0, share(at.y, room.origin.y, room.size.height) * size.1)
    }

    fn hand(&self, way: &str, at: Point<Pixels>, held: &Modifiers, more: Value) {
        let (x, y) = self.spot(at);
        let mut input = json!({"type": "page_input", "do": way, "x": x, "y": y, "held": bits(held)});
        for (key, value) in more.as_object().into_iter().flatten() {
            input[key] = value.clone();
        }
        self.tell(input);
    }

    fn pressed(&self, event: &KeyDownEvent, cx: &mut App) {
        let stroke = &event.keystroke;
        let held = &stroke.modifiers;
        // ⌘ on a Mac, where this only runs to be looked at.
        let commands = held.control || held.platform;
        if commands && stroke.key == "v" {
            let text = cx.read_from_clipboard().and_then(|item| item.text());
            return self.tell(json!({"type": "page_input", "do": "text", "text": text}));
        }
        let text = stroke.key_char.as_ref().filter(|text| !commands && !text.chars().any(char::is_control));
        self.tell(match text {
            Some(text) => json!({"type": "page_input", "do": "text", "text": text}),
            None => json!({"type": "page_input", "do": "key", "key": stroke.key, "held": bits(held)}),
        });
    }
}

/// As the browser counts them.
fn bits(held: &Modifiers) -> u8 {
    u8::from(held.alt) | u8::from(held.control || held.platform) << 1 | u8::from(held.shift) << 3
}

/// The page itself, to fill the room it is put in.
pub fn page_field(web: &Rc<Web>) -> Option<PageField> {
    Some(PageField(web.clone()))
}

#[derive(IntoElement)]
pub struct PageField(Rc<Web>);

impl RenderOnce for PageField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let web = self.0;
        let focus = web.focus.borrow_mut().get_or_insert_with(|| cx.focus_handle()).clone();
        if web.wants_keyboard.take() {
            window.focus(&focus, cx);
        }
        web.has_keyboard.set(focus.is_focused(window));
        let picture = web.picture.borrow().clone();
        let picture = picture.map(|picture| {
            let picture = img(picture).object_fit(ObjectFit::Fill);
            // As it was placed, which is all of the room but for a screen of its own.
            let size = web.at.get().size;
            if web.screen.get().is_some() { picture.w(size.width).h(size.height) } else { picture.size_full() }
        });
        let [presses, lifts, moves, scrolls, types] = [(); 5].map(|()| web.clone());
        div()
            .id("page")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .track_focus(&focus)
            .key_context("Page")
            .children(picture)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                window.focus(&focus, cx);
                presses.is_held.set(true);
                presses.hand("down", event.position, &event.modifiers, json!({"count": event.click_count}));
            })
            .capture_any_mouse_up(move |event, _, _| {
                if event.button == MouseButton::Left && lifts.is_held.replace(false) {
                    lifts.hand("up", event.position, &event.modifiers, json!({"count": event.click_count}));
                }
            })
            .on_mouse_move(move |event, _, _| {
                let pressed = event.pressed_button == Some(MouseButton::Left);
                moves.hand("move", event.position, &event.modifiers, json!({"pressed": pressed}));
            })
            .on_scroll(move |event, _, cx| {
                cx.stop_propagation();
                let by = event.delta.pixel_delta(px(24.));
                let by = json!({"dx": -f32::from(by.x), "dy": -f32::from(by.y)});
                scrolls.hand("scroll", event.position, &event.modifiers, by);
            })
            .on_key_down(move |event, _, cx| {
                types.pressed(event, cx);
                cx.stop_propagation();
            })
    }
}
