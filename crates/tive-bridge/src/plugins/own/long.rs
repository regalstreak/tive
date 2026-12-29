//! Text that is too long to be shown at once, such as logs: the file stays where
//! it is, and only the lines in sight are read. It can be searched like any other.

use serde_json::{Value, json};

use super::plain;
use super::table::Bytes;

/// The start of one line in so many is remembered.
const STEP: usize = 64;
/// Of a line, as nobody reads on for ever.
const WIDEST: usize = 2000;
const MOST_FOUND: usize = 100_000;

pub struct Long {
    bytes: Bytes,
    starts: Vec<usize>,
    count: usize,
    pub filter: String,
    /// The number and the start of each line with what is looked for.
    found: Option<Vec<(usize, usize)>>,
}

impl Long {
    pub fn new(bytes: Bytes) -> Self {
        let (mut starts, mut count) = (vec![0], 1);
        for (at, _) in bytes.iter().enumerate().filter(|(_, byte)| **byte == b'\n') {
            // What ends with a line has no other after it.
            if at + 1 < bytes.len() {
                if count % STEP == 0 {
                    starts.push(at + 1);
                }
                count += 1;
            }
        }
        Self { bytes, starts, count, filter: String::new(), found: None }
    }

    pub fn whole(&self) -> usize {
        self.count
    }

    pub fn count(&self) -> usize {
        self.found.as_ref().map_or(self.count, Vec::len)
    }

    /// Whatever their case, as far as plain letters go.
    pub fn filter(&mut self, words: &str) {
        words.clone_into(&mut self.filter);
        if words.is_empty() {
            self.found = None;
            return;
        }
        let words = words.to_lowercase().into_bytes();
        let has = |line: &[u8]| {
            let is_it = |part: &[u8]| part.iter().zip(&words).all(|(a, b)| a.to_ascii_lowercase() == *b);
            line.windows(words.len()).any(is_it)
        };
        let (mut found, mut start) = (Vec::new(), 0);
        for (number, line) in self.bytes.split_inclusive(|byte| *byte == b'\n').enumerate() {
            if has(line) {
                found.push((number, start));
                if found.len() == MOST_FOUND {
                    break;
                }
            }
            start += line.len();
        }
        self.found = Some(found);
    }

    fn line(&self, start: usize) -> &[u8] {
        let rest = &self.bytes[start.min(self.bytes.len())..];
        &rest[..rest.iter().position(|byte| *byte == b'\n').unwrap_or(rest.len())]
    }

    pub fn rows(&self, from: usize, count: usize) -> Vec<Value> {
        let shown = |number: usize, start: usize| {
            let line = self.line(start);
            let is_cut = line.len() > WIDEST;
            let text = plain(String::from_utf8_lossy(&line[..line.len().min(WIDEST)]).trim_end_matches('\r'));
            json!([{"text": (number + 1).to_string(), "tone": "muted"}, if is_cut { text + "…" } else { text }])
        };
        if let Some(found) = &self.found {
            return found.iter().skip(from).take(count).map(|(number, start)| shown(*number, *start)).collect();
        }
        let Some(mut start) = self.starts.get(from / STEP).copied() else { return Vec::new() };
        for _ in 0..from % STEP {
            start += self.line(start).len() + 1;
        }
        let mut rows = Vec::new();
        for number in from..(from + count).min(self.count) {
            rows.push(shown(number, start));
            start += self.line(start).len() + 1;
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_read_from_anywhere_and_found() {
        let text: String = (1..=1000).map(|n| format!("line {n}\r\n")).collect();
        let mut long = Long::new(Bytes::Own(text.into_bytes()));
        assert_eq!((long.whole(), long.count()), (1000, 1000));
        let said = |rows: Vec<Value>| rows.iter().map(|row| row[1].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(said(long.rows(0, 2)), ["line 1", "line 2"]);
        assert_eq!(said(long.rows(700, 1)), ["line 701"]);
        assert_eq!(said(long.rows(998, 9)), ["line 999", "line 1000"]);
        assert!(long.rows(5000, 3).is_empty());
        long.filter("LINE 99");
        assert_eq!(long.count(), 11);
        let last = &long.rows(10, 5)[0];
        assert_eq!((&last[0]["text"], &last[1]), (&json!("999"), &json!("line 999")));
        long.filter("");
        assert_eq!(long.count(), 1000);
        let empty = Long::new(Bytes::Own(Vec::new()));
        assert_eq!(empty.rows(0, 5).len(), 1);
    }
}
