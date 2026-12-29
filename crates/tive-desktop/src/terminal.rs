//! Terminals in the project of the open chat, along the bottom of the page or in
//! the panel. The bridge runs them; this draws them and passes on what is typed.

use std::cell::{Cell as Slot, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Line, Point as Cell, Side as Half};
use alacritty_terminal::selection::{Selection, SelectionType};
use gpui::{
    AnyElement, App, Bounds, ClipboardEntry, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontStyle, FontWeight, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Render, RenderImage, ScrollEvent, SharedString, TextAlign, TextRun, UnderlineStyle, Window, canvas, div,
    fill, font, point, prelude::*, px, rgb, size,
};
use serde_json::{Value, json};
use tive_core::layout::{Side, Spot};
use tive_core::links::Lead;
use tive_core::look::Look;
use tive_core::replica::Pane;
use tive_core::terminal::{self, Cursor, Ink, Key, Mouse, Press, Screen, Size};

use crate::blocks::Block;
use crate::dragging::DraggedText;
use crate::glass::{Glass, Material as _};
use crate::input::{InputEvent, TextInput};
use crate::keys::{
    ClearTerminal, Copy, CopyColored, FindInChat, FocusDown, FocusLeft, FocusRight, FocusUp, Paste, ResetTerminal,
};
use crate::lang::tr;
use crate::motion::{Glide, between};
use crate::palette::Kind;
use crate::panel::{EDGE, Held, Tool};
use crate::parts::DraggedFile;
use crate::prefs::Prefs;
use crate::theme::Theme;
use crate::transcript::decode_picture;
use crate::ui::{self, Hinted as _};
use crate::workspace::{Page, Workspace};

/// More than this many bytes are not pasted without a question.
const A_LOT: usize = 100_000;
const TEXT: f32 = 12.;
const PADDING: f32 = 12.;
/// Between terminals that share a tab.
const APART: f32 = 6.;

/// The line between rows, which follows the text size.
fn line(size: f32, tall: f32) -> f32 {
    (size * tall.clamp(1., 2.5)).round().max(1.)
}

/// The cursor is there for so long, and then gone for as long.
const BLINK: std::time::Duration = std::time::Duration::from_millis(530);

/// Before the id of a terminal, in the tag of its notice.
pub const NOTICE: &str = "terminal:";

/// A part of the room: left, top, width and height, each of 1.
type Part = [f32; 4];

/// Divides the room among the terminals of a tab, and says where it can be
/// divided otherwise.
fn divide(pane: &Pane, room: Part, shells: &mut Vec<(String, Part)>, edges: &mut Vec<Edge>) {
    match pane {
        Pane::Shell { terminal } => shells.push((terminal.clone(), room)),
        Pane::Split { split, column, ratio, parts } => {
            let [x, y, w, h] = room;
            let rooms = if *column {
                [[x, y, w, h * ratio], [x, y + h * ratio, w, h * (1. - ratio)]]
            } else {
                [[x, y, w * ratio, h], [x + w * ratio, y, w * (1. - ratio), h]]
            };
            for (part, room) in parts.iter().zip(rooms) {
                divide(part, room, shells, edges);
            }
            edges.push(Edge { split: *split, column: *column, ratio: *ratio, room });
        }
    }
}

/// A tab without the terminals that are elsewhere.
fn among(pane: &Pane, ours: &[String]) -> Option<Pane> {
    match pane {
        Pane::Shell { terminal } => ours.contains(terminal).then(|| pane.clone()),
        Pane::Split { split, column, ratio, parts } => {
            let mut left: Vec<_> = parts.iter().filter_map(|part| among(part, ours)).collect();
            match left.len() {
                0 | 1 => left.pop(),
                _ => Some(Pane::Split {
                    split: *split,
                    column: *column,
                    ratio: *ratio,
                    parts: left.try_into().unwrap_or_else(|_| parts.clone()),
                }),
            }
        }
    }
}

/// What can be dragged between two parts.
#[derive(Clone, Copy)]
struct Edge {
    split: usize,
    column: bool,
    ratio: f32,
    room: Part,
}

/// A terminal on its way to its place.
struct Moving {
    room: [Glide; 4],
    /// From `SMALL` to its full size, in its place.
    zoom: Glide,
    since: Option<Instant>,
    /// Dimmed while another one has the keyboard.
    lit: Glide,
    /// To show it a little longer than it is there.
    terminal: Option<Entity<Terminal>>,
}

/// One that ended. It shrinks in its place while the others take the room.
struct Leaving {
    terminal: Entity<Terminal>,
    at: Part,
    zoom: Glide,
    since: Instant,
    /// For this frame.
    now: (f32, f32),
}

// As Rex does it, measured frame by frame from a recording at 120 Hz: places
// and sizes follow the spring of `motion`, opacity is linear in time.
const SMALL: f32 = 0.87;
const COMES: f32 = 0.15;
const GOES: f32 = 0.13;

/// Where a terminal is in this frame, and where it will be.
struct Placed {
    id: String,
    now: Part,
    then: Part,
    zoom: f32,
    opacity: f32,
    lit: f32,
}

pub struct Terminal {
    id: String,
    engine: terminal::Terminal,
    focus: FocusHandle,
    /// What fits here, and so what the bridge was asked for. Another device may
    /// have asked for something else since.
    room: Option<Size>,
    /// Where the first cell was drawn, and how wide a cell is.
    origin: Point<Pixels>,
    cell: Pixels,
    selecting: bool,
    /// Lines scrolled that do not make a whole one yet, for programs that scroll themselves.
    scrolled: f32,
    /// By this part of a line everything is drawn higher, as fingers scroll by less than one.
    rise: f32,
    /// Lines that the steps of a mouse wheel still have to go.
    glides: f32,
    /// Drawn smaller, text and all, while it comes or goes.
    zoom: f32,
    /// The text size, from the settings, set as it is drawn.
    size: f32,
    tall: f32,
    /// The cursor blinks, and is not there right now.
    is_dark: bool,
    blinks: bool,
    /// Letters that an input method has not decided on yet.
    composing: String,
    /// Where the program was last told that the mouse is.
    pointed: Option<(usize, usize)>,
    had_focus: bool,
    /// Pictures that programs show here. None if one was asked for, or is gone.
    pictures: HashMap<String, Option<Arc<RenderImage>>>,
    /// What a cell measures on the screen itself, for programs that ask.
    pixels: (u32, u32),
    /// Pieces of output so far, for measuring.
    pub pieces: usize,
    /// The field for what is looked for.
    finding: Option<Entity<TextInput>>,
    slides: Rc<RefCell<Slides>>,
    /// It has the size of another device that works in it, of this name.
    sized_for: Option<String>,
    /// It is only looked at, among others and small, and keeps its size.
    glanced_at: bool,
    /// The bridge sends what is in it.
    is_known: bool,
    /// How many get what is typed here, if it is more than this one.
    together: usize,
}

/// Paths as a shell takes them.
fn quoted(paths: &[std::path::PathBuf]) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "/._-+=:,@%".contains(c);
    let one = |path: &std::path::PathBuf| {
        let path = path.to_string_lossy();
        match path.chars().all(is_plain) {
            true => path.into_owned(),
            false if cfg!(windows) => format!("\"{path}\""),
            false => format!("'{}'", path.replace('\'', r"'\''")),
        }
    };
    paths.iter().map(one).collect::<Vec<_>>().join(" ")
}

/// Something for the bridge.
pub struct Say(Value);

impl EventEmitter<Say> for Terminal {}

impl Terminal {
    fn new(id: String, cx: &mut Context<Self>) -> Self {
        Self {
            id,
            engine: terminal::Terminal::new(Size { columns: 80, lines: 24 }),
            focus: cx.focus_handle(),
            room: None,
            origin: Point::default(),
            cell: px(7.),
            selecting: false,
            scrolled: 0.,
            rise: 0.,
            glides: 0.,
            zoom: 1.,
            size: TEXT,
            tall: 1.42,
            is_dark: false,
            blinks: false,
            composing: String::new(),
            pointed: None,
            had_focus: false,
            pictures: HashMap::new(),
            pixels: (0, 0),
            pieces: 0,
            finding: None,
            sized_for: None,
            glanced_at: false,
            is_known: false,
            slides: Rc::new(RefCell::new([Glide::calm(0.), Glide::calm(0.)])),
            together: 0,
        }
    }

