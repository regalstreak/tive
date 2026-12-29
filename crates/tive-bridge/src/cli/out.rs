//! What `tive` prints: one value when a program asks, calm tables for people.
//! Colour is for a terminal only, and never when NO_COLOR is set.

use std::io::IsTerminal as _;

use serde_json::Value;

/// How a piece of a table is drawn.
#[derive(Clone, Copy, PartialEq)]
pub enum Ink {
    Plain,
    /// Ids and asides: there, but not what one reads first.
    Dim,
    Good,
    Warn,
    Bad,
    /// Working.
    Busy,
}

/// One piece of a line of a table.
pub struct Cell {
    pub text: String,
    pub ink: Ink,
}

impl Cell {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ink: Ink::Plain }
    }

    pub fn dim(text: impl Into<String>) -> Self {
        Self { text: text.into(), ink: Ink::Dim }
    }
}

/// Where what is printed goes, and how.
pub struct Out {
    /// A program asked: one JSON value, and no prose.
    pub json: bool,
    color: bool,
    /// How many columns a line may take.
    pub width: usize,
}

impl Out {
    pub fn new(json: bool) -> Self {
        let color = !json
            && std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty())
            && std::io::stdout().is_terminal();
        Self { json, color, width: width() }
    }

    /// A value for a program, or nothing when a person is reading.
    pub fn value(&self, value: &Value) {
        if self.json {
            println!("{value}");
        }
    }

    /// A line for a person, and nothing for a program.
    pub fn line(&self, line: impl AsRef<str>) {
        if !self.json {
            println!("{}", line.as_ref());
        }
    }

    /// The first eight characters of an id, which is what people say to each other.
    pub fn id(&self, id: &str) -> String {
        Cell::dim(short(id)).drawn(self.color)
    }

    /// A word that says how it stands, in colour.
    pub fn state(&self, state: &str) -> String {
        let ink = match state {
            "working" | "open" => Ink::Busy,
            "waiting" => Ink::Warn,
            "done" => Ink::Good,
            "failed" => Ink::Bad,
            _ => Ink::Dim,
        };
        Cell { text: state.to_owned(), ink }.drawn(self.color)
    }

    /// Lines of cells, lined up. The column at `cut` is shortened to fit a narrow
    /// terminal: the title gives way, never the id.
    pub fn table(&self, rows: &[Vec<Cell>], cut: usize) {
        if self.json || rows.is_empty() {
            return;
        }
        let plain: Vec<Vec<String>> =
            rows.iter().map(|row| row.iter().map(|cell| plain(&cell.text)).collect()).collect();
        let mut widths = vec![0; plain.iter().map(Vec::len).max().unwrap_or_default()];
        for row in &plain {
            for (at, cell) in row.iter().enumerate() {
                widths[at] = widths[at].max(cell.chars().count());
            }
        }
        // Two spaces between, and the room that is left for the last column.
        let apart = 2 * widths.len().saturating_sub(1);
        let taken: usize = widths.iter().sum::<usize>() + apart;
        if taken > self.width && cut < widths.len() {
            widths[cut] = widths[cut].saturating_sub(taken - self.width).max(4);
        }
        for row in rows {
            let mut line = String::new();
            for (at, cell) in row.iter().enumerate() {
                let room = widths[at];
                let text = cut_to(&plain_of(cell), room);
                let filled = room - text.chars().count();
                line += &drawn(cell, &text, self.color);
                if at + 1 < row.len() {
                    line += &" ".repeat(filled + 2);
                }
            }
            println!("{}", line.trim_end());
        }
    }
}

impl Cell {
    /// The same cell with what makes it look as it should, if colour is on.
    fn drawn(&self, color: bool) -> String {
        drawn(self, &plain_of(self), color)
    }
}

fn plain_of(cell: &Cell) -> String {
    plain(&cell.text)
}

fn drawn(cell: &Cell, text: &str, color: bool) -> String {
    let code = match cell.ink {
        Ink::Plain => return text.to_owned(),
        Ink::Dim => "2",
        Ink::Good => "32",
        Ink::Warn => "33",
        Ink::Bad => "31",
        Ink::Busy => "36",
    };
    if !color {
        return text.to_owned();
    }
    format!("\x1b[{code}m{text}\x1b[0m")
}

/// Without the colour codes, for measuring.
pub fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut in_code = false;
    for c in text.chars() {
        match (c, in_code) {
            ('\x1b', _) => in_code = true,
            ('m', true) => in_code = false,
            (c, false) => plain.push(c),
            (_, true) => {}
        }
    }
    plain
}

/// A text cut to fit, with a mark that it was.
fn cut_to(text: &str, room: usize) -> String {
    let count = text.chars().count();
    if count <= room {
        return text.to_owned();
    }
    let kept: String = text.chars().take(room.saturating_sub(1)).collect();
    format!("{kept}…")
}

/// How wide the terminal is, or a calm width when nobody says.
fn width() -> usize {
    let columns = std::env::var("COLUMNS").ok().and_then(|columns| columns.parse::<usize>().ok());
    #[cfg(unix)]
    let columns = columns.or_else(|| {
        // Not every terminal says it on the way in.
        let mut size = libc::winsize { ws_row: 0, ws_col: 0, ws_xpixel: 0, ws_ypixel: 0 };
        let asked = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) };
        (asked == 0 && size.ws_col > 0).then_some(size.ws_col as usize)
    });
    columns.filter(|columns| *columns >= 20).unwrap_or(100)
}

/// A short id, for people and for the start of what they type. Those of views begin
/// with the time, so that several made on one day would look the same.
pub fn short(id: &str) -> &str {
    id.get(..8).filter(|_| !id.starts_with("v-")).unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_comes_out_and_goes_away_again() {
        assert_eq!(plain("\x1b[2mab12\x1b[0m"), "ab12");
        let cell = Cell { text: "done".into(), ink: Ink::Good };
        assert_eq!((cell.drawn(false), cell.drawn(true)), ("done".to_owned(), "\x1b[32mdone\x1b[0m".to_owned()));
        assert_eq!(cut_to("a long title", 6), "a lon…");
        assert_eq!(cut_to("short", 8), "short");
        assert_eq!(short("0123456789"), "01234567");
        assert_eq!(short("v-01a2c33069bdb3af"), "v-01a2c33069bdb3af");
    }
}
