//! What is typed shows before the other computer has said so, where that takes long
//! enough to be felt. Never blindly: a letter is shown early only after the program
//! has shown letters like it since the last return, so a password never is.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use alacritty_terminal::grid::Dimensions as _;
use alacritty_terminal::index::Point;
use alacritty_terminal::term::cell::Flags;

use crate::terminal::{Ink, Terminal};

/// Faster than this, and nobody sees a difference.
const FELT: Duration = Duration::from_millis(30);
/// A guess that is not there after so long was wrong.
const WRONG: Duration = Duration::from_millis(1000);
const MOST: usize = 200;

#[derive(Clone, Copy, Debug)]
struct Guess {
    at: Point,
    letter: char,
    typed: Instant,
}

#[derive(Default)]
pub struct Predicting {
    guesses: VecDeque<Guess>,
    /// A letter came as it was guessed, since the last key that could have changed that.
    is_trusted: bool,
    /// How long letters take to come back.
    delay: Option<Duration>,
}

impl Predicting {
    fn give_up(&mut self) {
        self.guesses.clear();
        self.is_trusted = false;
    }

    pub fn is_shown(&self) -> bool {
        self.is_trusted && self.delay.is_some_and(|delay| delay >= FELT) && !self.guesses.is_empty()
    }

    /// The letter to show in a cell instead of what is there.
    pub fn letter(&self, at: Point) -> Option<char> {
        let shown = self.is_shown().then_some(&self.guesses)?;
        shown.iter().rev().find(|guess| guess.at == at).map(|guess| guess.letter)
    }

    /// Where the cursor will be.
    pub fn cursor(&self) -> Option<Point> {
        self.is_shown().then(|| self.guesses.back().map(Self::after))?
    }

    fn after(guess: &Guess) -> Point {
        Point::new(guess.at.line, guess.at.column + 1)
    }
}

impl Terminal {
    /// Something was typed here and is on its way. True if that is to be drawn.
    pub fn typed(&mut self, bytes: &[u8]) -> bool {
        self.typed_at(bytes, Instant::now())
    }

    fn typed_at(&mut self, bytes: &[u8], now: Instant) -> bool {
        let was_shown = self.predicting.is_shown();
        let letter = std::str::from_utf8(bytes).ok().and_then(|text| {
            let mut chars = text.chars();
            chars.next().filter(|_| chars.next().is_none())
        });
        // Taking back what is not even there yet: it comes and goes on the other side.
        if letter == Some('\x7f') && self.predicting.guesses.pop_back().is_some() {
            return true;
        }
        // Wide letters and marks take more or less than a cell.
        let letter = letter.filter(|letter| (' '..='~').contains(letter) || ('\u{a1}'..='\u{24f}').contains(letter));
        let grid = self.term.grid();
        let at = self.predicting.guesses.back().map_or(grid.cursor.point, Predicting::after);
        let is_free = at.column.0 + 1 < self.term.columns() && {
            let cell = &grid[at.line][at.column];
            // Shells suggest how to go on, and that is typed over.
            let is_hint = cell.flags.contains(Flags::DIM) || crate::terminal::color_of(cell) == Some(Ink::Named(8));
            cell.c == ' ' || is_hint
        };
        match letter.filter(|_| is_free && !self.is_full_screen() && self.predicting.guesses.len() < MOST) {
            Some(letter) => self.predicting.guesses.push_back(Guess { at, letter, typed: now }),
            None => self.predicting.give_up(),
        }
        was_shown || self.predicting.is_shown()
    }