    fn take(&mut self, frame: &Value, cx: &mut Context<Self>) {
        if frame["type"] == "terminal_size" {
            let read = |key: &str| frame[key].as_u64().map(|n| n as usize);
            self.sized_for = frame["by"].as_str().map(str::to_owned);
            if let Some((columns, lines)) = read("columns").zip(read("lines")) {
                self.engine.resize(Size { columns, lines });
            }
        } else if frame["type"] == "terminal_image" {
            let picture = frame["picture"].as_str().unwrap_or_default().to_owned();
            let data = frame["data"].as_str().unwrap_or_default().to_owned();
            let ready = cx.background_executor().spawn(async move { decode_picture(&data, (1600., 1600.)) });
            return cx
                .spawn(async move |this, cx| {
                    let ready = ready.await;
                    this.update(cx, |this, cx| {
                        this.pictures.insert(picture, ready);
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
        } else {
            self.pieces += 1;
            if let Some(text) = self.engine.output(frame) {
                match cx.global::<crate::prefs::Prefs>().terminals_copy {
                    true => cx.write_to_clipboard(ClipboardItem::new_string(text)),
                    // The text goes with it, so that it can still be offered.
                    false => cx.emit(Say(json!({"type": "wants_to_copy", "text": text}))),
                }
            }
            cx.emit(Say(json!({"type": "terminal_got", "terminal": self.id})));
        }
        cx.notify();
    }

    fn write(&self, bytes: &[u8], cx: &mut Context<Self>) {
        cx.emit(Say(terminal::input(&self.id, bytes)));
    }

    /// What is typed, which others may get as well.
    fn type_in(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        if self.engine.typed(bytes) {
            cx.notify();
        }
        let mut say = terminal::input(&self.id, bytes);
        say["typed"] = true.into();
        cx.emit(Say(say));
    }

    fn paste_in(&self, text: &str, cx: &mut Context<Self>) {
        let mut say = terminal::input(&self.id, &self.engine.pasted(text));
        // Another one may want it marked in another way.
        say["pasted"] = text.into();
        cx.emit(Say(say));
    }

    fn is_finding(&self, window: &Window, cx: &App) -> bool {
        self.finding.as_ref().is_some_and(|field| field.read(cx).focus_handle(cx).is_focused(window))
    }

    fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.focus.is_focused(window) || self.is_finding(window, cx)
    }

    fn picture(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        if let Some(known) = self.pictures.get(id) {
            return known.clone();
        }
        self.pictures.insert(id.to_owned(), None);
        cx.emit(Say(json!({"type": "terminal_image", "terminal": self.id, "picture": id})));
        None
    }

    /// Many come and go when a program shows films; those out of sight are asked for again.
    fn drop_pictures(&mut self, screen: &Screen, window: &mut Window, cx: &mut Context<Self>) {
        const KEPT: usize = 24;
        if self.pictures.len() > KEPT.max(screen.pictures.len() * 2) {
            let gone = self.pictures.extract_if(|id, _| !screen.pictures.iter().any(|one| one.id == *id));
            for picture in gone.filter_map(|(_, picture)| picture).collect::<Vec<_>>() {
                cx.drop_image(picture, Some(window));
            }
        }
    }

    fn show_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.finding.get_or_insert_with(|| {
            let field = cx.new(|cx| TextInput::new("Find in terminal", "", cx));
            cx.subscribe_in(&field, window, |this, field, event, window, cx| {
                match event {
                    InputEvent::Changed => {
                        let words = field.read(cx).text().to_owned();
                        this.engine.find(&words);
                    }
                    // It starts at the latest, so that goes on to earlier ones.
                    InputEvent::Submit | InputEvent::Up => this.engine.step_found(-1),
                    InputEvent::Down => this.engine.step_found(1),
                    InputEvent::Cancel => this.close_find(window, cx),
                    InputEvent::Tab => {}
                }
                cx.notify();
            })
            .detach();
            field
        });
        window.focus(&field.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finding = None;
        self.engine.find("");
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn render_find(&self, theme: Theme, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let field = self.finding.clone()?;
        let step = |id: &'static str, icon: &'static str, by: isize, cx: &mut Context<Self>| {
            ui::icon_button(id, icon, &theme).size(px(22.)).on_click(cx.listener(move |this, _, _, cx| {
                this.engine.step_found(by);
                cx.notify();
            }))
        };
        let bar =
            div().absolute().top(px(6.)).right(px(10.)).w(px(270.)).max_w_full().h(ui::row(32.)).pl(px(10.)).pr(px(4.));
        let bar = bar
            .flex()
            .items_center()
            .gap(px(2.))
            .occlude()
            .glass(Glass::Menu, 10., &theme)
            .text_size(ui::words(12.5))
            .line_height(ui::words(18.))
            .text_color(theme.text)
            .child(ui::icon("search", &theme).size(px(12.)))
            .child(div().flex_1().min_w_0().px(px(5.)).child(field))
            .child(
                div()
                    .flex_none()
                    .pr(px(3.))
                    .text_size(ui::words(11.5))
                    .text_color(theme.faint)
                    .child(self.engine.found_says()),
            )
            .child(step("found-up", "up", -1, cx))
            .child(step("found-down", "down", 1, cx))
            .child(
                ui::icon_button("found-close", "close", &theme)
                    .size(px(22.))
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            );
        Some(bar)
    }

    fn clear(&self, reset: bool, cx: &mut Context<Self>) {
        cx.emit(Say(json!({"type": "terminal_clear", "terminal": self.id, "reset": reset})));
    }

    fn fit(&mut self, bounds: Bounds<Pixels>, cell: Pixels, cx: &mut Context<Self>) {
        self.origin = bounds.origin;
        self.cell = cell;
        if self.glanced_at {
            if !std::mem::replace(&mut self.is_known, true) {
                cx.emit(Say(json!({"type": "terminal_view", "terminal": self.id})));
            }
            return;
        }
        // It has the size it will have, however small it is drawn.
        if self.zoom != 1. && self.room.is_some() {
            return;
        }
        let bounds = Bounds::new(bounds.origin, bounds.size / self.zoom);
        let room = Size {
            columns: (bounds.size.width / cell).floor().max(8.) as usize,
            lines: (bounds.size.height / px(line(self.size, self.tall))).floor().max(2.) as usize,
        };
        if self.room != Some(room) {
            let kind = if self.room.is_none() { "terminal_view" } else { "terminal_resize" };
            self.room = Some(room);
            self.is_known = true;
            self.claim(kind, cx);
        }
    }

    /// Makes the terminal as large as there is room for here.
    fn claim(&mut self, kind: &str, cx: &mut Context<Self>) {
        let Some(room) = self.room else { return };
        self.engine.resize(room);
        let (columns, lines) = (room.columns, room.lines);
        let cell = [self.pixels.0, self.pixels.1];
        cx.emit(Say(json!({"type": kind, "terminal": self.id, "columns": columns, "lines": lines, "cell": cell})));
    }

    fn cell_at(&self, position: Point<Pixels>) -> (Cell, Half) {
        let at = position - self.origin;
        let size = self.engine.size();
        let column = (at.x / self.cell).max(0.);
        let line = ((at.y / px(line(self.size, self.tall)) + self.rise).max(0.) as usize).min(size.lines);
        let side = if column.fract() < 0.5 { Half::Left } else { Half::Right };
        let offset = self.engine.term.grid().display_offset() as i32;
        (Cell::new(Line(line as i32 - offset), Column((column as usize).min(size.columns - 1))), side)
    }

    /// Tells the program what the mouse did, if it wants to know. With Shift it is always for selecting.
    fn mouse_goes(
        &mut self,
        press: Press,
        button: Option<MouseButton>,
        at: Point<Pixels>,
        held: gpui::Modifiers,
        cx: &mut Context<Self>,
    ) -> bool {
        if held.shift || !self.engine.takes_mouse() || self.engine.is_in_copy_mode() {
            return false;
        }
        let (cell, _) = self.cell_at(at);
        let line = (cell.line.0 + self.engine.term.grid().display_offset() as i32).max(0) as usize;
        let button = button.and_then(|button| match button {
            MouseButton::Left => Some(0),
            MouseButton::Middle => Some(1),
            MouseButton::Right => Some(2),
            _ => None,
        });
        // Only from cell to cell, not for every point.
        let place = Some((line, cell.column.0));
        if press == Press::Move && std::mem::replace(&mut self.pointed, place) == place {
            return true;
        }
        self.pointed = place;
        let (alt, control) = (held.alt, held.control);
        let mouse = Mouse { press, button, line, column: cell.column.0, shift: false, alt, control };
        if let Some(bytes) = self.engine.mouse(&mouse) {
            self.write(&bytes, cx);
        }
        true
    }

    fn other_button(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        crate::mac::take_keyboard(window);
        window.focus(&self.focus, cx);
        self.mouse_goes(Press::Down, Some(event.button), event.position, event.modifiers, cx);
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        crate::mac::take_keyboard(window);
        window.focus(&self.focus, cx);
        cx.stop_propagation();
        let (cell, side) = self.cell_at(event.position);
        let follows = if cfg!(mac) { event.modifiers.platform } else { event.modifiers.control };
        if follows && let Some((shown, lead)) = self.engine.lead_at(cell) {
            match lead {
                Lead::Web(target) => crate::follow::follow(&shown, &target, window, cx),
                Lead::File(path, line) => {
                    cx.emit(Say(json!({"type": "open_path", "path": path, "line": line, "terminal": self.id})));
                }
            }
            return;
        }
        if self.mouse_goes(Press::Down, Some(MouseButton::Left), event.position, event.modifiers, cx) {
            return;
        }
        let kind = match event.click_count {
            1 if event.modifiers.alt => SelectionType::Block,
            1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        self.engine.term.selection = Some(Selection::new(kind, cell, side));
        self.selecting = true;
        cx.notify();
    }

    /// On and off while it has the keyboard, if the user wants that.
    fn blink(&mut self, window: &Window, cx: &mut Context<Self>) {
        let wants = cx.global::<crate::prefs::Prefs>().terminal_blinks && self.focus.is_focused(window);
        if !wants {
            (self.blinks, self.is_dark) = (false, false);
            return;
        }
        if std::mem::replace(&mut self.blinks, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BLINK).await;
                let goes_on = this.update(cx, |this, cx| {
                    this.is_dark = this.blinks && !this.is_dark;
                    cx.notify();
                    this.blinks
                });
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if !self.selecting && self.mouse_goes(Press::Up, Some(event.button), event.position, event.modifiers, cx) {
            return;
        }
        if std::mem::take(&mut self.selecting)
            && cx.global::<crate::prefs::Prefs>().terminal_selects
            && let Some(text) = self.selected()
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.selecting && event.pressed_button == Some(MouseButton::Left) {
            let (cell, side) = self.cell_at(event.position);
            if let Some(selection) = &mut self.engine.term.selection {
                selection.update(cell, side);
            }
            cx.notify();
        } else if !self.selecting {
            self.mouse_goes(Press::Move, event.pressed_button, event.position, event.modifiers, cx);
        }
    }

    fn scroll_by(&mut self, lines: f32) {
        use alacritty_terminal::grid::Dimensions as _;
        let grid = self.engine.term.grid();
        let (now, most) = (grid.display_offset() as i32, grid.history_size() as f32);
        let to = (now as f32 - self.rise + lines).clamp(0., most);
        // The line that is only partly in sight is the first one.
        let whole = to.ceil();
        self.rise = if whole - to < 0.02 { 0. } else { whole - to };
        self.engine.term.scroll_display(Scroll::Delta(whole as i32 - now));
    }

    /// A part of what the wheel asked for, with every frame.
    fn glide(&mut self, window: &mut Window) {
        if self.glides == 0. {
            return;
        }
        let step = if self.glides.abs() < 0.05 { self.glides } else { self.glides * 0.3 };
        self.glides -= step;
        self.scroll_by(step);
        if self.glides != 0. {
            window.request_animation_frame();
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let by = f32::from(event.delta.pixel_delta(px(line(self.size, self.tall))).y) / line(self.size, self.tall);
        if !self.engine.is_full_screen() && (!self.engine.takes_mouse() || event.modifiers.shift) {
            // Fingers lead it themselves; a wheel goes in steps, which are made smooth.
            match event.delta {
                gpui::ScrollDelta::Lines(_) if !cx.reduce_motion() => self.glides += by,
                _ => {
                    self.glides = 0.;
                    self.scroll_by(by);
                }
            }
            return cx.notify();
        }
        self.scrolled += by;
        let lines = self.scrolled.trunc();
        self.scrolled -= lines;
        if lines == 0. {
            return;
        }
        if self.engine.takes_mouse() && !event.modifiers.shift {
            let press = if lines > 0. { Press::WheelUp } else { Press::WheelDown };
            for _ in 0..lines.abs() as usize {
                self.mouse_goes(press, None, event.position, event.modifiers, cx);
            }
            return;
        }
        // Full-screen programs scroll by themselves, with the arrow keys.
        if self.engine.is_full_screen() {
            let key = if lines > 0. { "\x1bOA" } else { "\x1bOB" };
            self.write(key.repeat(lines.abs() as usize).as_bytes(), cx);
        }
    }

    pub fn selected(&self) -> Option<String> {
        self.engine.term.selection_to_string().filter(|text| !text.trim().is_empty())
    }

    /// With its colors, for what can take them: mails, documents, slides.
    fn copy_colored(&self, window: &Window, cx: &mut Context<Self>) {
        let theme = Theme::new(window.appearance());
        let look = Looks::of(&theme, cx).cloned();
        let color = |ink| {
            let color = gpui::Rgba::from(paint(ink, &theme, look.as_ref()));
            let part = |n: f32| (n * 255.).round() as u32;
            part(color.r) << 16 | part(color.g) << 8 | part(color.b)
        };
        if let Some((text, html)) = self.selected().zip(self.engine.selected_html(color)) {
            let is_done = crate::mac::copy_html(&text, &html);
            if !is_done {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            cx.emit(Say(json!({"type": "copied", "plain": !is_done})));
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        if let Some(text) = self.selected() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            cx.emit(Say(json!({"type": "copied"})));
        }
    }

    /// Lines that would run at once, or a lot of text, are asked about first.
    fn paste_text(&self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let lines = text.trim_end_matches(['\r', '\n']).lines().count();
        let runs = !self.engine.marks_pastes() && (lines > 1 || text.ends_with('\n'));
        if !runs && text.len() < A_LOT {
            return self.paste_in(&text, cx);
        }
        let question = match runs {
            true if lines > 1 => format!("Paste {lines} lines? Each one runs at once"),
            true => "Paste this line? It runs at once".to_owned(),
            false => format!("Paste {} KB of text?", text.len() / 1000),
        };
        let start: String = text.chars().take(300).collect();
        let more = if start.len() < text.len() { "…" } else { "" };
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            &question,
            Some(&format!("{start}{more}")),
            &["Paste", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await == Ok(0) {
                this.update(cx, |this, cx| this.paste_in(&text, cx)).ok();
            }
        })
        .detach();
    }

    fn paste(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else { return };
        let files = item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(paths) => Some(paths.paths()),
            _ => None,
        });
        if let Some(files) = files {
            return self.paste_in(&quoted(files), cx);
        }
        if let Some(text) = item.text().filter(|text| !text.is_empty()) {
            return self.paste_text(text, window, cx);
        }
        for entry in item.into_entries() {
            let ClipboardEntry::Image(image) = entry else { continue };
            match crate::workspace::image_attachment("Pasted image", image.format, image.bytes) {
                Ok(picture) => cx.emit(Say(self.engine.picture(&self.id, picture.mime, &picture.data))),
                Err(why) => {
                    cx.emit(Say(json!({"type": "problem", "text": format!("Could not paste the image: {why}")})))
                }
            }
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let held = event.keystroke.modifiers;
        // What an input method is still putting together is for it.
        if !self.composing.is_empty() {
            return;
        }
        let is_letter = event.keystroke.key.chars().count() == 1 || event.keystroke.key == "space";
        // Option types other letters, unless the user wants it to be Alt.
        let alt = held.alt && (!is_letter || cx.global::<Prefs>().terminal_alt);
        let key = Key {
            name: event.keystroke.key.clone(),
            text: event.keystroke.key_char.clone(),
            shift: held.shift,
            alt,
            control: held.control,
            command: held.platform,
        };
        if self.engine.is_in_copy_mode() {
            // The app keeps its own shortcuts.
            if key.command {
                return;
            }
            if let tive_core::copy_mode::Did::Copied(text) = self.engine.copy_mode_key(&key) {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                cx.emit(Say(json!({"type": "copied"})));
            }
            cx.stop_propagation();
            return cx.notify();
        }
        if key.command && !key.alt && matches!(&*key.name, "up" | "down") && !self.engine.is_full_screen() {
            self.engine.go_to_command(key.name == "up");
            cx.stop_propagation();
            return cx.notify();
        }
        let page = match (&*key.name, key.shift, key.command) {
            ("pageup", true, false) | ("pageup", false, true) => Some(Scroll::PageUp),
            ("pagedown", true, false) | ("pagedown", false, true) => Some(Scroll::PageDown),
            ("home", _, true) => Some(Scroll::Top),
            ("end", _, true) => Some(Scroll::Bottom),
            _ => None,
        };
        if let Some(page) = page.filter(|_| !self.engine.is_full_screen()) {
            self.engine.term.scroll_display(page);
            (self.rise, self.glides) = (0., 0.);
            cx.stop_propagation();
            return cx.notify();
        }
        // Text comes by way of the system, which knows all keyboards and may put letters together first.
        let is_text = is_letter && !alt && !key.control && !key.command;
        if is_text && !self.engine.tells_all_keys() {
            return;
        }
        if let Some(bytes) = self.engine.key(&key) {
            self.typed(&bytes, cx);
            cx.stop_propagation();
        }
    }

    /// Something is typed here, by whoever.
    fn typed(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        {
            // Whoever types has it in their size.
            if self.room.is_some_and(|room| room != self.engine.size()) {
                self.claim("terminal_resize", cx);
            }
            self.engine.term.selection = None;
            self.engine.term.scroll_display(Scroll::Bottom);
            self.rise = 0.;
            self.type_in(bytes, cx);
            cx.notify();
        }
    }
}

/// The keyboard of the system types here, with all it knows: other scripts, accents, dictation.
impl gpui::EntityInputHandler for Terminal {
    fn text_for_range(
        &mut self,
        _: std::ops::Range<usize>,
        _: &mut Option<std::ops::Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<gpui::UTF16Selection> {
        let end = self.composing.encode_utf16().count();
        Some(gpui::UTF16Selection { range: end..end, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<std::ops::Range<usize>> {
        (!self.composing.is_empty()).then(|| 0..self.composing.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composing.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<std::ops::Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composing.clear();
        if !text.is_empty() && !self.engine.is_in_copy_mode() {
            self.typed(text.as_bytes(), cx);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<std::ops::Range<usize>>,
        text: &str,
        _: Option<std::ops::Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composing = text.to_owned();
        cx.notify();
    }

    /// Where the choices of an input method are shown.
    fn bounds_for_range(
        &mut self,
        _: std::ops::Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (line, column, _) = self.engine.screen().cursor?;
        let tall = px(crate::terminal::line(self.size, self.tall));
        Some(Bounds::new(bounds.origin + point(self.cell * column as f32, tall * line as f32), size(self.cell, tall)))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}

impl Focusable for Terminal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Terminal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(window.appearance());
        if self.finding.is_some() {
            self.engine.look_again();
        }
        self.glide(window);
        // At the end there is nothing below, and so no part of a line.
        if self.engine.term.grid().display_offset() == 0 {
            self.rise = 0.;
        }
        let rise = self.rise;
        let mut screen = self.engine.screen_and_below(usize::from(rise > 0.));
        self.blink(window, cx);
        // What is not here yet is asked for once.
        let pictures: Vec<_> = screen.pictures.iter().map(|one| self.picture(&one.id, cx)).collect();
        self.drop_pictures(&screen, window, cx);
        if self.is_dark {
            screen.cursor = None;
        }
        let focused = self.focus.is_focused(window);
        if std::mem::replace(&mut self.had_focus, focused) != focused
            && let Some(bytes) = self.engine.focus(focused)
        {
            self.write(bytes, cx);
        }
        let composing = self.composing.clone();
        let is_low = screen.cursor.is_some_and(|(line, ..)| line * 2 >= self.engine.size().lines);
        let says = self.engine.is_in_copy_mode().then(|| (self.engine.copy_mode_says(), is_low));
        let (entity, zoom) = (cx.entity(), self.zoom);
        let (input, focus) = (entity.clone(), self.focus.clone());
        let find = self.render_find(theme, cx);
        let slides = self.slides.clone();
        let (full, size) = (self.engine.is_full_screen(), self.engine.size());
        let columns_and_lines = (size.columns, size.lines);
        let together = (self.together > 1).then(|| {
            div()
                .absolute()
                .bottom(px(8.))
                .right(px(10.))
                .px(px(9.))
                .py(px(3.))
                .glass(Glass::Menu, 9., &theme)
                .text_size(ui::words(12.))
                .text_color(theme.accent)
                .child(tr(format!("Typing in {} terminals", self.together)))
        });
        let is_other = !self.glanced_at && self.room.is_some_and(|room| room != self.engine.size());
        let sized = self.sized_for.clone().filter(|_| is_other && self.zoom == 1.).map(|name| {
            div()
                .id("take-size")
                .absolute()
                .top(px(8.))
                .right(px(10.))
                .px(px(9.))
                .py(px(3.))
                .occlude()
                .cursor_pointer()
                .glass(Glass::Menu, 9., &theme)
                .text_size(ui::words(12.))
                .text_color(theme.text)
                .child(tr(format!("As large as on {name}. Use it here")))
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.emit(Say(json!({"type": "terminal_take", "terminal": this.id})));
                }))
        });
        let screen_of = div()
            .size_full()
            .overflow_hidden()
            .px(px(PADDING * zoom))
            .pb(px(PADDING * zoom))
            .key_context("Terminal")
            .id("screen")
            .role(gpui::Role::Terminal)
            .aria_label("Terminal")
            .when(window.is_a11y_active(), |d| d.aria_value(self.engine.in_sight()))
            .children(Looks::of(&theme, cx).map(|look| {
                let behind = div().absolute().inset_0().bg(rgb(look.background));
                // Of a card, whose corners are round.
                behind.when(cx.global::<Prefs>().block_gap > 0., |d| d.rounded(px(crate::workspace::RADIUS - 1.)))
            }))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, _, cx| this.key_down(event, cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &CopyColored, window, cx| this.copy_colored(window, cx)))
            .on_action(cx.listener(|this, _: &Paste, window, cx| this.paste(window, cx)))
            .on_action(cx.listener(|this, _: &crate::keys::SelectAll, _, cx| {
                this.engine.select_all();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &crate::keys::CopyMode, _, cx| {
                this.engine.toggle_copy_mode();
                cx.notify();
            }))
            .relative()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(|this, event, _, cx| this.mouse_move(event, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::other_button))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::other_button))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, event, _, cx| this.mouse_up(event, cx)))
            .on_mouse_up(MouseButton::Right, cx.listener(|this, event, _, cx| this.mouse_up(event, cx)))
            .on_mouse_up(MouseButton::Middle, cx.listener(|this, event, _, cx| this.mouse_up(event, cx)))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event, _, cx| {
                    if this.selecting {
                        this.mouse_up(event, cx);
                    }
                }),
            )
            .on_scroll(cx.listener(|this, event, _, cx| this.scroll(event, cx)))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let system = window.text_system();
                        let prefs = cx.global::<crate::prefs::Prefs>();
                        let (size, tall) = (prefs.terminal_size(), prefs.terminal_line);
                        let id = system.resolve_font(&face_of(prefs));
                        let cell = system.advance(id, px(size), 'm').map_or(px(7.), |advance| advance.width);
                        let scale = window.scale_factor();
                        let cell = (cell + px(prefs.terminal_spacing)).max(px(2.));
                        entity.update(cx, |this, cx| {
                            (this.size, this.tall) = (size, tall);
                            let pixels = |n: f32| (n * scale).round() as u32;
                            this.pixels = (pixels(f32::from(cell)), pixels(line(size, tall)));
                            this.fit(bounds, cell, cx);
                        });
                        (cell, size)
                    },
                    move |bounds, (cell, size), window, cx| {
                        window.handle_input(&focus, gpui::ElementInputHandler::new(bounds, input), cx);
                        let edges = full.then_some(columns_and_lines);
                        // A line that is only partly in sight ends where the terminal does.
                        let mask = (rise > 0.).then_some(gpui::ContentMask { bounds });
                        window.with_content_mask(mask, |window| {
                            draw(
                                &screen, &pictures, &composing, bounds, cell, size, zoom, rise, focused, edges,
                                &slides, &theme, window, cx,
                            )
                        })
                    },
                )
                .size_full(),
            )
            .children(says.map(|(says, is_low)| {
                let hint = div().absolute().right(px(10.)).px(px(10.)).py(px(4.)).glass(Glass::Menu, 9., &theme);
                let hint = hint.text_size(ui::words(12.)).text_color(theme.soft).child(says);
                // Never on the line that is looked at.
                if is_low { hint.top(px(6.)) } else { hint.bottom(px(8.)) }
            }));
        // What is typed into the field is not for the terminal.
        div()
            .size_full()
            .relative()
            .on_action(cx.listener(|this, _: &FindInChat, window, cx| this.show_find(window, cx)))
            .drag_over::<gpui::ExternalPaths>(move |s, _, _, _| s.bg(theme.accent.opacity(0.1)))
            .drag_over::<DraggedFile>(move |s, _, _, _| s.bg(theme.accent.opacity(0.1)))
            .drag_over::<DraggedText>(move |s, _, _, _| s.bg(theme.accent.opacity(0.1)))
            .on_drop(cx.listener(|this, code: &DraggedText, window, cx| {
                cx.stop_propagation();
                // It is run by the user, so without the return at its end.
                this.paste_text(code.text.trim_end().to_owned(), window, cx);
                window.focus(&this.focus, cx);
            }))
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| {
                cx.stop_propagation();
                this.paste_in(&format!("{} ", quoted(paths.paths())), cx);
                window.focus(&this.focus, cx);
            }))
            .on_drop(cx.listener(|this, file: &DraggedFile, window, cx| {
                cx.stop_propagation();
                this.paste_in(&format!("{} ", quoted(std::slice::from_ref(&file.path))), cx);
                window.focus(&this.focus, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearTerminal, _, cx| this.clear(false, cx)))
            .on_action(cx.listener(|this, _: &ResetTerminal, _, cx| this.clear(true, cx)))
            .child(screen_of)
            .children(together)
            .children(sized)
            .children(find)
    }
}

