//! What a terminal shows, read back: as text for an agent, with the colour it
//! had, or as a page of HTML for a person. Wrapped lines can be joined again and
//! the empty tail is left out, so what is read is what was meant.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions as _;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::LineLength as _;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::vte::ansi::Color;
use serde_json::Value;

/// How it is to be read.
#[derive(Clone, Copy, PartialEq)]
pub enum Format {
    /// Only the words.
    Text,
    /// With the colours, as a terminal would take them.
    Ansi,
    /// As a page, for a person to read or keep.
    Html,
}

/// What of it, and how.
pub struct Showing {
    /// How many lines from the end; 0 is all that is kept.
    pub lines: usize,
    pub format: Format,
    pub trim: bool,
    pub unwrap: bool,
}

impl Default for Showing {
    fn default() -> Self {
        Self { lines: 100, format: Format::Text, trim: false, unwrap: false }
    }
}

impl Showing {
    /// What a frame asked for.
    pub fn of(command: &Value) -> Self {
        Self {
            lines: command["lines"].as_u64().unwrap_or(100) as usize,
            format: match command["format"].as_str() {
                Some("ansi") => Format::Ansi,
                Some("html") => Format::Html,
                _ => Format::Text,
            },
            trim: command["trim"] == true,
            unwrap: command["unwrap"] == true,
        }
    }
}

/// What a terminal shows, as it was asked for.
pub fn render<A: EventListener + Send + 'static>(term: &Term<A>, showing: &Showing) -> String {
    let rows = runs(term, term.grid().topmost_line(), term.grid().bottommost_line());
    let lines: Vec<Vec<Run>> = match showing.unwrap {
        // Joined again where the terminal broke a long line.
        true => rows.into_iter().fold(Vec::new(), |mut lines: Vec<Vec<Run>>, row| {
            match lines.last_mut().filter(|last| last.last().is_some_and(|run| run.wraps)) {
                Some(last) => last.extend(row),
                None => lines.push(row),
            }
            lines
        }),
        false => rows,
    };
    let mut lines: Vec<String> = lines.iter().map(|line| line_of(line, showing)).collect();
    // What is under the last letter of the last line is the end, always.
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    let shown: Vec<&String> = match showing.lines {
        0 => lines.iter().collect(),
        most => lines[lines.len().saturating_sub(most)..].iter().collect(),
    };
    match showing.format {
        Format::Text => shown.iter().map(|line| plain(line)).collect::<Vec<_>>().join("\n"),
        Format::Ansi => shown.iter().map(|line| line.as_str()).collect::<Vec<_>>().join("\n"),
        Format::Html => format!(
            "<pre class=\"tive\">{}</pre>",
            shown.iter().map(|line| line.as_str()).collect::<Vec<_>>().join("\n")
        ),
    }
}

/// One piece of a line that is one colour and one weight.
struct Run {
    text: String,
    fg: Color,
    bg: Color,
    flags: Flags,
    /// The line goes on in the next one.
    wraps: bool,
}

/// The line with the cursor, over all rows it takes, and where in it the cursor is: what a
/// shell asks with, as a terminal would draw it again.
pub fn at_cursor<A: EventListener + Send + 'static>(term: &Term<A>) -> String {
    let (grid, cursor) = (term.grid(), term.grid().cursor.point);
    let goes_on = |line: Line| grid[line][grid.last_column()].flags.contains(Flags::WRAPLINE);
    let (mut first, mut last) = (cursor.line, cursor.line);
    while first.0 > 0 && goes_on(first - 1i32) {
        first -= 1i32;
    }
    while last < grid.bottommost_line() && goes_on(last) {
        last += 1i32;
    }
    let showing = Showing { format: Format::Ansi, ..Showing::default() };
    let rows: String = runs(term, first, last).iter().map(|row| line_of(row, &showing)).collect();
    format!("{rows}\x1b[{};{}H", cursor.line.0 - first.0 + 1, cursor.column.0 + 1)
}

/// What it shows from one line to another, line by line.
fn runs<A: EventListener + Send + 'static>(term: &Term<A>, first: Line, last: Line) -> Vec<Vec<Run>> {
    let grid = term.grid();
    let mut all = Vec::with_capacity((last.0 - first.0 + 1).max(0) as usize);
    for at in first.0..=last.0 {
        let row = &grid[Line(at)];
        let length = row.line_length().0;
        let mut line: Vec<Run> = Vec::new();
        for column in 0..length {
            let cell = &row[Column(column)];
            // A wide character takes two cells, and the second one says nothing.
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let wraps = cell.flags.contains(Flags::WRAPLINE);
            let same = |run: &Run| run.fg == cell.fg && run.bg == cell.bg && run.flags == cell.flags;
            match line.last_mut().filter(|run| same(run)) {
                Some(run) => {
                    run.text.push(cell.c);
                    run.wraps = wraps;
                }
                None => line.push(grapheme(cell, wraps)),
            }
        }
        all.push(line);
    }
    all
}

