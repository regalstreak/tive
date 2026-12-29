//! A terminal of the bridge as an app shows it: bytes in, cells to draw out.
//! The bridge answers what programs ask the terminal; this never does.

use std::ops::Range;
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::{Flags, Hyperlink};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

use crate::copy_mode::CopyMode;
use crate::find_in_terminal::Finding;
use crate::links::{self, Lead};
pub use crate::terminal_input::{Key, Mouse, Press};

/// What a shell prints before the output of a command, and what marks the line of that command.
const OUTPUT: &[u8] = b"\x1b]133;C";
const COMMAND: &str = "tive-command";
/// What the bridge puts in the place of a picture: `picture;ID;COLUMNS;ROWS`, or `gone;ID`.
const PICTURE: &[u8] = b"\x1b]5113;";
/// The first cell of one, in the grid.
const SHOWN: &str = "tive-picture";
/// How far above the screen one may begin and still be seen.
const TALLEST: i32 = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub columns: usize,
    pub lines: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }

    fn screen_lines(&self) -> usize {
        self.lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

/// Keeps what a program wants on the clipboard.
#[derive(Clone, Default)]
pub struct Copied(Arc<Mutex<Option<String>>>);

impl EventListener for Copied {
    fn send_event(&self, event: Event) {
        if let (Event::ClipboardStore(_, text), Ok(mut copied)) = (event, self.0.lock()) {
            *copied = Some(text);
        }
    }
}

/// A color that the theme decides on, or one that the program chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Text,
    Canvas,
    Selection,
    /// A place with what is looked for, and the one of them that is shown.
    Hit,
    Shown,
    /// One of the sixteen.
    Named(u8),
    Rgb(u32),
}

/// Cells next to each other that look the same.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub line: usize,
    pub column: usize,
    pub text: String,
    pub ink: Ink,
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
    pub dim: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Block,
    Beam,
    Underline,
}

/// What is in sight.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screen {
    pub runs: Vec<Run>,
    /// Line, columns and color of backgrounds.
    pub fills: Vec<(usize, Range<usize>, Ink)>,
    pub cursor: Option<(usize, usize, Cursor)>,
    pub pictures: Vec<Picture>,
}

/// A picture that a program shows, by the cells it takes. It may begin above the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub id: String,
    pub line: i32,
    pub column: usize,
    pub columns: usize,
    pub rows: usize,
}

pub struct Terminal {
    pub term: Term<Copied>,
    parser: Processor,
    copied: Copied,
    size: Size,
    pub(crate) copy_mode: CopyMode,
    pub(crate) finding: Finding,
    /// The start of a mark that has not all come yet.
    held: Vec<u8>,
    has_pictures: bool,
    pub(crate) predicting: crate::predict::Predicting,
}

impl Terminal {
    pub fn new(size: Size) -> Self {
        let copied = Copied::default();
        let term = Term::new(Config { kitty_keyboard: true, ..Config::default() }, &size, copied.clone());
        Self {
            term,
            parser: Processor::new(),
            copied,
            size,
            copy_mode: CopyMode::default(),
            finding: Finding::default(),
            held: Vec::new(),
            has_pictures: false,
            predicting: Default::default(),
        }
    }

    /// Takes a `terminal_output`. Returns what a program put on the clipboard.
    pub fn output(&mut self, frame: &Value) -> Option<String> {
        if frame["reset"] == true {
            let finding = std::mem::take(&mut self.finding);
            *self = Self { finding, ..Self::new(self.size) };
        }
        let bytes = BASE64_STANDARD.decode(frame["data"].as_str()?).ok()?;
        self.advance(&bytes);
        self.check_guesses(std::time::Instant::now());
        let copied = self.copied.0.lock().ok()?.take();
        // From before this app looked, and so done with.
        copied.filter(|_| frame["old"] != true)
    }