#[allow(clippy::too_many_arguments)]
fn draw(
    screen: &Screen,
    pictures: &[Option<Arc<RenderImage>>],
    composing: &str,
    bounds: Bounds<Pixels>,
    cell: Pixels,
    text: f32,
    zoom: f32,
    rise: f32,
    focused: bool,
    // How many columns and lines a program has that fills it all.
    edges: Option<(usize, usize)>,
    slides: &RefCell<Slides>,
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) {
    let look = Looks::of(theme, cx).cloned();
    let prefs = cx.global::<crate::prefs::Prefs>().clone();
    let usual = face_of(&prefs);
    let (cell, height, text_size) = (cell * zoom, px(line(text, prefs.terminal_line) * zoom), px(text * zoom));
    let at = |line: usize, column: usize| bounds.origin + point(cell * column as f32, height * (line as f32 - rise));
    for (line, columns, ink) in &screen.fills {
        let mut area = Bounds::new(at(*line, columns.start), size(cell * columns.len() as f32, height));
        // A program that fills the terminal has its color up to the edge.
        if let Some((all_columns, lines)) = edges.filter(|_| matches!(ink, Ink::Named(_) | Ink::Rgb(_) | Ink::Text)) {
            let rim = px(PADDING * zoom);
            if columns.start == 0 {
                area.origin.x -= rim;
                area.size.width += rim;
            }
            if columns.end >= all_columns {
                area.size.width = bounds.right() + rim - area.origin.x;
            }
            if line + 1 == lines {
                area.size.height = bounds.bottom() + rim - area.origin.y;
            }
        }
        let mut area = fill(area, paint(*ink, theme, look.as_ref()));
        if edges.is_some_and(|(_, lines)| line + 1 == lines) && prefs.block_gap > 0. {
            let round = px(crate::workspace::RADIUS - 1.);
            area.corner_radii.bottom_left = if columns.start == 0 { round } else { px(0.) };
            area.corner_radii.bottom_right =
                if edges.is_some_and(|(all, _)| columns.end >= all) { round } else { px(0.) };
        }
        window.paint_quad(area);
    }
    let thick = px(prefs.terminal_cursor_width.clamp(1., 6.) * zoom);
    let cursor = screen.cursor.map(|(line, column, shape)| {
        let corner = match prefs.terminal_smooth && focused {
            true => {
                let mut slides = slides.borrow_mut();
                let [x, y] = &mut *slides;
                let (x, y) = (x.to(column as f32, window, cx), y.to(line as f32, window, cx));
                bounds.origin + point(cell * x, height * y)
            }
            false => at(line, column),
        };
        let shape = match &*prefs.terminal_cursor {
            "block" => Cursor::Block,
            "beam" => Cursor::Beam,
            "underline" => Cursor::Underline,
            _ => shape,
        };
        match shape {
            Cursor::Beam => Bounds::new(corner, size(thick, height)),
            Cursor::Underline => {
                let thick = thick.max(px(2.));
                Bounds::new(corner + point(px(0.), height - thick), size(cell, thick))
            }
            Cursor::Block => Bounds::new(corner, size(cell, height)),
        }
    });
    if let Some(cursor) = cursor {
        // Hollow would be usual without focus, but a shade is quieter.
        window.paint_quad(fill(cursor, {
            let own = look.as_ref().map_or(theme.accent, |look| rgb(look.cursor).into());
            if focused { own } else { theme.text.opacity(0.25) }
        }));
    }
    // What is behind each piece of text, if that is not the usual.
    let canvas = hex_of(paint(Ink::Canvas, theme, look.as_ref()));
    let mut behind = HashMap::new();
    if prefs.terminal_contrast > 1. {
        for (line, columns, ink) in &screen.fills {
            let color = hex_of(paint(*ink, theme, look.as_ref()));
            behind.extend(columns.clone().map(|column| ((*line, column), color)));
        }
    }
    for run in &screen.runs {
        let mut face = usual.clone();
        if run.bold {
            face.weight = FontWeight::BOLD;
        }
        if run.italic {
            face.style = FontStyle::Italic;
        }
        let mut color = paint(run.ink, theme, look.as_ref());
        if let Ink::Rgb(chosen) = run.ink
            && prefs.terminal_contrast > 1.
            && !run.text.starts_with(is_drawn)
        {
            let behind = behind.get(&(run.line, run.column)).copied().unwrap_or(canvas);
            color = rgb(tive_core::look::apart(chosen, behind, prefs.terminal_contrast)).into();
        }
        let color = color.opacity(if run.dim { 0.6 } else { 1. });
        let style = TextRun {
            len: run.text.len(),
            font: face,
            color,
            background_color: None,
            underline: run.underlined.then(|| UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false }),
            strikethrough: None,
        };
        let text = SharedString::from(run.text.clone());
        let line = window.text_system().shape_line(text, text_size, &[style], Some(cell));
        line.paint(at(run.line, run.column), height, TextAlign::Left, None, window, cx).ok();
    }
    // Where it will be typed, underlined as everywhere.
    if let Some((line, column, _)) = screen.cursor.filter(|_| !composing.is_empty()) {
        let color = paint(Ink::Text, theme, look.as_ref());
        let style = TextRun {
            len: composing.len(),
            font: usual.clone(),
            color,
            background_color: None,
            underline: Some(UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false }),
            strikethrough: None,
        };
        let shaped = window.text_system().shape_line(composing.to_owned().into(), text_size, &[style], None);
        let back = Bounds::new(at(line, column), size(shaped.width, height));
        window.paint_quad(fill(back, paint(Ink::Canvas, theme, look.as_ref())));
        shaped.paint(at(line, column), height, TextAlign::Left, None, window, cx).ok();
    }
    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        for (one, picture) in screen.pictures.iter().zip(pictures) {
            let Some(picture) = picture else { continue };
            let corner = bounds.origin + point(cell * one.column as f32, height * (one.line as f32 - rise));
            let room = size(cell * one.columns as f32, height * one.rows as f32);
            // As large as fits there, without being drawn out.
            let own = picture.size(0).map(|side| side.0 as f32);
            let scale = (f32::from(room.width) / own.width).min(f32::from(room.height) / own.height);
            let place = Bounds::new(corner, size(px(own.width * scale), px(own.height * scale)));
            window.paint_image(place, place, gpui::Corners::default(), picture.clone(), 0, false).ok();
        }
    });
}

