//! A text field drawn by GPUI, one line or many.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, InspectorElementId, KeyBinding,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Render, SharedString, Style, TextAlign,
    TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill, point, prelude::*, px, relative,
    size,
};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::keys::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use crate::theme::Theme;

actions!(
    input,
    [
        Backspace,
        Delete,
        DeleteWord,
        DeleteToStart,
        Left,
        Right,
        WordLeft,
        WordRight,
        Home,
        End,
        SelectLeft,
        SelectRight,
        SelectHome,
        SelectEnd,
        Up,
        Down,
        Enter,
        Newline,
        Escape,
        Tab,
        DeleteWordAfter,
        DeleteToEnd,
        SelectWordLeft,
        SelectWordRight,
        SelectUp,
        SelectDown,
        First,
        Last,
        SelectFirst,
        SelectLast,
    ]
);

pub enum InputEvent {
    Changed,
    Submit,
    Cancel,
    Up,
    Down,
    Tab,
}

pub fn bind_keys(cx: &mut App) {
    let on = Some("TextInput");
    #[cfg(not(mac))]
    cx.bind_keys([
        KeyBinding::new("ctrl-backspace", DeleteWord, on),
        KeyBinding::new("ctrl-left", WordLeft, on),
        KeyBinding::new("ctrl-right", WordRight, on),
        KeyBinding::new("ctrl-delete", DeleteWordAfter, on),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, on),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, on),
        KeyBinding::new("ctrl-home", First, on),
        KeyBinding::new("ctrl-end", Last, on),
        KeyBinding::new("ctrl-shift-home", SelectFirst, on),
        KeyBinding::new("ctrl-shift-end", SelectLast, on),
    ]);
    #[cfg(mac)]
    cx.bind_keys([
        KeyBinding::new("ctrl-a", Home, on),
        KeyBinding::new("ctrl-e", End, on),
        KeyBinding::new("ctrl-b", Left, on),
        KeyBinding::new("ctrl-f", Right, on),
        KeyBinding::new("ctrl-h", Backspace, on),
        KeyBinding::new("ctrl-d", Delete, on),
        KeyBinding::new("ctrl-k", DeleteToEnd, on),
        KeyBinding::new("cmd-up", First, on),
        KeyBinding::new("cmd-down", Last, on),
        KeyBinding::new("cmd-shift-up", SelectFirst, on),
        KeyBinding::new("cmd-shift-down", SelectLast, on),
    ]);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, on),
        KeyBinding::new("shift-backspace", Backspace, on),
        KeyBinding::new("delete", Delete, on),
        KeyBinding::new("alt-backspace", DeleteWord, on),
        KeyBinding::new("alt-delete", DeleteWordAfter, on),
        KeyBinding::new("cmd-backspace", DeleteToStart, on),
        KeyBinding::new("cmd-delete", DeleteToEnd, on),
        KeyBinding::new("left", Left, on),
        KeyBinding::new("right", Right, on),
        KeyBinding::new("alt-left", WordLeft, on),
        KeyBinding::new("alt-right", WordRight, on),
        KeyBinding::new("cmd-left", Home, on),
        KeyBinding::new("home", Home, on),
        KeyBinding::new("cmd-right", End, on),
        KeyBinding::new("end", End, on),
        KeyBinding::new("shift-left", SelectLeft, on),
        KeyBinding::new("shift-right", SelectRight, on),
        KeyBinding::new("alt-shift-left", SelectWordLeft, on),
        KeyBinding::new("alt-shift-right", SelectWordRight, on),
        KeyBinding::new("shift-up", SelectUp, on),
        KeyBinding::new("shift-down", SelectDown, on),
        KeyBinding::new("shift-home", SelectHome, on),
        KeyBinding::new("shift-end", SelectEnd, on),
        KeyBinding::new("cmd-shift-left", SelectHome, on),
        KeyBinding::new("cmd-shift-right", SelectEnd, on),
        KeyBinding::new("up", Up, on),
        KeyBinding::new("down", Down, on),
        KeyBinding::new("enter", Enter, on),
        KeyBinding::new("shift-enter", Newline, on),
        KeyBinding::new("alt-enter", Newline, on),
        KeyBinding::new("escape", Escape, on),
        KeyBinding::new("tab", Tab, on),
    ]);
}

