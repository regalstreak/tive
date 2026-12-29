//! Finding words in all that a terminal showed, also over lines that it broke.

use alacritty_terminal::grid::Dimensions as _;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;

use crate::terminal::Terminal;

/// More would say nothing that one more word does not.
const MOST: usize = 10_000;

/// The words that are looked for, and where they are.
#[derive(Default)]
pub struct Finding {
    words: String,
    /// From the first cell to the last one.
    at: Vec<(Point, Point)>,
    shown: usize,
    /// Something was printed since.
    pub(crate) is_stale: bool,
}

impl Terminal {
    /// Marks all places with these words, whatever their case, and goes to the latest.
    pub fn find(&mut self, words: &str) {
        self.finding = Finding { words: words.to_lowercase(), ..Finding::default() };
        self.finding.at = self.places();
        self.finding.shown = self.finding.at.len().saturating_sub(1);
        self.show_found();
    }

    /// Up is earlier.
    pub fn step_found(&mut self, by: isize) {
        self.look_again();
        let count = self.finding.at.len() as isize;
        if count > 0 {
            self.finding.shown = (self.finding.shown as isize + by).rem_euclid(count) as usize;
            self.show_found();
        }
    }

    /// After something was printed. What is in sight stays there.
    pub fn look_again(&mut self) {
        if std::mem::take(&mut self.finding.is_stale) && !self.finding.words.is_empty() {
            self.finding.at = self.places();
            self.finding.shown = self.finding.shown.min(self.finding.at.len().saturating_sub(1));
        }
    }

    /// "3 of 12", from the top.
    pub fn found_says(&self) -> String {
        match self.finding.at.len() {
            _ if self.finding.words.is_empty() => String::new(),
            0 => "None".into(),
            MOST => format!("{} of many", self.finding.shown + 1),
            count => format!("{} of {count}", self.finding.shown + 1),
        }
    }

    /// Those between two lines, and whether it is the one that is shown.
    pub(crate) fn found_between(&self, top: Line, bottom: Line) -> impl Iterator<Item = (Point, Point, bool)> + '_ {
        let all = &self.finding.at;
        let first = all.partition_point(|(_, end)| end.line < top);
        let here = all[first..].iter().take_while(move |(start, _)| start.line <= bottom);
        here.enumerate().map(move |(ix, (start, end))| (*start, *end, first + ix == self.finding.shown))
    }

    fn show_found(&mut self) {
        if let Some((start, _)) = self.finding.at.get(self.finding.shown).copied() {
            let lines = self.size().lines as i32;
            let top = -(self.term.grid().display_offset() as i32);
            // One that is in sight does not move anything.
            if !(top..top + lines).contains(&start.line.0) {
                let to = start.line.0 - lines / 2;
                self.term.scroll_display(alacritty_terminal::grid::Scroll::Delta(top - to));
            }
        }
    }

    fn places(&self) -> Vec<(Point, Point)> {
        let words: Vec<char> = self.finding.words.chars().collect();
        let (mut found, mut text, mut cells) = (Vec::new(), Vec::new(), Vec::new());
        if words.is_empty() {
            return found;
        }
        let grid = self.term.grid();
        let last = self.term.last_column();
        for line in self.term.topmost_line().0..=self.term.bottommost_line().0 {
            let row = &grid[Line(line)];
            for column in 0..=last.0 {
                let cell = &row[Column(column)];
                if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    continue;
                }
                // One letter can become several in lower case.
                for letter in cell.c.to_lowercase() {
                    text.push(letter);
                    cells.push(Point::new(Line(line), Column(column)));
                }
            }
            if row[last].flags.contains(Flags::WRAPLINE) {
                continue;
            }
            let mut from = 0;
            while from + words.len() <= text.len() {
                if text[from..].starts_with(&words) {
                    let (start, mut end) = (cells[from], cells[from + words.len() - 1]);
                    if grid[end].flags.contains(Flags::WIDE_CHAR) {
                        end.column += 1;
                    }
                    found.push((start, end));
                    from += words.len();
                } else {
                    from += 1;
                }
                if found.len() == MOST {
                    return found;
                }
            }
            text.clear();
            cells.clear();
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::prelude::BASE64_STANDARD;
    use serde_json::json;

    use crate::terminal::{Ink, Size, Terminal};

    fn say(terminal: &mut Terminal, text: &str) {
        terminal.output(&json!({"data": BASE64_STANDARD.encode(text)}));
    }

    #[test]
    fn words_are_found_over_broken_lines_and_marked_in_sight() {
        let mut terminal = Terminal::new(Size { columns: 10, lines: 4 });
        say(&mut terminal, "Error one\r\n");
        (0..20).for_each(|n| say(&mut terminal, &format!("line {n}\r\n")));
        say(&mut terminal, "12345678 error\r\n漢 ERROR 漢");
        terminal.find("error");
        assert_eq!(terminal.found_says(), "3 of 3");
        let marks = |terminal: &Terminal| {
            let fills = terminal.screen().fills;
            let hits = fills.into_iter().filter(|(.., ink)| matches!(ink, Ink::Hit | Ink::Shown));
            hits.collect::<Vec<_>>()
        };
        // The one in the middle goes over the end of a line.
        assert_eq!(marks(&terminal), [(0, 9..10, Ink::Hit), (1, 0..4, Ink::Hit), (2, 3..8, Ink::Shown)]);
        terminal.step_found(1);
        assert_eq!(terminal.found_says(), "1 of 3");
        assert!(marks(&terminal).iter().any(|(.., ink)| *ink == Ink::Shown), "it was scrolled to");
        say(&mut terminal, "\r\nerror\r\n");
        terminal.look_again();
        assert_eq!(terminal.found_says(), "1 of 4");
        terminal.find("漢");
        assert_eq!(terminal.found_says(), "2 of 2");
        terminal.find("nowhere");
        assert_eq!(terminal.found_says(), "None");
        terminal.find("");
        assert!(marks(&terminal).is_empty() && terminal.found_says().is_empty());
    }
}