/// The font of terminals as the user wants it.
fn face_of(prefs: &Prefs) -> gpui::Font {
    let mut face = font(SharedString::from(prefs.terminal_family().to_owned()));
    face.weight = FontWeight(prefs.terminal_weight.clamp(100., 900.));
    if !prefs.terminal_ligatures {
        face.features = gpui::FontFeatures::disable_ligatures();
    }
    let others: Vec<_> = prefs.terminal_fallback.split(',').map(str::trim).filter(|name| !name.is_empty()).collect();
    if !others.is_empty() {
        face.fallbacks = Some(gpui::FontFallbacks::from_fonts(others.into_iter().map(str::to_owned).collect()));
    }
    face
}

/// Lines, blocks and arrows that draw something. Their color is that of a picture, not of text.
fn is_drawn(sign: char) -> bool {
    matches!(sign, '\u{2500}'..='\u{25ff}' | '\u{2800}'..='\u{28ff}' | '\u{e0a0}'..='\u{e0d7}' | '\u{1fb00}'..='\u{1fbff}')
}

fn hex_of(color: Hsla) -> u32 {
    let color = gpui::Rgba::from(color);
    [color.r, color.g, color.b].iter().fold(0, |all, part| all << 8 | (part * 255.).round() as u32)
}

/// Where the cursor is on its way to its column and line.
type Slides = [Glide; 2];

/// The colors that the user chose for terminals, made readable. The same for all windows.
#[derive(Default)]
pub struct Looks {
    pub dark: Option<Look>,
    pub light: Option<Look>,
}

impl gpui::Global for Looks {}

impl Looks {
    fn of<'a>(theme: &Theme, cx: &'a App) -> Option<&'a Look> {
        let looks = cx.try_global::<Self>()?;
        if theme.dark { looks.dark.as_ref() } else { looks.light.as_ref() }
    }
}

fn paint(ink: Ink, theme: &Theme, look: Option<&Look>) -> Hsla {
    if let Some(look) = look {
        let color = match ink {
            Ink::Hit => return gpui::Hsla::from(rgb(look.ansi[3])).opacity(0.35),
            Ink::Shown => return gpui::Hsla::from(rgb(look.ansi[3])).opacity(0.6),
            Ink::Text => look.foreground,
            Ink::Canvas => look.background,
            Ink::Selection => look.selection,
            Ink::Named(index) => look.ansi[usize::from(index & 15)],
            Ink::Rgb(color) => color,
        };
        return rgb(color).into();
    }
    // The same in `Terminal.kt`.
    const DARK: [u32; 16] = [
        0x3a3a3f, 0xff7b7b, 0x5fd38d, 0xf2c55c, 0x6ea8ff, 0xc792ea, 0x5ccfe6, 0xd0d0d6, 0x6b6b73, 0xff9a9a, 0x86e3aa,
        0xffd98a, 0x94c0ff, 0xdab0f5, 0x8ae0f0, 0xffffff,
    ];
    const LIGHT: [u32; 16] = [
        0x1d1d1f, 0xc4343a, 0x1a7f45, 0x946200, 0x0a5fd6, 0x8a3fc0, 0x0b7a8a, 0x8a8a90, 0x5a5a60, 0xd9484e, 0x23945a,
        0xa87300, 0x2f7bea, 0x9f58d2, 0x18909f, 0x3a3a3f,
    ];
    match ink {
        Ink::Text => theme.text,
        Ink::Canvas => theme.canvas,
        Ink::Selection => theme.selection,
        Ink::Hit => paint(Ink::Named(3), theme, None).opacity(0.3),
        Ink::Shown => paint(Ink::Named(3), theme, None).opacity(0.55),
        Ink::Named(index) => rgb(if theme.dark { DARK } else { LIGHT }[usize::from(index & 15)]).into(),
        Ink::Rgb(color) => rgb(color).into(),
    }
}