/// The text as laid out in the last frame.
struct Layout {
    /// Each line with the offset it starts at.
    lines: Vec<(usize, WrappedLine)>,
    line_height: Pixels,
    bounds: Bounds<Pixels>,
}

impl Layout {
    fn position(&self, offset: usize) -> Point<Pixels> {
        let mut top = px(0.);
        for (start, line) in &self.lines {
            if offset <= start + line.len() {
                let within = line.position_for_index(offset.saturating_sub(*start), self.line_height);
                let within = within.unwrap_or_default();
                return point(within.x, top + within.y);
            }
            top += line.size(self.line_height).height;
        }
        point(px(0.), top)
    }

    fn offset(&self, position: Point<Pixels>) -> usize {
        let mut top = px(0.);
        for (start, line) in &self.lines {
            let height = line.size(self.line_height).height;
            if position.y < top + height {
                let within = point(position.x, (position.y - top).max(px(0.)));
                return start + line.closest_index_for_position(within, self.line_height).unwrap_or_else(|ix| ix);
            }
            top += height;
        }
        self.lines.last().map_or(0, |(start, line)| start + line.len())
    }
}

/// The nearest place in `text` at or before `offset`. What was drawn last can be
/// the placeholder, or text that has changed since, so its offsets may not fit.
fn within(text: &str, offset: usize) -> usize {
    text.floor_char_boundary(offset)
}

pub struct TextInput {
    focus: FocusHandle,
    text: String,
    placeholder: SharedString,
    multiline: bool,
    /// Return is for whoever has the field, and only with shift a new line.
    sends: bool,
    /// Shown as stars, and never copied.
    secret: bool,
    /// `end` is where the cursor is, unless `reversed`.
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    layout: Option<Layout>,
    selecting: bool,
    /// Tab means something here, rather than going to the next field.
    keeps_tab: bool,
    /// The first click selects everything, to be typed over.
    selects_all: bool,
    /// What it was before and, once undone, after; with where the cursor was.
    before: Vec<(String, usize)>,
    after: Vec<(String, usize)>,
    /// Whoever has this field undoes.
    leaves_undo: bool,
    /// When it was last typed in, as words go back together.
    typed: Option<std::time::Instant>,
}