fn grapheme(cell: &Cell, wraps: bool) -> Run {
    let mut text = String::from(cell.c);
    if let Some(more) = cell.zerowidth() {
        text.extend(more);
    }
    Run { text, fg: cell.fg, bg: cell.bg, flags: cell.flags, wraps }
}

/// One line, drawn as was asked for.
fn line_of(line: &[Run], showing: &Showing) -> String {
    // What is under the last letter is where the line ends.
    let mut texts: Vec<&str> = line.iter().map(|run| &*run.text).collect();
    if showing.trim {
        while let Some(last) = texts.last_mut() {
            *last = last.trim_end();
            match last.is_empty() && texts.len() > 1 {
                true => drop(texts.pop()),
                false => break,
            }
        }
    }
    let mut said = String::new();
    for (run, text) in line.iter().zip(texts) {
        if text.is_empty() {
            continue;
        }
        let codes = sgr(run);
        said += &match showing.format {
            Format::Text => text.to_owned(),
            Format::Ansi if codes.is_empty() => text.to_owned(),
            Format::Ansi => format!("\x1b[{codes}m{text}\x1b[0m"),
            Format::Html if css(run).is_empty() => escape(text),
            Format::Html => format!("<span style=\"{}\">{}</span>", css(run), escape(text)),
        };
    }
    said
}

/// The codes of a terminal for one run, without the ones that say nothing.
fn sgr(run: &Run) -> String {
    let mut codes: Vec<String> = Vec::new();
    let on = |flag: Flags| run.flags.contains(flag);
    if on(Flags::BOLD) {
        codes.push("1".into());
    }
    if on(Flags::DIM) {
        codes.push("2".into());
    }
    if on(Flags::ITALIC) {
        codes.push("3".into());
    }
    if on(Flags::ALL_UNDERLINES) {
        codes.push("4".into());
    }
    if on(Flags::INVERSE) {
        codes.push("7".into());
    }
    if on(Flags::HIDDEN) {
        codes.push("8".into());
    }
    if on(Flags::STRIKEOUT) {
        codes.push("9".into());
    }
    codes.extend(colour(run.fg, false));
    codes.extend(colour(run.bg, true));
    codes.join(";")
}

/// What a page needs to look the same.
fn css(run: &Run) -> String {
    let mut said: Vec<String> = Vec::new();
    if run.flags.contains(Flags::BOLD) {
        said.push("font-weight:bold".into());
    }
    if run.flags.contains(Flags::ITALIC) {
        said.push("font-style:italic".into());
    }
    if run.flags.contains(Flags::ALL_UNDERLINES) {
        said.push("text-decoration:underline".into());
    }
    if run.flags.contains(Flags::STRIKEOUT) {
        said.push("text-decoration:line-through".into());
    }
    if run.flags.contains(Flags::INVERSE) {
        said.push("filter:invert(1)".into());
    }
    if run.flags.contains(Flags::DIM) {
        said.push("opacity:0.65".into());
    }
    if let Some(colour) = hex(run.fg) {
        said.push(format!("color:{colour}"));
    }
    if let Some(colour) = hex(run.bg) {
        said.push(format!("background:{colour}"));
    }
    said.join(";")
}

/// The code for a colour, if it is not the colour of the page itself.
fn colour(colour: Color, on_back: bool) -> Option<String> {
    let (usual, bright, extended) = match on_back {
        true => (40, 100, "48"),
        false => (30, 90, "38"),
    };
    match colour {
        Color::Named(named) => match named as usize {
            at @ 0..=7 => Some((usual + at).to_string()),
            at @ 8..=15 => Some((bright + at - 8).to_string()),
            _ => None,
        },
        Color::Indexed(at) => match at {
            at @ 0..=7 => Some((usual + at as usize).to_string()),
            at @ 8..=15 => Some((bright + at as usize - 8).to_string()),
            at => Some(format!("{extended};5;{at}")),
        },
        Color::Spec(rgb) => Some(format!("{extended};2;{};{};{}", rgb.r, rgb.g, rgb.b)),
    }
}