    /// The text in sight, line by line, for whoever hears it instead.
    pub fn in_sight(&self) -> String {
        let mut lines = vec![String::new(); self.size.lines];
        for run in self.screen().runs {
            if let Some(line) = lines.get_mut(run.line) {
                let before = line.chars().count();
                line.extend(std::iter::repeat_n(' ', run.column.saturating_sub(before)));
                line.push_str(&run.text);
            }
        }
        while lines.last().is_some_and(|line| line.trim().is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Shells say where the output of a command begins (`OSC 133;C`). The line above is
    /// the command, and is marked in the grid itself, so that it is found however the
    /// lines move or fold later.
    pub(crate) fn advance(&mut self, bytes: &[u8]) {
        self.finding.is_stale = true;
        let mut all = std::mem::take(&mut self.held);
        all.extend_from_slice(bytes);
        let mut rest = &all[..];
        loop {
            // The next that means something here, whichever it is.
            let next = rest.iter().enumerate().filter(|(_, byte)| **byte == 0x1b).find_map(|(at, _)| {
                let part = &rest[at..];
                (part.starts_with(OUTPUT) || part.starts_with(PICTURE)).then_some((at, part.starts_with(PICTURE)))
            });
            let Some((at, is_picture)) = next else { break };
            if is_picture {
                self.parser.advance(&mut self.term, &rest[..at]);
                let part = &rest[at + PICTURE.len()..];
                let Some(end) = part.iter().take(200).position(|byte| *byte == 7) else {
                    if part.len() < 200 {
                        self.held = rest[at..].to_vec();
                        return;
                    }
                    rest = part;
                    continue;
                };
                self.picture_said(&String::from_utf8_lossy(&part[..end]).into_owned());
                rest = &part[end + 1..];
                continue;
            }
            let (before, after) = rest.split_at(at + OUTPUT.len());
            self.parser.advance(&mut self.term, before);
            let above = self.term.grid().cursor.point.line - 1i32;
            if !self.is_full_screen() && above >= self.term.topmost_line() {
                let mark = Hyperlink::new(Some(COMMAND), COMMAND.to_owned());
                self.term.grid_mut()[above][Column(0)].set_hyperlink(Some(mark));
            }
            rest = after;
        }
        // The very start of a mark may be all that came. One byte alone is something else more often.
        let cut = (2..PICTURE.len()).rev().find(|n| rest.ends_with(&PICTURE[..*n])).unwrap_or(0);
        let (now, later) = rest.split_at(rest.len() - cut);
        self.parser.advance(&mut self.term, now);
        self.held = later.to_vec();
    }

    fn picture_said(&mut self, said: &str) {
        let (what, about) = said.split_once(';').unwrap_or((said, ""));
        if what == "picture" {
            let at = self.term.grid().cursor.point;
            let mark = Hyperlink::new(Some(SHOWN), about.to_owned());
            self.term.grid_mut()[at.line][at.column].set_hyperlink(Some(mark));
            self.has_pictures = true;
        }
        if what == "gone" && self.has_pictures {
            let last = self.term.last_column().0;
            for line in self.first_line_for_pictures()..=self.term.bottommost_line().0 {
                for column in 0..=last {
                    let cell = &mut self.term.grid_mut()[Line(line)][Column(column)];
                    let is_it = |link: Hyperlink| link.id() == SHOWN && link.uri().starts_with(about);
                    if cell.hyperlink().is_some_and(is_it) {
                        cell.set_hyperlink(None);
                    }
                }
            }
        }
    }

    fn first_line_for_pictures(&self) -> i32 {
        let top = -(self.term.grid().display_offset() as i32);
        (top - TALLEST).max(self.term.topmost_line().0)
    }

    fn pictures(&self) -> Vec<Picture> {
        let mut all = Vec::new();
        if !self.has_pictures {
            return all;
        }
        let offset = self.term.grid().display_offset() as i32;
        for line in self.first_line_for_pictures()..self.size.lines as i32 - offset {
            for column in 0..self.size.columns {
                let link = self.term.grid()[Line(line)][Column(column)].hyperlink();
                let Some(link) = link.filter(|link| link.id() == SHOWN) else { continue };
                let mut about = link.uri().split(';');
                let id = about.next().unwrap_or_default().to_owned();
                let mut size = || about.next().and_then(|n| n.parse::<usize>().ok());
                if let (Some(columns), Some(rows)) = (size(), size())
                    && line + offset + rows as i32 > 0
                {
                    all.push(Picture { id, line: line + offset, column, columns, rows });
                }
            }
        }
        all
    }

    /// What leads somewhere in a cell of the screen: what is shown there, and where it leads.
    /// A line that goes on in the next is one line.
    pub fn lead_at(&self, point: Point) -> Option<(String, Lead)> {
        let grid = self.term.grid();
        let last = self.term.last_column();
        let goes_on = |line: Line| grid[line][last].flags.contains(Flags::WRAPLINE);
        let (mut first, mut end) = (point.line, point.line);
        while first > self.term.topmost_line() && goes_on(first - 1i32) {
            first -= 1i32;
        }
        while end < self.term.bottommost_line() && goes_on(end) {
            end += 1i32;
        }
        // A program can say itself where a text leads.
        let link = |line: Line, column: Column| {
            grid[line][column]
                .hyperlink()
                .filter(|link| ![COMMAND, SHOWN].contains(&link.id()))
                .map(|link| link.uri().to_owned())
        };
        let (mut text, mut column, mut own) = (String::new(), 0, String::new());
        let target = link(point.line, point.column);
        let mut line = first;
        while line <= end {
            for at in 0..=last.0 {
                let cell = &grid[line][Column(at)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                if (line, at) < (point.line, point.column.0) {
                    column += 1;
                }
                text.push(cell.c);
                if target.is_some() && link(line, Column(at)) == target {
                    own.push(cell.c);
                }
            }
            line += 1i32;
        }
        if let Some(target) = target {
            return Some((own.trim().to_owned(), Lead::Web(target)));
        }
        let lead = links::at(&text, column)?;
        let shown = match &lead {
            Lead::Web(address) => address.clone(),
            Lead::File(path, _) => path.clone(),
        };
        Some((shown, lead))
    }

    /// Brings the command before the first line in sight to the top, or the next one. False if there is none.
    pub fn go_to_command(&mut self, back: bool) -> bool {
        let top = -(self.term.grid().display_offset() as i32);
        let is_command =
            |line: &i32| self.term.grid()[Line(*line)][Column(0)].hyperlink().is_some_and(|link| link.id() == COMMAND);
        let (first, last) = (self.term.topmost_line().0, self.term.bottommost_line().0);
        let found = match back {
            true => (first..top).rev().find(is_command),
            false => (top + 1..=last).find(is_command),
        };
        let to = match found {
            Some(line) => line,
            None if back => return false,
            // After the last one comes the prompt.
            None => 0,
        };
        self.term.scroll_display(Scroll::Delta(top - to));
        true
    }

    pub fn resize(&mut self, size: Size) {
        if self.size != size {
            self.size = size;
            self.finding.is_stale = true;
            self.term.resize(size);
        }
    }

    /// What the mouse did, for a program that wants to know.
    pub fn mouse(&self, mouse: &Mouse) -> Option<Vec<u8>> {
        mouse.bytes(*self.term.mode())
    }

    /// The program has the mouse, so nothing is selected with it.
    pub fn takes_mouse(&self) -> bool {
        self.term.mode().intersects(TermMode::MOUSE_MODE)
    }

    /// Also letters are to be told as keys, not as text.
    pub fn tells_all_keys(&self) -> bool {
        self.term.mode().contains(TermMode::REPORT_ALL_KEYS_AS_ESC)
    }

    /// Whether the keyboard is here, for a program that wants to know.
    pub fn focus(&self, is_here: bool) -> Option<&'static [u8]> {
        let wants = self.term.mode().contains(TermMode::FOCUS_IN_OUT);
        wants.then_some(if is_here { b"\x1b[I" } else { b"\x1b[O" })
    }

    /// What is selected as a page has it, with the colors that `color` gives.
    pub fn selected_html(&self, color: impl Fn(Ink) -> u32) -> Option<String> {
        let range = self.term.selection.as_ref()?.to_range(&self.term)?;
        let (mut html, last) = (String::new(), self.term.last_column());
        let grid = self.term.grid();
        for line in range.start.line.0..=range.end.line.0 {
            let row = &grid[Line(line)];
            let (from, to) = match range.is_block {
                true => (range.start.column, range.end.column),
                false => (
                    if line == range.start.line.0 { range.start.column } else { Column(0) },
                    if line == range.end.line.0 { range.end.column } else { last },
                ),
            };
            let (mut text, mut style) = (String::new(), String::new());
            let mut done = |text: &mut String, style: &str| {
                let safe = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                match style.is_empty() || safe.is_empty() {
                    true => html += &safe,
                    false => html += &format!("<span style=\"{style}\">{safe}</span>"),
                }
                text.clear();
            };
            // What is empty at the end of a line is not part of it.
            let filled = (from.0..=to.0).rev().find(|column| {
                let cell = &row[Column(*column)];
                cell.c != ' ' || cell.bg != Color::Named(NamedColor::Background)
            });
            for column in from.0..filled.map_or(from.0, |filled| filled + 1) {
                let cell = &row[Column(column)];
                let has = |flags| cell.flags.intersects(flags);
                if has(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                let (mut front, mut back) = (ink(cell.fg, has(Flags::BOLD)), ink(cell.bg, false));
                if has(Flags::INVERSE) {
                    (front, back) = (back.or(Some(Ink::Canvas)), front.or(Some(Ink::Text)));
                }
                let mut next = String::new();
                for (what, ink) in [("color", front), ("background", back)] {
                    next += &ink.map(|ink| format!("{what}:#{:06x};", color(ink))).unwrap_or_default();
                }
                for (flag, says) in [
                    (Flags::BOLD, "font-weight:bold;"),
                    (Flags::ITALIC, "font-style:italic;"),
                    (Flags::ALL_UNDERLINES, "text-decoration:underline;"),
                ] {
                    next += if has(flag) { says } else { "" };
                }
                if next != style {
                    done(&mut text, &style);
                    style = next;
                }
                text.push(cell.c);
                text.extend(cell.zerowidth().into_iter().flatten());
            }
            done(&mut text, &style);
            let goes_on = row[last].flags.contains(Flags::WRAPLINE) && !range.is_block;
            if line != range.end.line.0 && !goes_on {
                html.push('\n');
            }
        }
        let (text, canvas) = (color(Ink::Text), color(Ink::Canvas));
        let looks = format!("font-family:monospace;color:#{text:06x};background:#{canvas:06x}");
        (!html.is_empty()).then(|| format!("<pre style=\"{looks}\">{html}</pre>"))
    }

    pub fn is_full_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// Whether the program here wants to know what was pasted and what typed.
    pub fn marks_pastes(&self) -> bool {
        self.term.mode().contains(TermMode::BRACKETED_PASTE)
    }

    /// Pastes a picture: the bridge keeps it as a file and types where that is.
    pub fn picture(&self, terminal: &str, mime: &str, data: &str) -> Value {
        json!({"type": "terminal_picture", "terminal": terminal, "mimeType": mime, "data": data,
            "marked": self.marks_pastes()})
    }

    /// Text as it has to be sent when pasted.
    pub fn pasted(&self, text: &str) -> Vec<u8> {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        match self.marks_pastes() {
            // Nothing in it may end the paste early and be run.
            true => format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes(),
            false => text.into_bytes(),
        }
    }

    pub fn key(&self, key: &Key) -> Option<Vec<u8>> {
        key.bytes(*self.term.mode())
    }

    pub fn screen(&self) -> Screen {
        self.screen_and_below(0)
    }

    /// Also so many lines below the last one, for whoever scrolls by less than a line.
    pub fn screen_and_below(&self, below: usize) -> Screen {
        let content = self.term.renderable_content();
        let offset = content.display_offset as i32;
        let last = Line((self.size.lines + below) as i32 - 1 - offset).min(self.term.bottommost_line());
        let before = Point::new(Line(-offset - 1), self.term.last_column());
        let mut screen = Screen { pictures: self.pictures(), ..Screen::default() };
        for cell in self.term.grid().iter_from(before).take_while(|cell| cell.point.line <= last) {
            let (line, column) = ((cell.point.line.0 + offset) as usize, cell.point.column.0);
            let has = |flags| cell.flags.intersects(flags);
            if has(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let (mut color, mut back) = (ink(cell.fg, has(Flags::BOLD)), ink(cell.bg, false));
            if has(Flags::INVERSE) {
                (color, back) = (back.or(Some(Ink::Canvas)), color.or(Some(Ink::Text)));
            }
            if content.selection.is_some_and(|selection| selection.contains(cell.point)) {
                back = Some(Ink::Selection);
            }
            let guess = self.predicting.letter(cell.point);
            if guess.is_some() {
                color = None;
            }
            let wide = usize::from(has(Flags::WIDE_CHAR)) + 1;
            if let Some(back) = back {
                match screen.fills.last_mut() {
                    Some((at, columns, last)) if *at == line && columns.end == column && *last == back => {
                        columns.end += wide;
                    }
                    _ => screen.fills.push((line, column..column + wide, back)),
                }
            }
            let letter = guess.unwrap_or(cell.c);
            if has(Flags::HIDDEN) || (letter == ' ' && !has(Flags::ALL_UNDERLINES | Flags::STRIKEOUT)) {
                continue;
            }
            let next = Run {
                line,
                column,
                text: std::iter::once(letter).chain(cell.zerowidth().into_iter().flatten().copied()).collect(),
                ink: color.unwrap_or(Ink::Text),
                bold: has(Flags::BOLD),
                italic: has(Flags::ITALIC),
                underlined: has(Flags::ALL_UNDERLINES),
                dim: has(Flags::DIM) && guess.is_none(),
            };
            match screen.runs.last_mut() {
                Some(run) if wide == 1 && run.goes_on_with(&next) => run.text.push_str(&next.text),
                _ => screen.runs.push(next),
            }
        }
        // Over other backgrounds, and seen through.
        for (start, end, is_shown) in self.found_between(Line(-offset), Line(self.size.lines as i32 - 1 - offset)) {
            for line in start.line.0.max(-offset)..=end.line.0.min(self.size.lines as i32 - 1 - offset) {
                let from = if line == start.line.0 { start.column.0 } else { 0 };
                let to = if line == end.line.0 { end.column.0 + 1 } else { self.size.columns };
                let ink = if is_shown { Ink::Shown } else { Ink::Hit };
                screen.fills.push(((line + offset) as usize, from..to, ink));
            }
        }
        let cursor = content.cursor;
        let at = self.predicting.cursor().unwrap_or(cursor.point);
        let line = at.line.0 + offset;
        let shape = match cursor.shape {
            CursorShape::Hidden => None,
            CursorShape::Beam => Some(Cursor::Beam),
            CursorShape::Underline => Some(Cursor::Underline),
            _ => Some(Cursor::Block),
        };
        if (0..self.size.lines as i32).contains(&line) {
            screen.cursor = shape.map(|shape| (line as usize, at.column.0, shape));
        }
        screen
    }
}

impl Run {
    /// Only plain letters, whose number is also their width.
    fn goes_on_with(&self, next: &Run) -> bool {
        let looks = |run: &Run| (run.line, run.ink, run.bold, run.italic, run.underlined, run.dim);
        looks(self) == looks(next)
            && self.text.is_ascii()
            && next.text.is_ascii()
            && self.column + self.text.len() == next.column
    }
}

/// None for the usual foreground and background.
fn ink(color: Color, bold: bool) -> Option<Ink> {
    let indexed = |index: u8| match index {
        // Bold text in a plain color is usually meant to be bright.
        0..8 if bold => Ink::Named(index + 8),
        0..16 => Ink::Named(index),
        16..232 => {
            let index = u32::from(index - 16);
            let level = |step: u32| if step == 0 { 0 } else { 55 + step * 40 };
            Ink::Rgb(level(index / 36) << 16 | level(index / 6 % 6) << 8 | level(index % 6))
        }
        232.. => Ink::Rgb((8 + 10 * u32::from(index - 232)) * 0x01_01_01),
    };
    Some(match color {
        Color::Named(name) if (name as usize) < 16 => indexed(name as u8),
        Color::Named(NamedColor::DimBlack) => Ink::Named(0),
        Color::Named(_) => return None,
        Color::Spec(color) => Ink::Rgb(u32::from(color.r) << 16 | u32::from(color.g) << 8 | u32::from(color.b)),
        Color::Indexed(index) => indexed(index),
    })
}

pub(crate) fn color_of(cell: &alacritty_terminal::term::cell::Cell) -> Option<Ink> {
    ink(cell.fg, false)
}

/// The command that types these bytes.
pub fn input(terminal: &str, bytes: &[u8]) -> Value {
    json!({"type": "terminal_input", "terminal": terminal, "data": BASE64_STANDARD.encode(bytes)})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_found_again_also_after_a_resize() {
        let mut terminal = Terminal::new(Size { columns: 30, lines: 5 });
        let one = |n: usize| {
            let lines: String = (0..9).map(|line| format!("output {n} {line} and more\r\n")).collect();
            format!("\x1b]133;A\x07$ command {n}\r\n\x1b]133;C\x07{lines}")
        };
        let all: String = (1..=3).map(one).collect();
        terminal.output(&json!({"data": BASE64_STANDARD.encode(format!("{all}$ "))}));
        let top = |terminal: &Terminal| {
            terminal
                .screen()
                .runs
                .iter()
                .filter(|run| run.line == 0)
                .map(|run| run.text.clone())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert!(terminal.go_to_command(true));
        assert!(top(&terminal).contains("command 3"), "{}", top(&terminal));
        assert!(terminal.go_to_command(true) && terminal.go_to_command(true) && !terminal.go_to_command(true));
        assert!(top(&terminal).contains("command 1"));
        terminal.go_to_command(false);
        assert!(top(&terminal).contains("command 2"));
        terminal.resize(Size { columns: 14, lines: 5 });
        terminal.term.scroll_display(Scroll::Bottom);
        terminal.go_to_command(true);
        assert!(top(&terminal).contains("command 3"), "{}", top(&terminal));
        terminal.go_to_command(false);
        terminal.go_to_command(false);
        assert_eq!(terminal.term.grid().display_offset(), 0);
    }

    #[test]
    fn links_are_found_also_over_two_lines_and_those_a_program_makes() {
        let mut terminal = Terminal::new(Size { columns: 20, lines: 4 });
        let text = "go https://a.dev/a/long/way now\r\n\x1b]8;;https://evil.example\x1b\\github.com\x1b]8;;\x1b\\ x";
        terminal.output(&json!({"data": BASE64_STANDARD.encode(text)}));
        let at = |line: i32, column: usize| terminal.lead_at(Point::new(Line(line), Column(column)));
        let long = Lead::Web("https://a.dev/a/long/way".into());
        assert_eq!((at(0, 5).unwrap().1, at(1, 2).unwrap().1), (long.clone(), long));
        assert_eq!(at(2, 3), Some(("github.com".into(), Lead::Web("https://evil.example".into()))));
        assert_eq!((at(0, 0), at(2, 11)), (None, None));
    }

    #[test]
    fn what_is_selected_is_a_page_with_its_colors() {
        let mut terminal = Terminal::new(Size { columns: 12, lines: 3 });
        terminal.output(&json!({"data": BASE64_STANDARD.encode("a<\x1b[1;31mred\x1b[0m\r\n\x1b[42mok")}));
        terminal.select_all();
        let html = terminal.selected_html(|ink| match ink {
            Ink::Named(color) => color.into(),
            Ink::Canvas => 0xffffff,
            _ => 0,
        });
        let inside = "a&lt;<span style=\"color:#000009;font-weight:bold;\">red</span>\n\
            <span style=\"background:#000002;\">ok</span>\n";
        let around = "<pre style=\"font-family:monospace;color:#000000;background:#ffffff\">";
        assert_eq!(html.unwrap(), format!("{around}{inside}</pre>"));
    }

    #[test]
    fn a_line_below_is_there_for_scrolling_by_less_than_one() {
        let mut terminal = Terminal::new(Size { columns: 10, lines: 3 });
        terminal.output(&json!({"data": BASE64_STANDARD.encode("1\r\n2\r\n3\r\n4\r\n5")}));
        let shown = |terminal: &Terminal, below| {
            let screen = terminal.screen_and_below(below);
            screen.runs.iter().map(|run| (run.line, run.text.clone())).collect::<Vec<_>>()
        };
        assert_eq!(shown(&terminal, 1).last().unwrap(), &(2, "5".to_owned()));
        terminal.term.scroll_display(Scroll::Delta(1));
        assert_eq!(shown(&terminal, 0).last().unwrap(), &(2, "4".to_owned()));
        assert_eq!(shown(&terminal, 1).last().unwrap(), &(3, "5".to_owned()));
        // The oldest line there is.
        terminal.term.scroll_display(Scroll::Top);
        assert_eq!(shown(&terminal, 0)[0], (0, "1".to_owned()));
    }

    #[test]
    fn pictures_move_with_the_text_and_go_with_it() {
        let mut terminal = Terminal::new(Size { columns: 20, lines: 5 });
        let say = |terminal: &mut Terminal, text: &str| {
            terminal.output(&json!({"data": BASE64_STANDARD.encode(text)}));
        };
        let at = |terminal: &Terminal| {
            let all = terminal.screen().pictures;
            all.iter().map(|one| (one.id.clone(), one.line, one.column, one.columns, one.rows)).collect::<Vec<_>>()
        };
        // Also when the mark comes in pieces.
        for part in ["a \x1b]51", "13;picture;ab;", "6;3\x07\n\n", "\x1b[6Cb"] {
            say(&mut terminal, part);
        }
        assert_eq!(at(&terminal), [("ab".into(), 0, 2, 6, 3)]);
        assert_eq!(terminal.screen().runs.last().unwrap().text, "b");
        assert_eq!(terminal.lead_at(Point::new(Line(0), Column(2))), None);
        say(&mut terminal, "\r\n1\r\n2\r\n3\r\n4");
        assert_eq!(at(&terminal), [("ab".into(), -2, 2, 6, 3)], "one line of it is in sight");
        say(&mut terminal, "\r\n5");
        assert!(at(&terminal).is_empty());
        terminal.term.scroll_display(Scroll::Top);
        assert_eq!(at(&terminal)[0].1, 0);
        terminal.term.scroll_display(Scroll::Bottom);
        say(&mut terminal, "\x1b[H\x1b]5113;picture;cd;2;2\x07\x1b]5113;gone;xy\x07");
        assert_eq!(at(&terminal).len(), 1);
        say(&mut terminal, "\x1b]5113;gone;cd\x07");
        assert!(at(&terminal).is_empty());
        say(&mut terminal, "\x1b]5113;picture;cd;2;2\x07\x1b[2J");
        assert!(at(&terminal).is_empty(), "what clears the screen takes it along");
    }

    #[test]
    fn output_becomes_runs_of_one_look() {
        let mut terminal = Terminal::new(Size { columns: 20, lines: 3 });
        let frame = |text: &str| json!({"data": BASE64_STANDARD.encode(text)});
        terminal.output(&frame("ok \x1b[31mred\x1b[0m 漢x\r\n\x1b[7mback"));
        let screen = terminal.screen();
        let runs: Vec<_> = screen.runs.iter().map(|run| (run.line, run.column, &*run.text, run.ink)).collect();
        assert_eq!(runs[0], (0, 0, "ok", Ink::Text));
        assert_eq!(runs[1], (0, 3, "red", Ink::Named(1)));
        assert_eq!(runs[2..4], [(0, 7, "漢", Ink::Text), (0, 9, "x", Ink::Text)]);
        assert_eq!(runs[4], (1, 0, "back", Ink::Canvas));
        assert_eq!(screen.fills, [(1, 0..4, Ink::Text)]);
        assert_eq!(screen.cursor, Some((1, 4, Cursor::Block)));
        // A program's copy counts, an old one that is only shown again does not.
        let copy = "\x1b]52;c;aGk=\x07";
        assert_eq!(terminal.output(&frame(copy)).as_deref(), Some("hi"));
        let old = json!({"old": true, "data": BASE64_STANDARD.encode(copy)});
        assert_eq!(terminal.output(&old), None);
    }
}