/// Which terminals this window has looked at, and which it shows.
#[derive(Default)]
pub struct Terminals {
    all: HashMap<String, Entity<Terminal>>,
    /// The one last looked at, by folder.
    chosen: HashMap<String, String>,
    /// All that were looked at, the last one at the end.
    recent: Vec<String>,
    strip: ui::Strip,
    /// The bridge has said which there are.
    pub listed: bool,
    /// A first one was asked for, for this folder.
    starting: Option<String>,
    /// It gets the keyboard once it is there.
    pub wants_keyboard: bool,
    /// The same for one that is a block of its own.
    wants_shell: Option<String>,
    /// The next one that starts becomes a block: beside or behind another, if any.
    place_next: Option<(Option<String>, Option<Side>)>,
    /// And floats there at once.
    floats_next: bool,
    /// The terminals in sight.
    moving: HashMap<String, Moving>,
    placed: Vec<Placed>,
    leaving: Vec<Leaving>,
    /// How much of the space around cards there is; none for a single terminal.
    cards: Glide,
    carded: f32,
    edges: Vec<Edge>,
    /// Another tab comes into sight, from this side.
    turning: Glide,
    side: f32,
    turned: f32,
    /// All of the room, as it was drawn.
    room: Rc<Slot<Bounds<Pixels>>>,
    dragging: Option<Edge>,
    /// What is typed in one of these goes to all of them.
    together: Vec<String>,
}

impl Terminals {
    fn choose(&mut self, folder: String, id: String) {
        self.recent.retain(|other| *other != id);
        self.recent.push(id.clone());
        self.chosen.insert(folder, id);
    }

    /// Of these, the one last looked at, or else the newest.
    fn latest<'a>(&self, among: &[&'a str]) -> Option<&'a str> {
        let known = self.recent.iter().rev().find_map(|id| among.iter().find(|other| *other == id));
        known.or(among.last()).copied()
    }
}

impl Workspace {
    /// The settings were told; terminals may look different now.
    pub fn looks_told(&mut self, cx: &mut Context<Self>) {
        let replica = &self.transcript.read(cx).replica;
        let ready = |look: &Option<Look>| look.as_ref().map(Look::made_readable);
        let looks = Looks { dark: ready(&replica.look_dark), light: ready(&replica.look_light) };
        crate::looks::show_everywhere(cx.global::<Prefs>().looks_everywhere, &looks);
        cx.set_global(looks);
        self.terminals.all.values().for_each(|terminal| terminal.update(cx, |_, cx| cx.notify()));
        cx.notify();
    }

    fn shows_terminal(&self) -> bool {
        self.shows_tool(Tool::Terminal)
    }

