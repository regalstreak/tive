//! Going through a terminal by keyboard, as in vi: a cursor that goes anywhere
//! in what it showed, to select, search and copy.

use alacritty_terminal::grid::{Dimensions as _, Scroll};
use alacritty_terminal::index::{Direction, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::search::RegexSearch;
use alacritty_terminal::vi_mode::ViMotion;

use crate::terminal::{Key, Terminal};

/// What is typed on the way: a search, a count, or a letter to find.
#[derive(Default)]
pub struct CopyMode {
    /// The search that is being typed, and whether it goes back.
    typing: Option<(String, bool)>,
    /// The last one, for `n`.
    found: Option<(String, bool)>,
    count: String,
    /// `f` or `t` waits for its letter.
    letter: Option<char>,
}

/// What came of a key.
#[derive(Clone, Debug, PartialEq)]
pub enum Did {
    Moved,
    /// This goes on the clipboard, and it is over.
    Copied(String),
    Left,
}

/// As words, not as a pattern.
fn literal(words: &str) -> String {
    let special = |c: char| r"\.+*?()|[]{}^$#&-~".contains(c);
    words.chars().flat_map(|c| special(c).then_some('\\').into_iter().chain([c])).collect()
}

impl Terminal {
    pub fn is_in_copy_mode(&self) -> bool {
        self.term.mode().contains(TermMode::VI)
    }

    pub fn toggle_copy_mode(&mut self) {
        self.copy_mode = CopyMode::default();
        self.term.toggle_vi_mode();
        if !self.is_in_copy_mode() {
            self.term.selection = None;
            self.term.scroll_display(Scroll::Bottom);
        }
    }

    /// What it says at the foot while it is on.
    pub fn copy_mode_says(&self) -> String {
        match (&self.copy_mode.typing, self.term.selection.is_some()) {
            (Some((words, back)), _) => format!("{}{words}", if *back { "?" } else { "/" }),
            (None, true) => "y copy  ·  o other end  ·  esc let go".into(),
            (None, false) => "v select  ·  V lines  ·  / search  ·  esc done".into(),
        }
    }

    fn select(&mut self, kind: SelectionType) {
        // The same key again lets go.
        if self.term.selection.as_ref().is_some_and(|selection| selection.ty == kind) {
            self.term.selection = None;
            return;
        }
        match &mut self.term.selection {
            Some(selection) => selection.ty = kind,
            None => {
                let mut selection = Selection::new(kind, self.term.vi_mode_cursor.point, Side::Left);
                selection.include_all();
                self.term.selection = Some(selection);
            }
        }
    }

    fn search(&mut self, words: &str, back: bool) {
        let Ok(mut pattern) = RegexSearch::new(&literal(words)) else { return };
        let direction = if back { Direction::Left } else { Direction::Right };
        let at = self.term.vi_mode_cursor.point;
        // From the next cell on, or it would find where it is.
        let from = match back {
            true => at.sub(&self.term, alacritty_terminal::index::Boundary::None, 1),
            false => at.add(&self.term, alacritty_terminal::index::Boundary::None, 1),
        };
        if let Some(found) = self.term.search_next(&mut pattern, from, direction, Side::Left, None) {
            self.go(*found.start());
        }
    }

    fn go(&mut self, to: Point) {
        self.term.vi_goto_point(to);
        if let Some(selection) = &mut self.term.selection {
            selection.update(to, Side::Left);
            selection.include_all();
        }
    }

    fn page(&mut self, lines: i32) {
        self.term.scroll_display(Scroll::Delta(lines));
        let mut point = self.term.vi_mode_cursor.point;
        let (top, bottom) = (self.term.topmost_line(), self.term.bottommost_line());
        point.line = (point.line - lines).clamp(top, bottom);
        self.go(point);
    }

    /// All of it, also what is out of sight.
    pub fn select_all(&mut self) {
        let start = Point::new(self.term.topmost_line(), alacritty_terminal::index::Column(0));
        let end = Point::new(self.term.bottommost_line(), self.term.last_column());
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(end, Side::Right);
        self.term.selection = Some(selection);
    }

    /// A key in copy mode. All of them are for it.
    pub fn copy_mode_key(&mut self, key: &Key) -> Did {
        let typed = key.text.clone().unwrap_or_default();
        if let Some((words, back)) = &mut self.copy_mode.typing {
            match &*key.name {
                "escape" => self.copy_mode.typing = None,
                "backspace" => drop(words.pop()),
                "enter" => {
                    let (words, back) = (std::mem::take(words), *back);
                    self.copy_mode.typing = None;
                    if !words.is_empty() {
                        self.search(&words, back);
                        self.copy_mode.found = Some((words, back));
                    }
                }
                _ if !key.control && !key.command => words.push_str(&typed),
                _ => {}
            }
            return Did::Moved;
        }
        if let Some(way) = self.copy_mode.letter.take() {
            let at = self.term.vi_mode_cursor.point;
            let next = at.add(&self.term, alacritty_terminal::index::Boundary::None, 1);
            let found = self.term.inline_search_right(next, &typed).ok().filter(|found| found.line == at.line);
            if let Some(mut found) = found {
                if way == 't' {
                    found = found.sub(&self.term, alacritty_terminal::index::Boundary::None, 1);
                }
                self.go(found);
            }
            return Did::Moved;
        }
        let half = self.size().lines as i32 / 2;
        let name = if typed.is_empty() || key.control { &*key.name } else { &*typed };
        if key.control {
            match name {
                "u" => self.page(half),
                "d" => self.page(-half),
                "b" => self.page(2 * half),
                "f" => self.page(-2 * half),
                "v" => self.select(SelectionType::Block),
                "c" => return self.leave(),
                _ => {}
            }
            return Did::Moved;
        }
        if name.len() == 1
            && name.starts_with(|c: char| c.is_ascii_digit())
            && (name != "0" || !self.copy_mode.count.is_empty())
        {
            if self.copy_mode.count.len() < 4 {
                self.copy_mode.count.push_str(name);
            }
            return Did::Moved;
        }
        let times = std::mem::take(&mut self.copy_mode.count).parse::<usize>().unwrap_or(1);
        let motion = match name {
            "h" | "left" => ViMotion::Left,
            "l" | "right" => ViMotion::Right,
            "k" | "up" => ViMotion::Up,
            "j" | "down" => ViMotion::Down,
            "0" | "home" => ViMotion::First,
            "$" | "end" => ViMotion::Last,
            "^" => ViMotion::FirstOccupied,
            "H" => ViMotion::High,
            "M" => ViMotion::Middle,
            "L" => ViMotion::Low,
            "b" => ViMotion::SemanticLeft,
            "w" => ViMotion::SemanticRight,
            "e" => ViMotion::SemanticRightEnd,
            "B" => ViMotion::WordLeft,
            "W" => ViMotion::WordRight,
            "E" => ViMotion::WordRightEnd,
            "%" => ViMotion::Bracket,
            "{" => ViMotion::ParagraphUp,
            "}" => ViMotion::ParagraphDown,
            other => return self.other_key(other, 2 * half),
        };
        (0..times).for_each(|_| self.term.vi_motion(motion));
        Did::Moved
    }

    fn leave(&mut self) -> Did {
        self.toggle_copy_mode();
        Did::Left
    }

    fn other_key(&mut self, key: &str, page: i32) -> Did {
        let column = self.term.vi_mode_cursor.point.column;
        match key {
            "g" => self.go(Point::new(self.term.topmost_line(), column)),
            "G" => self.go(Point::new(self.term.bottommost_line(), column)),
            "pageup" => self.page(page),
            "pagedown" => self.page(-page),
            "v" => self.select(SelectionType::Simple),
            "V" => self.select(SelectionType::Lines),
            "o" => {
                let ends = self.term.selection.as_ref().and_then(|selection| selection.to_range(&self.term));
                if let Some(ends) = ends {
                    let at = self.term.vi_mode_cursor.point;
                    let (from, to) = if at == ends.start { (ends.start, ends.end) } else { (ends.end, ends.start) };
                    let kind = self.term.selection.as_ref().map_or(SelectionType::Simple, |selection| selection.ty);
                    self.term.selection = Some(Selection::new(kind, from, Side::Left));
                    self.go(to);
                }
            }
            "/" => self.copy_mode.typing = Some((String::new(), false)),
            "?" => self.copy_mode.typing = Some((String::new(), true)),
            "n" | "N" => {
                if let Some((words, back)) = self.copy_mode.found.clone() {
                    self.search(&words, back != (key == "N"));
                }
            }
            "f" | "t" => self.copy_mode.letter = key.chars().next(),
            "y" | "enter" => {
                let text = self.term.selection_to_string().filter(|text| !text.is_empty());
                self.leave();
                return text.map_or(Did::Left, Did::Copied);
            }
            "escape" if self.term.selection.is_some() => self.term.selection = None,
            "escape" | "q" => return self.leave(),
            _ => {}
        }
        Did::Moved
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
        terminal.output(&json!({"data": BASE64_STANDARD.encode(text)}));
        terminal.toggle_copy_mode();
        terminal
    }

    /// Keys as they are typed, and those with a name in brackets.
    fn press(terminal: &mut Terminal, keys: &str) -> Did {
        let mut last = Did::Moved;
        for word in keys.split(' ') {
            let named = word.strip_prefix('<').and_then(|word| word.strip_suffix('>'));
            let all = named.map_or_else(|| word.chars().map(String::from).collect(), |name| vec![name.to_owned()]);
            for name in all {
                let text = named.is_none().then(|| name.clone());
                last = terminal.copy_mode_key(&Key { name, text, ..Key::default() });
            }
        }
        last
    }

    #[test]
    fn words_and_lines_are_copied_by_keyboard() {
        let text = "one two three\r\nfour five\r\n$ ";
        assert_eq!(press(&mut terminal(text), "gg0wvey"), Did::Copied("two".into()));
        assert_eq!(press(&mut terminal(text), "g0Vjy"), Did::Copied("one two three\nfour five\n".into()));
        assert_eq!(press(&mut terminal(text), "g02wvy"), Did::Copied("t".into()));
        assert_eq!(press(&mut terminal(text), "g0fevoy"), Did::Copied("e".into()));
    }

    #[test]
    fn a_search_goes_through_what_is_out_of_sight_and_is_no_pattern() {
        let lines: String = (0..40).map(|n| format!("line {n} (x)\r\n")).collect();
        let mut all = terminal(&lines);
        press(&mut all, "?");
        assert_eq!(all.copy_mode_says(), "?");
        press(&mut all, "9");
        press(&mut all, "<space>");
        press(&mut all, "<enter>");
        let line = |terminal: &mut Terminal| {
            let did = press(terminal, "0Vy");
            terminal.toggle_copy_mode();
            did
        };
        assert_eq!(line(&mut all), Did::Copied("line 39 (x)\n".into()));
        press(&mut all, "?");
        press(&mut all, "2");
        press(&mut all, "(");
        press(&mut all, "<backspace>");
        press(&mut all, "<enter> n");
        assert!(matches!(line(&mut all), Did::Copied(_)));
    }

    #[test]
    fn it_is_left_in_steps_and_all_can_be_selected() {
        let mut one = terminal("a\r\nb");
        press(&mut one, "v");
        assert_eq!(press(&mut one, "<escape>"), Did::Moved);
        assert_eq!(press(&mut one, "<escape>"), Did::Left);
        assert!(!one.is_in_copy_mode());
        one.select_all();
        assert_eq!(one.term.selection_to_string().unwrap().trim_end(), "a\nb");
    }
}