impl EventEmitter<InputEvent> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextInput {
    pub fn new(placeholder: &str, text: &str, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: text.to_owned(),
            placeholder: crate::lang::tr(placeholder.to_owned()),
            multiline: false,
            sends: false,
            secret: false,
            selected: text.len()..text.len(),
            reversed: false,
            marked: None,
            layout: None,
            selecting: false,
            keeps_tab: false,
            selects_all: false,
            before: Vec::new(),
            after: Vec::new(),
            typed: None,
            leaves_undo: false,
        }
    }

    pub fn multiline(mut self) -> Self {
        self.multiline = true;
        self
    }

    /// Several lines that return sends away.
    pub fn sending(mut self) -> Self {
        (self.multiline, self.sends) = (true, true);
        self
    }

    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    pub fn selecting_all(mut self) -> Self {
        self.selects_all = true;
        self
    }

    pub fn keeping_tab(mut self) -> Self {
        self.keeps_tab = true;
        self
    }

    pub fn set_placeholder(&mut self, placeholder: String) {
        self.placeholder = placeholder.into();
    }

    /// Remembers what it is now. Letters typed in one go are one step.
    fn remember(&mut self, adds: &str) {
        if self.leaves_undo {
            return;
        }
        let is_going_on = self.typed.is_some_and(|last| last.elapsed().as_millis() < 700);
        let is_letter = adds.chars().count() == 1 && !adds.contains(char::is_whitespace);
        self.typed = is_letter.then(std::time::Instant::now);
        self.after.clear();
        if !(is_going_on && is_letter) {
            self.before.push((self.text.clone(), self.cursor()));
            if self.before.len() > 200 {
                self.before.remove(0);
            }
        }
    }

    #[cfg(not(mac))]
    pub fn leaves_undo(mut self) -> Self {
        self.leaves_undo = true;
        self
    }

    pub fn undo(&mut self, redo: bool, cx: &mut Context<Self>) {
        if self.leaves_undo {
            return cx.propagate();
        }
        let step = if redo { self.after.pop() } else { self.before.pop() };
        let Some((text, caret)) = step else { return };
        let now = (std::mem::replace(&mut self.text, text), self.cursor());
        if redo {
            self.before.push(now)
        } else {
            self.after.push(now)
        }
        let caret = within(&self.text, caret);
        (self.selected, self.reversed, self.marked, self.typed) = (caret..caret, false, None, None);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = text.to_owned();
        self.selected = text.len()..text.len();
        self.before.clear();
        self.after.clear();
        self.marked = None;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    /// Where the cursor is.
    #[cfg(not(mac))]
    pub fn caret(&self) -> usize {
        self.cursor()
    }

    /// Other text, with the cursor somewhere in it.
    pub fn put(&mut self, text: &str, caret: usize, cx: &mut Context<Self>) {
        self.set_text(text, cx);
        self.move_to(within(text, caret), cx);
    }

    /// Chooses the next place with these words after what is chosen, or before it.
    #[cfg(any(not(mac), test))]
    pub fn choose_next(&mut self, words: &str, by: isize, cx: &mut Context<Self>) {
        let places = crate::find::places(&self.text, words);
        let next = match by > 0 {
            true => places.iter().find(|place| place.start >= self.selected.end).or(places.first()),
            false => places.iter().rev().find(|place| place.end <= self.selected.start).or(places.last()),
        };
        if let Some(next) = next {
            (self.selected, self.reversed) = (next.clone(), false);
            cx.notify();
        }
    }

    /// Only what is one of the places, and not whatever else is chosen.
    #[cfg(any(not(mac), test))]
    pub fn replace_chosen(&mut self, words: &str, with: &str, cx: &mut Context<Self>) {
        if crate::find::places(&self.text, words).contains(&self.selected) {
            self.replace(self.selected.clone(), with, cx);
        }
    }

    /// All of them at once, which is one step to undo.
    #[cfg(any(not(mac), test))]
    pub fn replace_all(&mut self, words: &str, with: &str, cx: &mut Context<Self>) {
        let places = crate::find::places(&self.text, words);
        if places.is_empty() {
            return;
        }
        let (mut text, mut at) = (String::new(), 0);
        for place in places {
            text += &self.text[at..place.start];
            text += with;
            at = place.end;
        }
        text += &self.text[at..];
        self.replace(0..self.text.len(), &text, cx);
    }

    /// How far down the cursor is, as it was drawn last.
    #[cfg(not(mac))]
    pub fn cursor_top(&self) -> Option<f32> {
        Some(f32::from(self.layout.as_ref()?.position(self.cursor()).y))
    }

    /// Of all its lines, as they were drawn last.
    #[cfg(not(mac))]
    pub fn height(&self) -> f32 {
        let layout = self.layout.iter().flat_map(|layout| layout.lines.iter().map(|(_, l)| l.size(layout.line_height)));
        layout.map(|size| f32::from(size.height)).sum()
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected = 0..self.text.len();
        self.reversed = false;
        cx.notify();
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let anchor = if self.reversed { self.selected.end } else { self.selected.start };
        self.reversed = offset < anchor;
        self.selected = anchor.min(offset)..anchor.max(offset);
        cx.notify();
    }

    fn before(&self, offset: usize) -> usize {
        self.text[..offset].grapheme_indices(true).next_back().map_or(0, |(ix, _)| ix)
    }

    fn after(&self, offset: usize) -> usize {
        self.text[offset..].graphemes(true).next().map_or(offset, |g| offset + g.len())
    }

    fn word_before(&self, offset: usize) -> usize {
        self.text[..offset].unicode_word_indices().next_back().map_or(0, |(ix, _)| ix)
    }

    fn word_after(&self, offset: usize) -> usize {
        let next = self.text[offset..].unicode_word_indices().next();
        next.map_or(self.text.len(), |(ix, word)| offset + ix + word.len())
    }

    fn line_start(&self) -> usize {
        self.text[..self.cursor()].rfind('\n').map_or(0, |ix| ix + 1)
    }

    fn line_end(&self) -> usize {
        self.text[self.cursor()..].find('\n').map_or(self.text.len(), |ix| self.cursor() + ix)
    }

    /// As if it was typed.
    pub fn put_in(&mut self, text: &str, cx: &mut Context<Self>) {
        self.replace(self.selected.clone(), text, cx);
    }

    fn replace(&mut self, range: Range<usize>, with: &str, cx: &mut Context<Self>) {
        let with = if self.multiline { with.to_owned() } else { with.replace('\n', " ") };
        // What a keyboard still composes is no step of its own.
        if self.marked.is_none() {
            self.remember(&with);
        }
        self.text.replace_range(range.clone(), &with);
        self.selected = range.start + with.len()..range.start + with.len();
        self.reversed = false;
        self.marked = None;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    /// Deletes the selection, or up to `offset` if nothing is selected.
    fn delete_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let cursor = self.cursor();
        let range =
            if self.selected.is_empty() { cursor.min(offset)..cursor.max(offset) } else { self.selected.clone() };
        if !range.is_empty() {
            self.replace(range, "", cx);
        }
    }

    fn vertical(&mut self, lines: f32, otherwise: InputEvent, cx: &mut Context<Self>) {
        if !self.multiline {
            return cx.emit(otherwise);
        }
        if let Some(offset) = self.offset_by(lines) {
            self.move_to(offset, cx);
        }
    }

    /// The place that many lines below the cursor.
    fn offset_by(&self, lines: f32) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let at = layout.position(self.cursor()) + point(px(0.), layout.line_height * (lines + 0.5));
        Some(if at.y < px(0.) { 0 } else { within(&self.text, layout.offset(at)) })
    }

    fn select_by(&mut self, lines: f32, cx: &mut Context<Self>) {
        let edge = if lines < 0. { 0 } else { self.text.len() };
        let to = if self.multiline { self.offset_by(lines).unwrap_or(edge) } else { edge };
        self.select_to(to, cx);
    }

    fn copy(&self, cx: &mut Context<Self>) {
        if !self.selected.is_empty() && !self.secret {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selected.clone()].to_owned()));
        }
    }

    /// The place in the text under a point in the window.
    fn offset_at(&self, position: Point<Pixels>) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        Some(within(&self.text, layout.offset(position - layout.bounds.origin)))
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        crate::mac::take_keyboard(window);
        let is_first = !self.focus.is_focused(window);
        window.focus(&self.focus, cx);
        cx.stop_propagation();
        if is_first && self.selects_all {
            return self.select_all(cx);
        }
        let Some(offset) = self.offset_at(event.position) else { return };
        match event.click_count {
            2 => {
                self.selected = self.word_before(self.after(offset))..self.word_after(offset);
                self.reversed = false;
                cx.notify();
            }
            3.. => {
                self.selected = 0..self.text.len();
                self.reversed = false;
                cx.notify();
            }
            _ if event.modifiers.shift => self.select_to(offset, cx),
            _ => {
                self.selecting = true;
                self.move_to(offset, cx);
            }
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(offset) = self.offset_at(event.position).filter(|_| self.selecting) {
            self.select_to(offset, cx);
        }
    }

    // The system counts in UTF-16.

    fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let count = |offset: usize| self.text[..offset].encode_utf16().count();
        count(range.start)..count(range.end)
    }

    fn from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let offset = |utf16: usize| {
            let mut seen = 0;
            let found = self.text.char_indices().find(|(_, c)| {
                let here = seen >= utf16;
                seen += c.len_utf16();
                here
            });
            found.map_or(self.text.len(), |(ix, _)| ix)
        };
        offset(range.start)..offset(range.end)
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.from_utf16(&range);
        actual.replace(self.to_utf16(&range));
        // The system hands this on to whoever reads the screen.
        if self.secret {
            return Some("•".repeat(self.text[range].encode_utf16().count()));
        }
        Some(self.text[range].to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.to_utf16(&self.selected), reversed: self.reversed })
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.from_utf16(&range);
        self.reversed = false;
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.to_utf16(range))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|r| self.from_utf16(&r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        self.replace(range, text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|r| self.from_utf16(&r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        let start = range.start;
        self.replace(range, text, cx);
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
        if let Some(selected) = selected {
            let before = self.text[..start].encode_utf16().count();
            self.selected = self.from_utf16(&(before + selected.start..before + selected.end));
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let at = self.from_utf16(&range).start;
        let layout = self.layout.as_ref()?;
        Some(Bounds::new(bounds.origin + layout.position(at), size(px(1.), layout.line_height)))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let offset = self.offset_at(position)?;
        Some(self.to_utf16(&(0..offset)).end)
    }
}

struct TextElement(Entity<TextInput>);

impl TextElement {
    fn shape(&self, width: Option<Pixels>, window: &mut Window, cx: &App) -> Vec<(usize, WrappedLine)> {
        let input = self.0.read(cx);
        let style = window.text_style();
        let (text, color) = if input.text.is_empty() {
            (input.placeholder.clone(), Theme::new(window.appearance()).faint)
        } else if input.secret {
            // One for each byte, so that places in it are those in the text.
            ("*".repeat(input.text.len()).into(), style.color)
        } else {
            (input.text.clone().into(), style.color)
        };
        let run = |len, underline| TextRun {
            len,
            font: style.font(),
            color,
            background_color: None,
            underline,
            strikethrough: None,
        };
        let marked = input.marked.clone().unwrap_or(0..0);
        let line = UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false };
        let runs = [run(marked.start, None), run(marked.len(), Some(line)), run(text.len() - marked.end, None)];
        let runs: Vec<_> = runs.into_iter().filter(|r| r.len > 0).collect();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let width = width.filter(|_| input.multiline);
        let shaped = window.text_system().shape_text(text, font_size, &runs, width, None).unwrap_or_default();
        let mut start = 0;
        shaped
            .into_iter()
            .map(|line| {
                let at = start;
                start += line.len() + 1;
                (at, line)
            })
            .collect()
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let line_height = window.line_height();
        let this = Self(self.0.clone());
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.or(match available.width {
                gpui::AvailableSpace::Definite(width) => Some(width),
                _ => None,
            });
            let lines = this.shape(width, window, cx);
            let height = lines.iter().fold(px(0.), |sum, (_, line)| sum + line.size(line_height).height);
            size(width.unwrap_or_default(), height.max(line_height))
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let theme = Theme::new(window.appearance());
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let line_height = window.line_height();
        let layout = Layout { lines: self.shape(Some(bounds.size.width), window, cx), line_height, bounds };
        let (selected, cursor) = {
            let input = self.0.read(cx);
            (input.selected.clone(), input.cursor())
        };
        // Keeps the cursor of a single long line in sight.
        let overflow = if self.0.read(cx).multiline {
            px(0.)
        } else {
            (layout.position(cursor).x - bounds.size.width + px(4.)).max(px(0.))
        };
        let origin = bounds.origin - point(overflow, px(0.));
        if !selected.is_empty() {
            let (from, to) = (layout.position(selected.start), layout.position(selected.end));
            let mut y = from.y;
            while y <= to.y {
                let left = if y == from.y { from.x } else { px(0.) };
                let right = if y == to.y { to.x } else { bounds.size.width };
                let corners = Bounds::from_corners(origin + point(left, y), origin + point(right, y + line_height));
                window.paint_quad(fill(corners, theme.selection));
                y += line_height;
            }
        }
        let mut top = px(0.);
        for (_, line) in &layout.lines {
            line.paint(origin + point(px(0.), top), line_height, TextAlign::Left, None, window, cx).ok();
            top += line.size(line_height).height;
        }
        if focus.is_focused(window) && selected.is_empty() {
            let at = if self.0.read(cx).text.is_empty() { Point::default() } else { layout.position(cursor) };
            let caret = Bounds::new(origin + at + point(px(0.), px(2.)), size(px(1.5), line_height - px(4.)));
            window.paint_quad(fill(caret, theme.accent));
        }
        let layout = Layout { bounds: Bounds::new(origin, bounds.size), ..layout };
        self.0.update(cx, |input, _| input.layout = Some(layout));
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("text")
            .role(if self.secret { gpui::Role::PasswordInput } else { gpui::Role::TextInput })
            .aria_label(self.placeholder.clone())
            .when(!self.secret, |d| d.aria_value(self.text.clone()))
            .w_full()
            .overflow_hidden()
            .key_context("TextInput")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|this, _: &Backspace, _, cx| this.delete_to(this.before(this.cursor()), cx)))
            .on_action(cx.listener(|this, _: &Delete, _, cx| this.delete_to(this.after(this.cursor()), cx)))
            .on_action(cx.listener(|this, _: &DeleteWord, _, cx| this.delete_to(this.word_before(this.cursor()), cx)))
            .on_action(cx.listener(|this, _: &DeleteToStart, _, cx| this.delete_to(this.line_start(), cx)))
            .on_action(cx.listener(|this, _: &Left, _, cx| {
                let to = if this.selected.is_empty() { this.before(this.cursor()) } else { this.selected.start };
                this.move_to(to, cx);
            }))
            .on_action(cx.listener(|this, _: &Right, _, cx| {
                let to = if this.selected.is_empty() { this.after(this.cursor()) } else { this.selected.end };
                this.move_to(to, cx);
            }))
            .on_action(cx.listener(|this, _: &WordLeft, _, cx| this.move_to(this.word_before(this.cursor()), cx)))
            .on_action(cx.listener(|this, _: &WordRight, _, cx| this.move_to(this.word_after(this.cursor()), cx)))
            .on_action(cx.listener(|this, _: &Home, _, cx| this.move_to(this.line_start(), cx)))
            .on_action(cx.listener(|this, _: &End, _, cx| this.move_to(this.line_end(), cx)))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.select_to(this.before(this.cursor()), cx)))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.select_to(this.after(this.cursor()), cx)))
            .on_action(cx.listener(|this, _: &SelectHome, _, cx| this.select_to(this.line_start(), cx)))
            .on_action(cx.listener(|this, _: &SelectEnd, _, cx| this.select_to(this.line_end(), cx)))
            .on_action(cx.listener(|this, _: &DeleteWordAfter, _, cx| {
                this.delete_to(this.word_after(this.cursor()), cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteToEnd, _, cx| this.delete_to(this.line_end(), cx)))
            .on_action(cx.listener(|this, _: &SelectWordLeft, _, cx| {
                this.select_to(this.word_before(this.cursor()), cx);
            }))
            .on_action(cx.listener(|this, _: &SelectWordRight, _, cx| {
                this.select_to(this.word_after(this.cursor()), cx);
            }))
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| this.select_by(-1., cx)))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| this.select_by(1., cx)))
            .on_action(cx.listener(|this, _: &First, _, cx| this.move_to(0, cx)))
            .on_action(cx.listener(|this, _: &Last, _, cx| this.move_to(this.text.len(), cx)))
            .on_action(cx.listener(|this, _: &SelectFirst, _, cx| this.select_to(0, cx)))
            .on_action(cx.listener(|this, _: &SelectLast, _, cx| this.select_to(this.text.len(), cx)))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.vertical(-1., InputEvent::Up, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.vertical(1., InputEvent::Down, cx)))
            .on_action(cx.listener(|this, _: &Enter, _, cx| {
                if this.multiline && !this.sends {
                    this.replace(this.selected.clone(), "\n", cx);
                } else {
                    cx.emit(InputEvent::Submit);
                }
            }))
            .on_action(cx.listener(|this, _: &Newline, _, cx| {
                if this.multiline {
                    this.replace(this.selected.clone(), "\n", cx);
                } else {
                    // With Shift, for whoever does something else then.
                    cx.emit(InputEvent::Submit);
                }
            }))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(InputEvent::Cancel)))
            .on_action(cx.listener(|this, _: &Tab, window, cx| match this.keeps_tab {
                true => cx.emit(InputEvent::Tab),
                false => window.focus_next(cx),
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.selected = 0..this.text.len();
                this.reversed = false;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.undo(false, cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.undo(true, cx)))
            .on_action(cx.listener(|this, _: &Cut, _, cx| {
                this.copy(cx);
                this.delete_to(this.cursor(), cx);
            }))
            .on_action(cx.listener(|this, _: &Paste, _, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    this.replace(this.selected.clone(), &text, cx);
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.selecting = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.selecting = false))
            .child(TextElement(cx.entity()))
    }
}

#[cfg(test)]
mod tests {
    use super::within;

    #[test]
    fn offsets_from_another_text_fit_this_one() {
        assert_eq!(within("", 9), 0);
        assert_eq!(within("hello", 9), 5);
        assert_eq!(within("h\u{e9}llo", 2), 1);
        assert_eq!(within("hello", 3), 3);
    }
}