/// The same colour for a page.
fn hex(colour: Color) -> Option<String> {
    const NAMES: [&str; 16] = [
        "#1d1f21", "#cc6666", "#b5bd68", "#f0c674", "#81a2be", "#b294bb", "#8abeb7", "#c5c8c6", "#666666", "#d54e53",
        "#b9ca4a", "#e7c547", "#7aa6da", "#c397d8", "#70c0b1", "#eaeaea",
    ];
    match colour {
        Color::Named(named) => match named as usize {
            at @ 0..=15 => Some(NAMES[at].to_owned()),
            _ => None,
        },
        Color::Indexed(at) => match at {
            at @ 0..=15 => Some(NAMES[at as usize].to_owned()),
            at => Some(cube(at)),
        },
        Color::Spec(rgb) => Some(format!("#{:02x}{:02x}{:02x}", rgb.r, rgb.g, rgb.b)),
    }
}

/// The 256 colours of a terminal, from the 16 above on.
fn cube(at: u8) -> String {
    let levels = [0, 95, 135, 175, 215, 255];
    let (r, g, b) = match at {
        16..=231 => {
            let step = (at - 16) as usize;
            (levels[step / 36], levels[step % 36 / 6], levels[step % 6])
        }
        // The greys come after.
        _ => {
            let grey = 8 + (at as usize - 232) * 10;
            (grey, grey, grey)
        }
    };
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Without what a terminal would act on.
fn plain(line: &str) -> String {
    if !line.contains('\x1b') {
        return line.to_owned();
    }
    let mut said = String::with_capacity(line.len());
    let mut code = false;
    for c in line.chars() {
        match (c, code) {
            ('\x1b', _) => code = true,
            ('m', true) => code = false,
            (c, false) => said.push(c),
            (_, true) => {}
        }
    }
    said
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::grid::Dimensions;
    use alacritty_terminal::index::Point;
    use alacritty_terminal::term::{Config, Term};
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    struct Cells(usize);
    impl Dimensions for Cells {
        fn total_lines(&self) -> usize {
            self.0
        }
        fn screen_lines(&self) -> usize {
            self.0
        }
        fn columns(&self) -> usize {
            20
        }
    }

    fn term(text: &str) -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &Cells(4), VoidListener);
        let mut parser = Processor::<StdSyncHandler>::new();
        parser.advance(&mut term, text.as_bytes());
        term
    }

    #[test]
    fn words_come_back_as_they_were_and_joined() {
        let simple = term("plain words\r\n");
        let plain_text = render(&simple, &Showing::default());
        assert!(plain_text.starts_with("plain words"), "{plain_text}");
        // Wrapped at the width of the terminal, and joined again.
        let long = term("aaaa bbbb cccc dddd eeee ffff");
        let rows = render(&long, &Showing { unwrap: false, ..Showing::default() });
        let joined = render(&long, &Showing { unwrap: true, ..Showing::default() });
        assert!(rows.lines().count() >= 2, "{rows}");
        assert_eq!(joined.lines().next().unwrap().trim_end(), "aaaa bbbb cccc dddd eeee ffff");
    }

    #[test]
    fn colours_are_written_as_a_terminal_or_a_page_has_them() {
        let term = term("\x1b[31mred\x1b[0m and \x1b[1;44mbold\x1b[0m\r\n");
        let ansi = render(&term, &Showing { format: Format::Ansi, lines: 0, ..Showing::default() });
        assert!(ansi.contains("\x1b[31mred\x1b[0m"), "{ansi}");
        assert!(ansi.contains("1;44"), "{ansi}");
        let html = render(&term, &Showing { format: Format::Html, lines: 0, ..Showing::default() });
        assert!(html.starts_with("<pre class=\"tive\">") && html.contains("red") && html.contains("bold"));
        assert!(!html.contains("\x1b"), "{html}");
        let text = render(&term, &Showing { format: Format::Text, lines: 0, ..Showing::default() });
        assert!(!text.contains('\x1b') && text.contains("red and bold"), "{text}");
    }

    #[test]
    fn a_narrow_thing_is_left_out_of_a_page() {
        assert_eq!(escape("a<b>&c"), "a&lt;b&gt;&amp;c");
        assert_eq!(cube(16), "#000000");
        assert_eq!(cube(232), "#080808");
        // A line of the screen, from the last one up.
        let term = term("one\r\ntwo\r\nthree\r\n");
        let last = render(&term, &Showing { lines: 1, ..Showing::default() });
        assert_eq!(last.trim(), "three");
        let _ = Point::new(Line(0), Column(0));
    }
}
