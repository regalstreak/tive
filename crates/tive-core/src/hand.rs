//! A terminal in the hand: text is picked by holding it and pulling at its ends.
//! Places are those of the screen.

use alacritty_terminal::grid::Dimensions as _;
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};

use crate::links::Lead;
use crate::terminal::Terminal;

/// A line of the screen, which can be out of sight, and a column.
pub type Cell = (i32, usize);

impl Terminal {
    fn offset(&self) -> i32 {
        self.term.grid().display_offset() as i32
    }

    fn point(&self, (line, column): Cell) -> Point {
        let line = Line(line - self.offset()).clamp(self.term.topmost_line(), self.term.bottommost_line());
        Point::new(line, Column(column.min(self.size().columns - 1)))
    }

    fn cell(&self, point: Point) -> Cell {
        (point.line.0 + self.offset(), point.column.0)
    }

    /// Picks the word there.
    pub fn pick(&mut self, at: Cell) {
        let point = self.point(at);
        self.term.selection = Some(Selection::new(SelectionType::Semantic, point, Side::Left));
        // As letters from here on, or pulling at it would jump from word to word.
        if let Some((start, end)) = self.picked_range() {
            self.pick_between(start, end);
        }
    }

    fn pick_between(&mut self, one: Point, other: Point) {
        let mut selection = Selection::new(SelectionType::Simple, one.min(other), Side::Left);
        selection.update(one.max(other), Side::Right);
        self.term.selection = Some(selection);
    }

    fn picked_range(&self) -> Option<(Point, Point)> {
        let range = self.term.selection.as_ref()?.to_range(&self.term)?;
        Some((range.start, range.end))
    }

    /// Moves one end of what is picked, or the other one once they have passed each other.
    /// Says whether the end that is held is the first now.
    pub fn stretch(&mut self, to: Cell, first: bool) -> bool {
        let Some((start, end)) = self.picked_range() else { return first };
        let (stays, moves) = (if first { end } else { start }, self.point(to));
        self.pick_between(stays, moves);
        if moves == stays { first } else { moves < stays }
    }

    /// Where what is picked starts and ends.
    pub fn picked(&self) -> Option<(Cell, Cell)> {
        self.picked_range().map(|(start, end)| (self.cell(start), self.cell(end)))
    }

    pub fn picked_text(&self) -> Option<String> {
        self.term.selection_to_string().filter(|text| !text.is_empty())
    }

    pub fn let_go(&mut self) {
        self.term.selection = None;
    }

    /// How far it is scrolled back, and how far it could be.
    pub fn scrolled(&self) -> (usize, usize) {
        (self.term.grid().display_offset(), self.term.history_size())
    }

    /// What leads somewhere there.
    pub fn lead(&self, at: Cell) -> Option<(String, Lead)> {
        self.lead_at(self.point(at))
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::prelude::BASE64_STANDARD;
    use serde_json::json;

    use super::*;
    use crate::terminal::Size;

    fn terminal(text: &str) -> Terminal {
        let mut terminal = Terminal::new(Size { columns: 20, lines: 4 });
        terminal.output(&json!({"data": BASE64_STANDARD.encode(text.replace('\n', "\r\n"))}));
        terminal
    }

    #[test]
    fn a_word_is_picked_and_pulled_at_both_ends() {
        let mut terminal = terminal("one two three\nfour five");
        terminal.pick((0, 5));
        assert_eq!(terminal.picked_text().as_deref(), Some("two"));
        assert_eq!(terminal.picked(), Some(((0, 4), (0, 6))));
        assert!(!terminal.stretch((1, 3), false));
        assert_eq!(terminal.picked_text().as_deref(), Some("two three\nfour"));
        // Past the other end, the one that is held is the first.
        assert!(terminal.stretch((0, 0), false));
        assert_eq!(terminal.picked_text().as_deref(), Some("one t"));
        assert!(terminal.stretch((0, 4), true), "it goes on from there");
        terminal.let_go();
        assert_eq!((terminal.picked(), terminal.picked_text()), (None, None));
    }
}