    /// Compares what came with what was guessed.
    pub(crate) fn check_guesses(&mut self, now: Instant) {
        while let Some(guess) = self.predicting.guesses.front().copied() {
            let grid = self.term.grid();
            let is_past = grid.cursor.point >= Predicting::after(&guess);
            let is_there = guess.at.line <= self.term.bottommost_line()
                && guess.at.column <= self.term.last_column()
                && grid[guess.at.line][guess.at.column].c == guess.letter;
            if !(is_there && is_past) {
                break;
            }
            let took = now.duration_since(guess.typed);
            let delay = self.predicting.delay.map_or(took, |known| (known * 3 + took) / 4);
            (self.predicting.delay, self.predicting.is_trusted) = (Some(delay), true);
            self.predicting.guesses.pop_front();
        }
        let patience = self.predicting.delay.map_or(WRONG, |delay| (delay * 3).max(WRONG));
        if self.predicting.guesses.front().is_some_and(|guess| now.duration_since(guess.typed) > patience) {
            self.predicting.give_up();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::Size;

    struct Slow {
        terminal: Terminal,
        now: Instant,
    }

    impl Slow {
        fn new() -> Self {
            let mut slow = Self { terminal: Terminal::new(Size { columns: 20, lines: 4 }), now: Instant::now() };
            slow.say("$ ", 0);
            slow
        }

        fn say(&mut self, text: &str, after: u64) {
            self.now += Duration::from_millis(after);
            self.terminal.advance(text.as_bytes());
            self.terminal.check_guesses(self.now);
        }

        fn types(&mut self, text: &str) {
            for letter in text.chars() {
                self.terminal.typed_at(letter.to_string().as_bytes(), self.now);
            }
        }

        fn shows(&self) -> (String, usize) {
            let screen = self.terminal.screen();
            let line = screen.cursor.map_or(0, |(line, ..)| line);
            let mut text = vec![' '; 20];
            for run in screen.runs.iter().filter(|run| run.line == line) {
                for (at, letter) in run.text.chars().enumerate() {
                    text[run.column + at] = letter;
                }
            }
            (text.iter().collect::<String>().trim_end().to_owned(), screen.cursor.map_or(0, |(_, column, _)| column))
        }
    }

    #[test]
    fn letters_show_at_once_when_the_way_is_long() {
        let mut slow = Slow::new();
        slow.types("l");
        assert_eq!(slow.shows(), ("$".into(), 2), "nothing is known yet");
        slow.say("l", 120);
        slow.types("s -");
        assert_eq!(slow.shows(), ("$ ls -".into(), 6));
        slow.say("s", 120);
        assert_eq!(slow.shows(), ("$ ls -".into(), 6));
        // Taken back before it is there.
        slow.types("\u{7f}");
        assert_eq!(slow.shows(), ("$ ls".into(), 5));
        slow.say(" -\u{8} \u{8}", 100);
        assert_eq!(slow.shows(), ("$ ls".into(), 5));
    }

    #[test]
    fn nothing_shows_early_where_it_would_not_be_felt() {
        let mut near = Slow::new();
        near.types("l");
        near.say("l", 2);
        near.types("s");
        assert_eq!(near.shows(), ("$ l".into(), 3));
    }

    #[test]
    fn a_password_is_never_shown() {
        let mut slow = Slow::new();
        slow.types("s");
        slow.say("s", 200);
        slow.types("u\r");
        slow.say("u\r\nPassword: ", 200);
        slow.types("secret");
        assert_eq!(slow.shows(), ("Password:".into(), 10));
        // Not even if letters are said that happen to come after it.
        slow.say("", 3000);
        assert!(!slow.terminal.predicting.is_shown());
    }

    #[test]
    fn a_wrong_guess_goes_away() {
        let mut slow = Slow::new();
        slow.types("a");
        slow.say("a", 100);
        slow.types("b");
        assert_eq!(slow.shows().0, "$ ab");
        // The program did something else with it.
        slow.say("\r\nmenu> ", 100);
        slow.say(" ", 1200);
        assert_eq!(slow.shows().0, "menu>");
        // What a shell suggests is typed over, other text is not.
        let mut slow = Slow::new();
        slow.types("c");
        slow.say("c\x1b[90md dev\x1b[0m\x1b[5D", 100);
        slow.types("d");
        assert_eq!(slow.shows(), ("$ cd dev".into(), 4));
        slow.say("d\x1b[Kxyz\x1b[3D", 100);
        slow.types("q");
        assert_eq!(slow.shows().0, "$ cdxyz");
    }
}