    pub fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Chat;
        let focused = self.terminal(cx).is_some_and(|t| t.read(cx).focus.is_focused(window));
        // From elsewhere, the shortcut first brings the keyboard there.
        if focused {
            return self.hide_tool(Tool::Terminal, window, cx);
        }
        self.show_below(cx);
        self.show_terminal();
        cx.notify();
    }

    /// Below the chat, unless terminals are somewhere already.
    fn show_below(&mut self, cx: &mut Context<Self>) {
        let share = cx.global::<Prefs>().terminal_height / self.blocks.room().h.max(1.);
        self.blocks.show_below(Tool::Terminal, self.active, share.clamp(0.15, 0.6));
        self.keep_layout(cx);
    }

    pub fn show_terminal(&mut self) {
        self.terminals.starting = None;
        self.terminals.wants_keyboard = true;
    }

    /// The terminal gets the keyboard back from what was over it.
    pub fn return_to_terminal(&mut self) {
        self.terminals.wants_keyboard = self.shows_terminal();
    }

    /// The bridge is gone, and what it showed with it.
    pub fn forget_terminals(&mut self) {
        self.terminals.all.clear();
        self.terminals.listed = false;
        self.terminals.starting = None;
    }

    pub fn terminals_listed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminals.listed = true;
        let replica = &self.transcript.read(cx).replica;
        let before = self.terminals.all.len();
        let gone = |id: &String| !replica.terminals.iter().any(|shell| shell.id == *id);
        // After `exit`, one goes on typing in the next one.
        let typing = |(id, t): (&String, &Entity<Terminal>)| gone(id) && t.read(cx).focus.is_focused(window);
        self.terminals.wants_keyboard |= self.terminals.all.iter().any(typing);
        self.terminals.all.retain(|id, _| replica.terminals.iter().any(|shell| shell.id == *id));
        let here = &self.terminals.all;
        self.terminals.together.retain(|id| here.contains_key(id));
        if self.terminals.together.len() == 1 {
            self.terminals.together.clear();
        }
        self.mark_together(cx);
        let replica = &self.transcript.read(cx).replica;
        // The last one is gone when someone types `exit`.
        let left: Vec<_> = replica.terminals.iter().map(|shell| shell.id.clone()).collect();
        let ended = self.terminals.all.len() < before && self.tool_shells(cx).is_empty();
        let is_gone = |id: &String| matches!(Block::parse(id), Some(Block::Shell(shell)) if !left.contains(&shell));
        let blocks: Vec<_> = self.blocks.layout.blocks().into_iter().filter(is_gone).collect();
        if !blocks.is_empty() {
            blocks.iter().for_each(|id| self.blocks.layout.remove(id));
            self.leave_empty(cx);
            self.keep_layout(cx);
            self.focus_main(window, cx);
        }
        if ended && self.shows_terminal() {
            self.blocks.layout.remove(&crate::blocks::Block::Tool(Tool::Terminal).id());
            self.keep_layout(cx);
            self.focus_main(window, cx);
        }
        cx.notify();
    }

    pub fn terminal_said(&mut self, frame: &Value, cx: &mut Context<Self>) {
        let Some(id) = frame["terminal"].as_str() else { return };
        if frame["type"] == "terminal_started" {
            if let Some((beside, side)) = self.terminals.place_next.take() {
                self.place_shell(id, beside.as_deref(), side);
                if std::mem::take(&mut self.terminals.floats_next) {
                    self.toggle_float(&Block::Shell(id.to_owned()).id(), cx);
                }
                self.focus_shell(id.to_owned());
                self.keep_layout(cx);
                return cx.notify();
            }
            if let Some(folder) = self.transcript.read(cx).replica.meta.cwd.clone() {
                self.terminals.choose(folder, id.to_owned());
                self.terminals.wants_keyboard = true;
            }
            return cx.notify();
        }
        if let Some(terminal) = self.terminals.all.get(id) {
            terminal.update(cx, |terminal, cx| terminal.take(frame, cx));
        }
    }

    /// The terminals of the project that are in the tool: those that are blocks are not.
    fn tool_shells(&self, cx: &gpui::App) -> Vec<String> {
        let layout = &self.blocks.layout;
        let shells = self.transcript.read(cx).replica.shells().map(|shell| shell.id.clone());
        shells.filter(|id| !layout.has(&Block::Shell(id.clone()).id())).collect()
    }

    /// A program has something to tell. It is shown here until the user allows that it is a
    /// notice of the system, as anything that is printed can ask for one.
    pub fn program_tells(&mut self, frame: &Value, window: &Window, cx: &mut Context<Self>) {
        let read = |key: &str| frame[key].as_str().unwrap_or_default().to_owned();
        let (id, name, title, text) = (read("terminal"), read("name"), read("title"), read("text"));
        let is_used = self.terminals.all.get(&id).is_some_and(|t| t.read(cx).focus.is_focused(window));
        if is_used && window.is_window_active() {
            return;
        }
        let said = [&*title, &*text].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(": ");
        if frame["allowed"] == true {
            let (title, text) = if title.is_empty() { (name, text) } else { (format!("{name}: {title}"), text) };
            return self.tell(true, format!("{NOTICE}{id}"), title, text, None, cx);
        }
        self.show_toast_allow(format!("{name} says: {said}"), cx);
    }

    /// From its notice to the terminal, in the project it belongs to.
    pub fn go_to_terminal(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let replica = &self.transcript.read(cx).replica;
        let Some(folder) = replica.terminals.iter().find(|shell| shell.id == id).map(|shell| shell.folder.clone())
        else {
            return self.show_toast("That terminal is closed".into(), cx);
        };
        if replica.meta.cwd.as_ref() != Some(&folder) {
            let chat = replica.sessions.iter().filter(|chat| chat.cwd.as_ref() == Some(&folder));
            if let Some(sid) = chat.max_by_key(|chat| chat.mtime as i64).map(|chat| chat.sid.clone()) {
                self.open(&sid, window, cx);
            }
            // Its layout comes from the bridge.
            self.terminals.choose(folder, id.to_owned());
            self.show_below(cx);
            return self.show_terminal();
        }
        let block = Block::Shell(id.to_owned()).id();
        match self.blocks.layout.has(&block) {
            true => self.choose_block(&block, window, cx),
            false => self.open_terminal(id, cx),
        }
    }

    /// A path that a program printed: from the folder its shell is in, or that of the project.
    fn open_path_of_shell(&mut self, command: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let path = command["path"].as_str().unwrap_or_default();
        let replica = &self.transcript.read(cx).replica;
        let shell = replica.terminals.iter().find(|shell| command["terminal"] == *shell.id);
        let at = shell.and_then(|shell| shell.at.clone()).filter(|_| !path.starts_with(['/', '~']));
        let path = at.map_or_else(|| path.to_owned(), |at| format!("{}/{path}", at.trim_end_matches('/')));
        let line = command["line"].as_u64().map(|line| line as usize);
        self.open_path_at(&path, line, window, cx);
    }

    /// The one with the keyboard, wherever it is.
    pub fn terminal_in_use(&self, window: &Window, cx: &Context<Self>) -> Option<String> {
        self.terminals
            .all
            .iter()
            .find(|(_, terminal)| terminal.read(cx).focus.is_focused(window))
            .map(|(id, _)| id.clone())
    }

    pub fn type_path(&mut self, id: &str, path: std::path::PathBuf, cx: &mut Context<Self>) {
        if let Some(terminal) = self.terminals.all.get(id) {
            terminal.update(cx, |terminal, cx| terminal.paste_in(&format!("{} ", quoted(&[path])), cx));
        }
    }

    pub fn return_to(&mut self, id: String) {
        self.focus_shell(id);
    }

    /// A path that is selected in the terminal in use, from where its shell is.
    pub fn selected_path(&self, window: &Window, cx: &Context<Self>) -> Option<String> {
        let id = self.terminal_in_use(window, cx)?;
        let text = self.terminals.all.get(&id)?.read(cx).selected()?;
        let text = text.trim().trim_matches(['\'', '"']);
        // Without the number of a line after it.
        let path = text.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':').to_owned();
        let path = if path.is_empty() || !text[path.len()..].starts_with(':') { text.to_owned() } else { path };
        let shell = self.transcript.read(cx).replica.terminals.iter().find(|shell| shell.id == id)?;
        let at = shell.at.as_ref().filter(|_| !path.starts_with(['/', '~']));
        let is_one = !path.is_empty() && !path.contains('\n') && path.len() < 1000;
        is_one.then(|| at.map_or(path.clone(), |at| format!("{}/{path}", at.trim_end_matches('/'))))
    }

    pub fn port_of(&self, id: &str, cx: &gpui::App) -> Option<u16> {
        let shells = &self.transcript.read(cx).replica.terminals;
        shells.iter().find(|shell| shell.id == id)?.ports.first().copied()
    }

    /// The one in sight there.
    pub fn shown_in_tool(&self, cx: &Context<Self>) -> Option<String> {
        self.chosen_terminal(cx).filter(|_| self.shows_terminal())
    }

    pub fn place_shell(&mut self, id: &str, beside: Option<&str>, side: Option<Side>) {
        match (beside.filter(|anchor| self.blocks.layout.tab().has(anchor)), side) {
            (Some(anchor), None) => {
                self.blocks.layout.place(&Block::Shell(id.to_owned()).id(), &Spot::With(anchor.to_owned()));
            }
            (beside, side) => self.blocks.show_shell(id, beside, side.unwrap_or(Side::Right), self.active),
        }
    }

    /// Starts one as a block of its own; without a side, behind the tab of that other one.
    pub fn new_shell(&mut self, beside: Option<String>, side: Option<Side>, cx: &mut Context<Self>) {
        self.terminals.place_next = Some((beside, side));
        self.command("terminal_new", json!({}), cx);
    }

    /// The next one that starts becomes a block there.
    pub fn place_next_shell(&mut self, beside: Option<String>, side: Option<Side>) {
        self.terminals.place_next = Some((beside, side));
    }

    pub fn new_floating_shell(&mut self, cx: &mut Context<Self>) {
        self.terminals.floats_next = true;
        self.new_shell(None, Some(Side::Right), cx);
    }

    /// What is in the block of a terminal.
    pub fn shell_of(&self, id: &str) -> Option<Entity<Terminal>> {
        self.terminals.all.get(id).cloned()
    }

    /// It is drawn small for a while, whether or not it was looked at before.
    pub fn glance_at_terminal(&mut self, id: &str, zoom: f32, window: &Window, cx: &mut Context<Self>) {
        self.know_terminal(id, window, cx);
        if let Some(terminal) = self.terminals.all.get(id) {
            terminal.update(cx, |terminal, _| (terminal.zoom, terminal.glanced_at) = (zoom, true));
        }
    }

    pub fn whole_terminals(&mut self, cx: &mut Context<Self>) {
        for terminal in self.terminals.all.values() {
            terminal.update(cx, |terminal, _| (terminal.zoom, terminal.glanced_at) = (1., false));
        }
    }

    /// It gets the keyboard, now or once it is there.
    pub fn focus_shell(&mut self, id: String) {
        self.terminals.wants_shell = Some(id);
    }

    /// The terminal with the keyboard, if it is a block of its own.
    pub fn shell_in_use(&self, window: &Window, cx: &Context<Self>) -> Option<String> {
        let has_keys = |id: &&String| self.terminals.all.get(*id).is_some_and(|t| t.read(cx).has_keyboard(window, cx));
        let blocks = self.blocks.layout.tab().blocks();
        let shells = blocks.iter().filter_map(|id| match Block::parse(id) {
            Some(Block::Shell(shell)) => Some(shell),
            _ => None,
        });
        let shells: Vec<_> = shells.collect();
        shells.iter().find(has_keys).cloned()
    }

    /// The id of the one to show for the open chat.
    fn chosen_terminal(&self, cx: &Context<Self>) -> Option<String> {
        let replica = &self.transcript.read(cx).replica;
        let chosen = self.terminals.chosen.get(replica.meta.cwd.as_ref()?);
        let ours = self.tool_shells(cx);
        if let Some(id) = chosen.filter(|id| ours.contains(id)) {
            return Some(id.clone());
        }
        let ours: Vec<_> = ours.iter().map(|id| &**id).collect();
        self.terminals.latest(&ours).map(str::to_owned)
    }

    /// The tabs of the project.
    fn terminal_tabs(&self, cx: &Context<Self>) -> Vec<Pane> {
        let replica = &self.transcript.read(cx).replica;
        let ours = self.tool_shells(cx);
        let mut tabs: Vec<_> = replica.terminal_tabs.iter().filter_map(|tab| among(tab, &ours)).collect();
        // From a bridge that knows of no tabs.
        if tabs.is_empty() {
            tabs.extend(ours.into_iter().map(|terminal| Pane::Shell { terminal }));
        }
        tabs
    }

    /// Which tab the chosen terminal is in.
    fn chosen_tab(&self, tabs: &[Pane], cx: &Context<Self>) -> usize {
        let chosen = self.chosen_terminal(cx).unwrap_or_default();
        tabs.iter().position(|tab| tab.shells().contains(&&*chosen)).unwrap_or(0)
    }

    pub fn split_terminal(&mut self, column: bool, window: &Window, cx: &mut Context<Self>) {
        if let Some(shell) = self.shell_in_use(window, cx) {
            let side = if column { Side::Bottom } else { Side::Right };
            return self.new_shell(Some(Block::Shell(shell).id()), Some(side), cx);
        }
        match self.chosen_terminal(cx).filter(|_| self.shows_terminal()) {
            Some(beside) => self.command("terminal_new", json!({"beside": beside, "column": column}), cx),
            None => self.show_toast("Open a terminal first".into(), cx),
        }
    }

    /// The keyboard goes to the terminal next to this one.
    fn focus_beside(&mut self, x: f32, y: f32, cx: &mut Context<Self>) -> bool {
        let chosen = self.chosen_terminal(cx);
        let middle = |[left, top, w, h]: Part| (left + w / 2., top + h / 2.);
        let Some(from) = self.terminals.placed.iter().find(|p| Some(&p.id) == chosen.as_ref()) else { return false };
        let from = middle(from.then);
        let away = self.terminals.placed.iter().filter_map(|placed| {
            let to = middle(placed.then);
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let (along, aside) = (dx * x + dy * y, (dx * y).abs() + (dy * x).abs());
            (along > 0.01).then_some((along + aside * 2., placed.id.clone()))
        });
        let next = away.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, id)| id);
        let folder = self.transcript.read(cx).replica.meta.cwd.clone();
        let next = folder.zip(next);
        next.map(|(folder, id)| self.choose_terminal(folder, id, cx)).is_some()
    }

    /// Where every terminal of the tab in sight is in this frame.
    fn place_terminals(&mut self, window: &Window, cx: &mut Context<Self>) {
        let chosen = self.chosen_terminal(cx);
        let tabs = self.terminal_tabs(cx);
        let Some(tab) = tabs.get(self.chosen_tab(&tabs, cx)) else {
            self.terminals.placed.clear();
            self.terminals.leaving.clear();
            return self.terminals.moving.clear();
        };
        let (mut shells, mut edges) = (Vec::new(), Vec::new());
        divide(tab, [0., 0., 1., 1.], &mut shells, &mut edges);
        let terminals = &mut self.terminals;
        if let Some(dragging) = terminals.dragging {
            // Until the bridge has heard of it.
            fn drag(pane: &mut Pane, to: &Edge) {
                if let Pane::Split { split, ratio, parts, .. } = pane {
                    if *split == to.split {
                        *ratio = to.ratio;
                    }
                    parts.iter_mut().for_each(|part| drag(part, to));
                }
            }
            let mut tab = tab.clone();
            drag(&mut tab, &dragging);
            (shells, edges) = (Vec::new(), Vec::new());
            divide(&tab, [0., 0., 1., 1.], &mut shells, &mut edges);
        }
        // Another tab, or another project, unless one of them was here before.
        let stays = shells.iter().any(|(id, _)| terminals.moving.contains_key(id));
        if !stays {
            if !terminals.moving.is_empty() {
                let before = |tab: &Pane| tab.shells().iter().any(|id| terminals.moving.contains_key(*id));
                let (from, to) = (tabs.iter().position(before), tabs.iter().position(|other| other == tab));
                terminals.side = if from > to { -1. } else { 1. };
                terminals.turning = Glide::from(0.);
            }
            terminals.moving.clear();
            terminals.leaving.clear();
        }
        terminals.turned = terminals.turning.to(1., window, cx);
        let still = cx.reduce_motion();
        let ended = terminals.moving.extract_if(|id, _| !shells.iter().any(|(shell, _)| shell == id));
        let ended = ended.filter_map(|(id, moving)| {
            let at = terminals.placed.iter().find(|placed| placed.id == id)?.now;
            let since = Instant::now();
            Some(Leaving { terminal: moving.terminal?, at, zoom: Glide::from(1.), since, now: (1., 1.) })
        });
        terminals.leaving.extend(ended.filter(|_| stays && !still));
        terminals.leaving.retain_mut(|leaving| {
            let opacity = 1. - leaving.since.elapsed().as_secs_f32() / GOES;
            leaving.now = (leaving.zoom.to(SMALL, window, cx), opacity);
            window.request_animation_frame();
            opacity > 0.
        });
        for leaving in &terminals.leaving {
            leaving.terminal.update(cx, |terminal, _| terminal.zoom = leaving.now.0);
        }
        // Cards from the start if that is how they first appear.
        if !stays {
            terminals.cards = Glide::default();
        }
        terminals.carded = terminals.cards.to(if shells.len() > 1 { 1. } else { 0. }, window, cx);
        terminals.placed.clear();
        for (id, then) in shells {
            let moving = terminals.moving.entry(id.clone()).or_insert_with(|| Moving {
                room: then.map(Glide::from),
                zoom: Glide::from(if stays { SMALL } else { 1. }),
                since: (stays && !still).then(Instant::now),
                lit: Glide::default(),
                terminal: None,
            });
            let mut now = then;
            for (glide, part) in moving.room.iter_mut().zip(&mut now) {
                if terminals.dragging.is_some() {
                    glide.snap(*part);
                }
                *part = glide.to(*part, window, cx);
            }
            let zoom = moving.zoom.to(1., window, cx);
            let opacity = moving.since.map_or(1., |since| (since.elapsed().as_secs_f32() / COMES).min(1.));
            if opacity < 1. {
                window.request_animation_frame();
            }
            let lit = moving.lit.to(if Some(&id) == chosen.as_ref() { 1. } else { 0. }, window, cx);
            terminals.placed.push(Placed { id, now, then, zoom, opacity, lit });
        }
        terminals.edges = edges;
    }

    pub fn terminal(&self, cx: &Context<Self>) -> Option<Entity<Terminal>> {
        self.terminals.all.get(&self.chosen_terminal(cx)?).cloned()
    }

    /// The keyboard is in the search of one.
    pub fn is_finding_in_terminal(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.terminals.all.values().any(|terminal| terminal.read(cx).is_finding(window, cx))
    }

    pub fn has_terminal_focus(&self, window: &Window, cx: &Context<Self>) -> bool {
        let has_keys = |terminal: Entity<Terminal>| terminal.read(cx).has_keyboard(window, cx);
        self.terminal(cx).is_some_and(has_keys) || self.shell_in_use(window, cx).is_some()
    }

    pub fn new_terminal(&mut self, cx: &mut Context<Self>) {
        self.command("terminal_new", json!({}), cx);
    }

    fn choose_terminal(&mut self, folder: String, id: String, cx: &mut Context<Self>) {
        self.terminals.choose(folder, id);
        self.terminals.wants_keyboard = true;
        cx.notify();
    }

    /// All terminals in sight get what is typed in one, until this is done again.
    pub fn type_in_all(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.terminals.together.is_empty() {
            self.terminals.together.clear();
            return self.mark_together(cx);
        }
        let mut shells: Vec<_> = match self.shows_terminal() {
            true => self.terminals.placed.iter().map(|placed| placed.id.clone()).collect(),
            false => Vec::new(),
        };
        shells.extend(self.blocks.layout.tab().blocks().iter().filter_map(|id| match Block::parse(id) {
            Some(Block::Shell(shell)) => Some(shell),
            _ => None,
        }));
        if shells.len() < 2 {
            return self.show_toast("There is only one terminal in this tab".into(), cx);
        }
        if !self.has_terminal_focus(window, cx) {
            self.terminals.wants_shell = shells.first().cloned();
        }
        self.terminals.together = shells;
        self.mark_together(cx);
    }

    fn mark_together(&mut self, cx: &mut Context<Self>) {
        let together = &self.terminals.together;
        for (id, terminal) in &self.terminals.all {
            let count = if together.contains(id) { together.len() } else { 0 };
            terminal.update(cx, |terminal, _| terminal.together = count);
        }
        cx.notify();
    }

    fn type_together(&mut self, command: &Value, cx: &mut Context<Self>) {
        let together = &self.terminals.together;
        let is_typed = command["typed"] == true || command["pasted"].is_string();
        if !is_typed || !together.iter().any(|id| command["terminal"] == **id) {
            return;
        }
        for id in together.clone().iter().filter(|id| command["terminal"] != ***id) {
            let mut same = command.clone();
            same["terminal"] = id.as_str().into();
            if let Some((text, terminal)) = command["pasted"].as_str().zip(self.terminals.all.get(id)) {
                same = terminal::input(id, &terminal.read(cx).engine.pasted(text));
            }
            self.request_home(same);
        }
    }

    pub fn step_terminal(&mut self, by: isize, cx: &mut Context<Self>) {
        let tabs = self.terminal_tabs(cx);
        let folder = self.transcript.read(cx).replica.meta.cwd.clone();
        let Some(folder) = folder.filter(|_| !tabs.is_empty()) else { return };
        let next = (self.chosen_tab(&tabs, cx) as isize + by).rem_euclid(tabs.len() as isize) as usize;
        if let Some(id) = tabs[next].shells().first() {
            self.choose_terminal(folder, (*id).to_owned(), cx);
        }
    }

    /// Ends one, and shows the one next to it if it was in sight.
    /// Shows one of the open chat, wherever terminals are shown.
    pub fn open_terminal(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(folder) = self.transcript.read(cx).replica.meta.cwd.clone() else { return };
        self.show_below(cx);
        self.show_terminal();
        self.choose_terminal(folder, id.to_owned(), cx);
    }

    /// What would be lost with a terminal: a program that is at work, or serves.
    fn runs_in(&self, id: &str, cx: &gpui::App) -> Option<String> {
        let shells = &self.transcript.read(cx).replica.terminals;
        let shell = shells.iter().find(|shell| shell.id == id)?;
        let works = shell.says.as_ref().is_some_and(|says| matches!(&*says.stand, "working" | "waiting"));
        let runs = shell.job.as_ref().is_some_and(|job| !job.has_ended);
        match () {
            () if !shell.ports.is_empty() => Some(format!("{} listens on port {}", shell.label(), shell.ports[0])),
            () if shell.rang => Some(format!("{} rang, and nobody looked yet", shell.label())),
            () if works || runs => Some(format!("{} is still working", shell.label())),
            () => None,
        }
    }

    /// Ends terminals as a person does, who is asked first if something still runs there.
    pub fn close_terminals(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let busy: Vec<_> = ids.iter().filter_map(|id| self.runs_in(id, cx)).collect();
        if busy.is_empty() || !cx.global::<Prefs>().asks_to_close {
            return ids.iter().for_each(|id| self.end_terminal(id, cx));
        }
        let detail = format!("{}. It ends if you do not bring it back soon.", busy.join("\n"));
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            if ids.len() > 1 { "Close these terminals?" } else { "Close this terminal?" },
            Some(&detail),
            &["Close", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await == Ok(0) {
                this.update(cx, |this, cx| ids.iter().for_each(|id| this.end_terminal(id, cx))).ok();
            }
        })
        .detach();
    }

    fn end_terminal(&mut self, id: &str, cx: &mut Context<Self>) {
        self.remember_closed(self.blocks.kept(self.active), Some(id.to_owned()), cx);
        if self.chosen_terminal(cx).as_deref() == Some(id) {
            let tabs = self.terminal_tabs(cx);
            let tab = tabs.get(self.chosen_tab(&tabs, cx)).map(Pane::shells).unwrap_or_default();
            // In the same tab, if there is another one in it.
            let mut shells = if tab.len() > 1 { tab } else { tabs.iter().flat_map(Pane::shells).collect() };
            shells.retain(|shell| *shell != id);
            let next = self.terminals.latest(&shells).map(str::to_owned);
            if let Some((folder, next)) = self.transcript.read(cx).replica.meta.cwd.clone().zip(next) {
                self.choose_terminal(folder, next, cx);
            }
        }
        self.request(json!({"type": "terminal_close", "terminal": id, "undo": true}), cx);
    }

    pub fn end_this_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.shell_in_use(window, cx).or_else(|| self.chosen_terminal(cx)) {
            self.close_terminals(vec![id], window, cx);
        }
    }

    /// Every project has terminals of its own; the first is started when shown.
    pub fn prepare_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for id in self.blocks.layout.tab().blocks() {
            if let Some(Block::Shell(shell)) = Block::parse(&id) {
                self.know_terminal(&shell, window, cx);
            }
        }
        let wanted = self.terminals.wants_shell.take_if(|id| self.terminals.all.contains_key(id));
        if let Some(terminal) = wanted.and_then(|id| self.shell_of(&id)) {
            if let Some(composer) = &self.composer {
                composer.blur();
            }
            window.focus(&terminal.read(cx).focus.clone(), cx);
        }
        if !self.shows_terminal() || !self.terminals.listed {
            return;
        }
        let Some(id) = self.chosen_terminal(cx) else {
            let replica = &self.transcript.read(cx).replica;
            let folder = replica.meta.cwd.clone().filter(|_| replica.open.is_some());
            if folder.is_some() && self.terminals.starting != folder {
                self.terminals.starting = folder;
                self.command("terminal_new", json!({}), cx);
            }
            return;
        };
        self.place_terminals(window, cx);
        let shown: Vec<_> = self.terminals.placed.iter().map(|placed| placed.id.clone()).collect();
        shown.iter().chain([&id]).for_each(|id| self.know_terminal(id, window, cx));
        self.show_prepared(id, window, cx);
    }

    /// It is drawn, and so the bridge is asked for what is in it.
    pub fn know_terminal(&mut self, id: &str, window: &Window, cx: &mut Context<Self>) {
        if self.terminals.all.contains_key(id) {
            return;
        }
        let id = id.to_owned();
        let terminal = cx.new(|cx| Terminal::new(id.clone(), cx));
        cx.subscribe_in(&terminal, window, |this, _, Say(command), window, cx| match command["type"].as_str() {
            Some("open_path") => this.open_path_of_shell(command, window, cx),
            // The setting stays for people who want this automatic.
            Some("wants_to_copy") => match command["text"].as_str() {
                Some(text) => this.show_toast_copy(
                    "A program in the terminal wanted to change the clipboard.".into(),
                    text.to_owned(),
                    cx,
                ),
                None => this.show_toast(
                    "A program in the terminal wanted to change the clipboard. Settings can allow that.".into(),
                    cx,
                ),
            },
            Some("copied") if command["plain"] == true => this.show_toast("Copied, without colours".into(), cx),
            Some("copied") => this.show_toast("Copied".into(), cx),
            Some("problem") => {
                this.show_toast(command["text"].as_str().unwrap_or_default().to_owned(), cx);
            }
            _ => {
                this.type_together(command, cx);
                this.request_home(command.clone());
            }
        })
        .detach();
        self.terminals.all.insert(id, terminal);
    }

    fn show_prepared(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let terminals = &mut self.terminals;
        for placed in &terminals.placed {
            let terminal = &terminals.all[&placed.id];
            terminal.update(cx, |terminal, _| terminal.zoom = placed.zoom);
            if let Some(moving) = terminals.moving.get_mut(&placed.id) {
                moving.terminal = Some(terminal.clone());
            }
        }
        if std::mem::take(&mut self.terminals.wants_keyboard) {
            if let Some(composer) = &self.composer {
                composer.blur();
            }
            window.focus(&self.terminals.all[&id].read(cx).focus.clone(), cx);
        }
    }

    /// The terminals of the project as tabs, and the chosen one.
    pub fn render_terminal(&self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let shells: Vec<_> = self.transcript.read(cx).replica.shells().cloned().collect();
        let panes = self.terminal_tabs(cx);
        let at = self.chosen_tab(&panes, cx);
        let folder = self.transcript.read(cx).replica.meta.cwd.clone().unwrap_or_default();
        let tabs = panes.iter().enumerate().filter_map(|(ix, pane)| {
            let ids: Vec<_> = pane.shells().into_iter().map(str::to_owned).collect();
            let first = ids.first()?.clone();
            let name = shells.iter().find(|shell| shell.id == first).map(tive_core::replica::Shell::label);
            // It rang, or says something, for which nobody has looked there yet; also one of the others there.
            let rang = shells.iter().any(|shell| shell.rang && ids[1..].contains(&shell.id));
            let of_tab = shells.iter().filter(|shell| ids.contains(&shell.id));
            let says = of_tab.filter_map(|shell| shell.says.as_ref()?.message.clone()).next();
            let renamed = first.clone();
            let name_of_tab = name.clone().unwrap_or_default();
            let close = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                this.close_terminals(ids.clone(), window, cx);
            });
            let (folder, key) = (folder.clone(), gpui::ElementId::Name(format!("terminal-{first}").into()));
            let shown = if rang { format!("• {name_of_tab}") } else { name_of_tab.clone() };
            let tab = ui::open_tab(key, shown, ix == at, "End this terminal", close, &theme);
            // Dragged out of here, it is a block of its own.
            let held = Held { id: Block::Shell(first.clone()).id(), title: name_of_tab, icon: "terminal" };
            let tab = tab.on_drag(held, |held, _, _, cx| cx.new(|_| held.clone()));
            let tab = tab.on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    this.terminals.wants_keyboard = false;
                    return this.show_palette(Kind::RenameTerminal(first.clone()), window, cx);
                }
                this.choose_terminal(folder.clone(), first.clone(), cx);
            }));
            let rename = cx.listener(move |this: &mut Self, _: &MouseDownEvent, window, cx| {
                this.show_palette(Kind::RenameTerminal(renamed.clone()), window, cx);
            });
            let tip = says.unwrap_or_else(|| "Double-click to rename".into());
            Some(tab.on_mouse_down(MouseButton::Right, rename).hint(tip))
        });
        let tabs: Vec<_> = tabs.collect();
        let terminal = self.terminal(cx);
        let selected = terminal.as_ref().and_then(|terminal| terminal.read(cx).selected());
        let bar = div()
            .flex_none()
            .h(ui::row(32.))
            .pl(px(EDGE))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(2.))
            .text_size(ui::words(12.))
            .child(ui::tabs("terminal-tabs", &self.terminals.strip, at, tabs, &theme, window, cx))
            .child(
                ui::icon_button("new-terminal", "plus", &theme)
                    .size(px(24.))
                    .flex_none()
                    .hint(crate::sidebar::tip("new-tab", cx))
                    .on_click(cx.listener(|this, _, _, cx| this.new_terminal(cx))),
            )
            .child(div().flex_1())
            .children(selected.map(|text| {
                ui::button("terminal-to-chat", "Add to message", &theme)
                    .h(ui::row(24.))
                    .text_size(ui::words(12.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.quote("From the terminal:", "", &text, window, cx);
                    }))
            }))
            .child(
                ui::icon_button("split-right", "split-right", &theme)
                    .size(px(24.))
                    .flex_none()
                    .hint(crate::sidebar::tip("split-right", cx))
                    .on_click(cx.listener(|this, _, window, cx| this.split_terminal(false, window, cx))),
            )
            .child(
                ui::icon_button("split-down", "split-down", &theme)
                    .size(px(24.))
                    .flex_none()
                    .hint(crate::sidebar::tip("split-down", cx))
                    .on_click(cx.listener(|this, _, window, cx| this.split_terminal(true, window, cx))),
            );
        let body = div().flex_1().min_h_0().relative().overflow_hidden().children(self.render_panes(theme, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &FocusLeft, window, cx| this.go_from_terminal(Side::Left, window, cx)))
            .on_action(cx.listener(|this, _: &FocusRight, window, cx| this.go_from_terminal(Side::Right, window, cx)))
            .on_action(cx.listener(|this, _: &FocusUp, window, cx| this.go_from_terminal(Side::Top, window, cx)))
            .on_action(cx.listener(|this, _: &FocusDown, window, cx| this.go_from_terminal(Side::Bottom, window, cx)))
            .child(bar)
            .child(body)
            .into_any_element()
    }

    /// To the terminal beside this one, or else to the block beside them all.
    fn go_from_terminal(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = match side {
            Side::Left => (-1., 0.),
            Side::Right => (1., 0.),
            Side::Top => (0., -1.),
            Side::Bottom => (0., 1.),
        };
        if !self.focus_beside(x, y, cx) {
            self.go_beside(side, window, cx);
        }
    }

    /// The terminals of the chosen tab, each on a card of its own if there are
    /// several, and what is between them.
    fn render_panes(&self, theme: Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let terminals = &self.terminals;
        let (measured, page) = (terminals.room.clone(), cx.entity().downgrade());
        let measure = canvas(
            move |bounds, window, _| {
                if measured.replace(bounds).size != bounds.size {
                    window.on_next_frame(move |_, cx| drop(page.update(cx, |_, cx| cx.notify())));
                }
            },
            |_, (), _, _| {},
        );
        let room = terminals.room.get().size;
        let several = terminals.placed.len() > 1;
        // Beside each other, they and the edges of the room are equally far apart.
        let margin = APART * terminals.carded;
        let whole = (f32::from(room.width) - margin, f32::from(room.height) - margin);
        let in_points = |[x, y, w, h]: Part, margin: f32| {
            let whole = (f32::from(room.width) - margin, f32::from(room.height) - margin);
            let size = (w * whole.0 - margin, h * whole.1 - margin);
            (margin + x * whole.0, margin + y * whole.1, size.0.max(0.), size.1.max(0.))
        };
        let carded = terminals.carded;
        // What comes and goes lies on top of what makes room for it.
        let mut on_top = Vec::new();
        let folder = self.transcript.read(cx).replica.meta.cwd.clone().unwrap_or_default();
        let chosen = self.chosen_terminal(cx);
        let mut all = vec![measure.absolute().size_full().into_any_element()];
        for placed in &terminals.placed {
            let Some(terminal) = terminals.all.get(&placed.id).cloned() else { continue };
            let (x, y, w, h) = in_points(placed.now, margin);
            let zoom = placed.zoom;
            // It has its size from the start, or it would be laid out over and over.
            let (.., full_w, full_h) = in_points(placed.then, if several { APART } else { 0. });
            let turn = (1. - terminals.turned) * 18. * terminals.side;
            let is_chosen = Some(&placed.id) == chosen.as_ref();
            let (id, closed, folder) = (placed.id.clone(), placed.id.clone(), folder.clone());
            let choose = cx.listener(move |this: &mut Self, _: &MouseDownEvent, _, cx| {
                this.terminals.choose(folder.clone(), id.clone());
                cx.notify();
            });
            let close = ui::icon_button("close-pane", "close", &theme)
                .absolute()
                .top(px(5.))
                .right(px(5.))
                .size(px(20.))
                .rounded(px(6.))
                .bg(theme.popover)
                .invisible()
                .group_hover("pane", |s| s.visible())
                .hint("End this terminal")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.close_terminals(vec![closed.clone()], window, cx);
                }));
            let pane = div()
                .id(gpui::ElementId::Name(format!("pane-{}", placed.id).into()))
                .group("pane")
                .absolute()
                .left(px(x + w * (1. - zoom) / 2. + turn))
                .top(px(y + h * (1. - zoom) / 2.))
                .w(px(w * zoom))
                .h(px(h * zoom))
                .overflow_hidden()
                .opacity(placed.opacity * between(0.2, 1., terminals.turned))
                .capture_any_mouse_down(choose)
                .rounded(px(10. * carded))
                .border(px(1.))
                .border_color(theme.hairline.blend(theme.text.opacity(0.22 * placed.lit)).opacity(carded))
                .bg(if is_chosen || !several { theme.canvas } else { theme.code })
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .w(px(full_w * zoom))
                        .h(px(full_h * zoom))
                        .pt(px(if several { 8. * zoom } else { 0. }))
                        .opacity(between(1., between(0.6, 1., placed.lit), carded))
                        .child(terminal),
                )
                .when(several, |d| d.child(close));
            let pane = pane.into_any_element();
            if zoom < 1. { on_top.push(pane) } else { all.push(pane) }
        }
        for leaving in &terminals.leaving {
            let (zoom, opacity) = leaving.now;
            let (x, y, w, h) = in_points(leaving.at, APART);
            on_top.push(
                div()
                    .absolute()
                    .left(px(x + w * (1. - zoom) / 2.))
                    .top(px(y + h * (1. - zoom) / 2.))
                    .w(px(w * zoom))
                    .h(px(h * zoom))
                    .pt(px(8. * zoom))
                    .overflow_hidden()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(theme.hairline)
                    .bg(theme.canvas)
                    .opacity(opacity.max(0.))
                    .child(leaving.terminal.clone())
                    .into_any_element(),
            );
        }
        // One that is being started takes a moment.
        if terminals.placed.is_empty() && terminals.leaving.is_empty() {
            let waits = div().absolute().inset_0().flex().items_center().justify_center();
            all.push(waits.child(ui::working("terminal-starts", &theme)).into_any_element());
        }
        all.extend(on_top);
        for edge in &terminals.edges {
            let (edge, [x, y, w, h]) = (*edge, edge.room);
            let handle = div()
                .id(("split", edge.split))
                .absolute()
                .occlude()
                .rounded_full()
                .hover(move |s| s.bg(theme.accent.opacity(0.5)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, _| this.terminals.dragging = Some(edge)),
                );
            let handle = if edge.column {
                let top = (y + h * edge.ratio) * whole.1;
                handle
                    .left(px(margin + x * whole.0))
                    .w(px(w * whole.0 - margin))
                    .top(px(top))
                    .h(px(APART))
                    .cursor_row_resize()
            } else {
                let left = (x + w * edge.ratio) * whole.0;
                handle
                    .top(px(margin + y * whole.1))
                    .h(px(h * whole.1 - margin))
                    .left(px(left))
                    .w(px(APART))
                    .cursor_col_resize()
            };
            all.push(handle.into_any_element());
        }
        all
    }

    /// While something between terminals is dragged, all of the window listens.
    pub fn render_split_drag(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let edge = self.terminals.dragging?;
        let done = |this: &mut Self, cx: &mut Context<Self>| {
            if let Some(edge) = this.terminals.dragging {
                let say = json!({"type": "terminal_split", "split": edge.split, "ratio": edge.ratio});
                this.request(say, cx);
            }
        };
        let cover = div().absolute().inset_0().occlude();
        let cover = if edge.column { cover.cursor_row_resize() } else { cover.cursor_col_resize() };
        Some(
            cover
                .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                    // Let go outside of the window.
                    if event.pressed_button != Some(MouseButton::Left) {
                        done(this, cx);
                        this.terminals.dragging = None;
                        return cx.notify();
                    }
                    let room = this.terminals.room.get();
                    let at = event.position - room.origin;
                    let [x, y, w, h] = edge.room;
                    let ratio =
                        if edge.column { (at.y / room.size.height - y) / h } else { (at.x / room.size.width - x) / w };
                    if let Some(edge) = &mut this.terminals.dragging {
                        // The middle holds it for a moment.
                        let ratio = if (ratio - 0.5).abs() < 0.012 { 0.5 } else { ratio.clamp(0.1, 0.9) };
                        if ratio == 0.5 && edge.ratio != 0.5 {
                            crate::mac::tick();
                        }
                        edge.ratio = ratio;
                    }
                    cx.notify();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        done(this, cx);
                        // As it will come back from the bridge.
                        if let Some(edge) = this.terminals.dragging.take() {
                            this.transcript.update(cx, |t, _| t.replica.resize_split(edge.split, edge.ratio));
                        }
                        cx.notify();
                    }),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(not(windows))]
    fn paths_are_written_for_a_shell() {
        let paths = ["/a/b.txt", "/a b/$HOME/it's"].map(std::path::PathBuf::from);
        assert_eq!(super::quoted(&paths), r"/a/b.txt '/a b/$HOME/it'\''s'");
    }

    #[test]
    fn a_line_grows_with_the_text() {
        assert_eq!(super::line(12., 1.42), 17.);
        assert!(super::line(20., 1.42) > super::line(12., 1.42));
    }

    use super::{Pane, divide};
    use serde_json::json;

    #[test]
    fn the_room_is_divided_as_it_was_split() {
        let tab: Pane = serde_json::from_value(json!({"split": 1, "column": false, "ratio": 0.25, "parts": [
            {"terminal": "a"},
            {"split": 2, "column": true, "ratio": 0.5, "parts": [{"terminal": "b"}, {"terminal": "c"}]}]}))
        .unwrap();
        let (mut shells, mut edges) = (Vec::new(), Vec::new());
        divide(&tab, [0., 0., 1., 1.], &mut shells, &mut edges);
        assert_eq!(shells[0], ("a".into(), [0., 0., 0.25, 1.]));
        assert_eq!(shells[2], ("c".into(), [0.25, 0.5, 0.75, 0.5]));
        assert_eq!(edges.iter().map(|edge| edge.split).collect::<Vec<_>>(), [2, 1]);
    }
}
