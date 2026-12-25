//! An answer as it is written. It arrives in bursts; it is shown at an even
//! pace, word by word, each fading in, and never with half of its markup.
//!
//! Time is in seconds from anywhere, so that all of this can be tested.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;

use tive_proto::{ChatMessage, Role};

use crate::markdown::{self, Block};

/// How long a word takes to appear.
pub const FADE: f64 = 0.22;
/// A burst is spread over a little more than the time to the next.
const SPREAD: f64 = 1.4;
/// What is left when the answer is complete is shown within about this.
const DRAIN: f64 = 0.12;
/// The end of a word that has not arrived is waited for this long.
const PATIENCE: f64 = 0.15;
/// Bytes a second, at the least.
const SLOWEST: f64 = 40.;
/// Nobody wants to watch this much being caught up with.
const TOO_FAR: f64 = 1500.;
/// More than this did not come word by word.
const MOST_AT_ONCE: usize = 240;
/// A longer pause is one of ours, such as a hidden window.
const PAUSE: f64 = 0.4;

/// How much of what arrived is shown.
#[derive(Debug)]
struct Pace {
    shown: f64,
    arrived: usize,
    /// Bytes a second: how fast it is shown, and how fast it arrives.
    speed: f64,
    arrives: f64,
    /// Between bursts.
    gap: f64,
    last_arrival: f64,
    last_step: f64,
    ended: bool,
}

impl Pace {
    fn new(now: f64) -> Self {
        Self {
            shown: 0.,
            arrived: 0,
            speed: 0.,
            arrives: 250.,
            gap: 0.06,
            last_arrival: now,
            last_step: now,
            ended: false,
        }
    }

    fn arrive(&mut self, len: usize, now: f64) {
        if len > self.arrived {
            if self.arrived > 0 {
                let gap = (now - self.last_arrival).clamp(0.01, 0.4);
                let weight = 1. - (-gap / 0.35).exp();
                self.arrives += ((len - self.arrived) as f64 / gap - self.arrives) * weight;
                self.gap += (gap - self.gap) * 0.3;
            }
            self.last_arrival = now;
        }
        self.arrived = len;
        self.shown = self.shown.min(len as f64);
    }

    fn step(&mut self, now: f64) {
        let passed = (now - self.last_step).max(0.);
        self.last_step = now;
        let left = self.arrived as f64 - self.shown;
        if left <= 0. {
            // Not a standing start with the next word.
            self.speed = self.speed.min(self.arrives);
            return;
        }
        if passed > PAUSE || left > TOO_FAR {
            self.shown = self.arrived as f64;
            return;
        }
        let spread = (self.gap * SPREAD).clamp(0.08, 0.35);
        let wanted = match self.ended {
            true => (left / DRAIN).max(self.speed),
            false => (left / spread).min(self.arrives * 2. + left).max(SLOWEST),
        };
        self.speed += (wanted - self.speed) * (1. - (-passed / 0.08).exp());
        self.shown = (self.shown + self.speed.max(SLOWEST) * passed).min(self.arrived as f64);
    }
}

/// The end of the last whole word before `at`.
fn whole_words(text: &str, at: usize) -> usize {
    let at = floor(text, at);
    if at == text.len() && text.ends_with(char::is_whitespace) {
        return at;
    }
    let mut end = 0;
    for (ix, c) in text[..at].char_indices().rev() {
        // Scripts without spaces go letter by letter, as does what is too long to wait for.
        if c.is_whitespace() || !c.is_ascii() || at - ix > 32 {
            end = ix + c.len_utf8();
            break;
        }
    }
    // The space before a word that is not there yet would only move the cursor.
    end
}

fn floor(text: &str, at: usize) -> usize {
    (0..=at.min(text.len())).rev().find(|ix| text.is_char_boundary(*ix)).unwrap_or(0)
}

/// Where the part that can still change starts: after the last blank line that
/// is not inside code and is not followed by more of the same item.
fn settled(text: &str, from: usize) -> usize {
    let mut fence: Option<&str> = None;
    let (mut at, mut found, mut was_blank) = (from, from, false);
    for line in text[from..].split_inclusive('\n') {
        let bare = line.trim_start();
        let is_fence = ["```", "~~~"].into_iter().find(|mark| bare.starts_with(mark));
        if fence.is_none() && was_blank && line.starts_with(|c: char| !c.is_whitespace()) {
            found = at;
        }
        match (fence, is_fence) {
            (None, Some(mark)) => fence = Some(mark),
            (Some(open), Some(mark)) if open == mark && bare.trim_end().len() == 3 => fence = None,
            _ => {}
        }
        was_blank = bare.is_empty() && line.ends_with('\n');
        at += line.len();
    }
    found
}

/// Ends markup that is only begun, and leaves out what would show as such.
fn tidy(text: &str) -> String {
    let mut fence = false;
    let mut start = 0;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_start();
        if bare.starts_with("```") || bare.starts_with("~~~") {
            fence = !fence;
            start = at + line.len();
        } else if bare.trim_end().is_empty() || bare.starts_with(['-', '*', '#', '|', '>', '+']) {
            start = at;
        }
        at += line.len();
    }
    if fence {
        // The beginning of the closing fence is not code.
        let last = text.rfind('\n').map_or(0, |ix| ix + 1);
        let is_closing = !text[last..].is_empty() && text[last..].trim().chars().all(|c| c == '`');
        return if is_closing { text[..last].to_owned() } else { text.to_owned() };
    }
    let mut out = text.to_owned();
    // Half of a pair, or the start of something that says nothing yet.
    for mark in ['*', '~'] {
        if out.chars().rev().take_while(|c| *c == mark).count() == 1 {
            out.pop();
        }
    }
    // A line of nothing but marks says nothing yet, or would turn the one above into a heading.
    let last = out.rfind('\n').map_or(0, |ix| ix + 1);
    if out[last..].trim().chars().all(|c| "`~-=*_#>+|".contains(c)) {
        out.truncate(last);
        if start >= last {
            return out;
        }
    }
    let part = &out[start.min(out.len())..];
    let mut open: Vec<&str> = Vec::new();
    let mut link = None;
    let mut rest = part;
    while !rest.is_empty() {
        let here = part.len() - rest.len();
        let in_code = open.last() == Some(&"`");
        let mark = ["**", "~~", "`"].into_iter().find(|mark| rest.starts_with(mark) && (!in_code || *mark == "`"));
        let len = if let Some(mark) = mark {
            if open.last() == Some(&mark) {
                open.pop();
            } else if !open.contains(&mark) {
                open.push(mark);
            }
            mark.len()
        } else if let Some(escaped) = rest.strip_prefix('\\') {
            1 + escaped.chars().next().map_or(0, char::len_utf8)
        } else {
            if !in_code && rest.starts_with('[') {
                link = Some((here, false));
            } else if let Some((from, _)) = link.filter(|_| rest.starts_with("](")) {
                link = Some((from, true));
            } else if link.is_some_and(|(_, leads)| leads == rest.starts_with(')'))
                && rest.starts_with([')', ']'])
                && rest != "]"
            {
                link = None;
            }
            rest.chars().next().map_or(1, char::len_utf8)
        };
        rest = &rest[len..];
    }
    // Half an address: only what it says.
    if let Some((from, true)) = link {
        let said = part[from + 1..].split("](").next().unwrap_or_default().to_owned();
        let is_picture = part[..from].ends_with('!');
        out.truncate(start + from - usize::from(is_picture));
        if !is_picture {
            out.push_str(&said);
        }
        return out;
    }
    // Or half of what it says.
    if let Some((from, false)) = link {
        let is_picture = part[..from].ends_with('!');
        if out.ends_with(']') {
            out.pop();
        }
        out.replace_range(start + from - usize::from(is_picture)..start + from + 1, "");
    }
    for mark in open.iter().rev() {
        match out.strip_suffix(mark).map(str::len) {
            Some(len) => out.truncate(len),
            None => {
                // `**word **` would not count as an end.
                let kept = if *mark == "`" { out.len() } else { out.trim_end().len() };
                out.truncate(kept);
                out.push_str(mark);
            }
        }
    }
    out
}

#[derive(Debug)]
pub struct Stream {
    pace: Pace,
    /// Bytes of the text that `blocks` are made of.
    cut: usize,
    blocks: Arc<Vec<Block>>,
    /// The first blocks, and the text they come from, that will not change.
    done: (usize, usize),
    /// What appeared lately, counted in the text of all blocks, and when.
    fresh: VecDeque<(Range<usize>, f64)>,
    said: usize,
}

impl Stream {
    pub fn new(now: f64) -> Self {
        Self { pace: Pace::new(now), cut: 0, blocks: Arc::default(), done: (0, 0), fresh: VecDeque::new(), said: 0 }
    }

    /// The text as it has arrived so far, and whether there will be no more.
    pub fn arrive(&mut self, text: &str, ended: bool, now: f64) {
        self.pace.arrive(text.len(), now);
        self.pace.ended |= ended;
        if self.cut > text.len() || !text.is_char_boundary(self.done.1) {
            // Another text than before.
            (self.cut, self.done) = (0, (0, 0));
            self.pace.shown = text.len() as f64;
        }
    }

    /// Shows everything, as something else comes after it.
    pub fn finish(&mut self) {
        self.pace.shown = self.pace.arrived as f64;
        self.pace.ended = true;
    }

    /// Moves on to now. Returns whether there is more to see.
    pub fn step(&mut self, text: &str, now: f64) -> bool {
        self.pace.step(now);
        let at = self.pace.shown as usize;
        let is_all = at >= text.len() && (self.pace.ended || now - self.pace.last_arrival > PATIENCE);
        let cut = if is_all { text.len() } else { whole_words(text, at).max(floor(text, self.cut)) };
        while self.fresh.front().is_some_and(|(_, at)| now - at > FADE) {
            self.fresh.pop_front();
        }
        // The last word can still lose what `tidy` added.
        if cut == self.cut && !(is_all && self.pace.ended && self.done.1 < text.len()) {
            return false;
        }
        self.cut = cut;
        let shown = &text[..cut];
        let from = settled(shown, self.done.1);
        let blocks = Arc::make_mut(&mut self.blocks);
        blocks.truncate(self.done.0);
        if from > self.done.1 {
            blocks.extend(markdown::parse(&shown[self.done.1..from]));
            self.done = (blocks.len(), from);
        }
        if is_all && self.pace.ended {
            blocks.extend(markdown::parse(&shown[from..]));
            self.done = (blocks.len(), cut);
        } else {
            blocks.extend(markdown::parse(&tidy(&shown[from..])));
        }
        let said = blocks.iter().map(Block::length).sum();
        // What was caught up with at once is not news.
        if said > self.said && said - self.said < MOST_AT_ONCE {
            self.fresh.push_back((self.said..said, now));
        }
        self.said = said;
        true
    }

    /// How many of the first blocks will stay as they are.
    pub fn settled(&self) -> usize {
        self.done.0
    }

    pub fn blocks(&self) -> Arc<Vec<Block>> {
        self.blocks.clone()
    }

    /// What is not fully there yet, and how much of it is, from 0 to 1.
    pub fn fresh(&self, now: f64) -> impl Iterator<Item = (Range<usize>, f32)> {
        self.fresh.iter().map(move |(range, at)| (range.clone(), ((now - at) / FADE).clamp(0., 1.) as f32))
    }

    /// Whether anything will look different in a moment without anything arriving.
    pub fn is_moving(&self, now: f64) -> bool {
        self.is_behind() || self.fresh.back().is_some_and(|(_, at)| now - at <= FADE)
    }

    pub fn is_behind(&self) -> bool {
        self.cut < self.pace.arrived || (self.pace.ended && self.done.1 < self.pace.arrived)
    }

    pub fn has_ended(&self) -> bool {
        self.pace.ended
    }
}

/// The answer that is being written in a chat.
#[derive(Debug)]
pub struct Live {
    pub id: String,
    pub stream: Stream,
}

impl Live {
    /// Takes in that a message was added or changed. Shows an answer at an even
    /// pace from its first word on; one that was already going when the chat was
    /// opened is there up to then.
    pub fn follow(live: &mut Option<Self>, messages: &[ChatMessage], at: usize, is_new: bool, now: f64) {
        let Some(message) = messages.get(at) else { return };
        let is_last = at + 1 == messages.len();
        if let Some(live) = live {
            if live.id == message.id {
                return live.stream.arrive(&message.text, !message.is_streaming, now);
            }
            if is_new && is_last {
                // What comes next is not kept waiting.
                live.stream.finish();
            }
        }
        let begins = message.role == Role::Assistant && message.is_streaming && is_last;
        if begins && (is_new || message.text.is_empty()) {
            let mut stream = Stream::new(now);
            stream.arrive(&message.text, false, now);
            *live = Some(Self { id: message.id.clone(), stream });
        }
    }
}

/// Seconds since the first time this was asked.
pub fn seconds() -> f64 {
    static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    START.elapsed().as_secs_f64()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = "Here is **what I found** in `src/main.rs`:\n\n## Causes\n\n- First, the [docs](https://example.com/a) say so\n- Then\n\n  more of it\n\n```rust\nfn main() {\n\n    let x = 1;\n}\n```\n\n1. one\n2. two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nDone — ~~not~~ **really**.";

    /// Plays an answer that comes in bursts, and returns what was seen: time and bytes.
    fn play(burst: usize, every: f64) -> Vec<(f64, usize)> {
        let text = "some words that an agent says ".repeat(60);
        let mut stream = Stream::new(0.);
        let mut seen = Vec::new();
        let mut arrived = 0;
        for frame in 0..100_000 {
            let now = f64::from(frame) / 120.;
            if now >= seen_bursts(arrived, burst) as f64 * every && arrived < text.len() {
                arrived = (arrived + burst).min(text.len());
                stream.arrive(&text[..arrived], arrived == text.len(), now);
            }
            stream.step(&text[..arrived], now);
            seen.push((now, stream.cut));
            if stream.cut == text.len() && !stream.is_moving(now) {
                return seen;
            }
        }
        panic!("it never ends");
    }

    fn seen_bursts(arrived: usize, burst: usize) -> usize {
        arrived / burst
    }

    #[test]
    fn bursts_become_an_even_pace() {
        for (burst, every) in [(12, 0.04), (60, 0.2), (100, 0.35)] {
            let seen = play(burst, every);
            let mut last = 0;
            let mut largest = 0;
            let mut still: f64 = 0.;
            let mut since = 0.;
            for (now, cut) in &seen {
                largest = largest.max(cut - last);
                if *cut > last {
                    since = *now;
                }
                still = still.max(now - since);
                last = *cut;
            }
            // A word or two at a time, without stopping between bursts.
            assert!(largest <= 24, "{burst}: {largest}");
            assert!(still < 0.25 + FADE, "{burst}: {still}");
            // And not long after the last of it came.
            let came = 1800_f64 / burst as f64 * every;
            assert!(seen.last().unwrap().0 < came + 0.9, "{burst}: {:?} for {came}", seen.last());
        }
    }

    #[test]
    fn it_ends_as_if_it_had_come_at_once() {
        let mut stream = Stream::new(0.);
        let mut now = 0.;
        for (ix, _) in ANSWER.char_indices().skip(1) {
            now += 0.02;
            stream.arrive(&ANSWER[..ix], false, now);
            stream.step(&ANSWER[..ix], now);
        }
        stream.arrive(ANSWER, true, now);
        while stream.is_moving(now) {
            now += 0.01;
            stream.step(ANSWER, now);
        }
        assert_eq!(*stream.blocks(), markdown::parse(ANSWER));
        assert_eq!(stream.fresh(now).count(), 0);
    }

    #[test]
    fn half_of_the_markup_is_never_seen() {
        for (ix, _) in ANSWER.char_indices().skip(1) {
            let shown = &ANSWER[..ix];
            for block in markdown::parse(&tidy(shown)) {
                let Block::Code { .. } = block else {
                    let said = block.plain();
                    assert!(!said.contains(['*', '`', '~', ']', '[', '#']), "{said:?} from {shown:?}");
                    continue;
                };
            }
        }
        assert_eq!(tidy("a **bold"), "a **bold**");
        assert_eq!(tidy("a **bold "), "a **bold**");
        assert_eq!(tidy("see [the docs](https://exa"), "see the docs");
        assert_eq!(tidy("```\nlet a = b * c"), "```\nlet a = b * c");
        assert_eq!(tidy("see [the **do"), "see the **do**");
        assert_eq!(tidy("5 * 3 is 15"), "5 * 3 is 15");
    }

    #[test]
    fn what_was_hidden_is_not_played_later() {
        let text = "word ".repeat(100);
        let mut stream = Stream::new(0.);
        stream.arrive(&text, false, 0.);
        stream.step(&text, 0.01);
        assert!(stream.cut < 50);
        stream.step(&text, 5.);
        assert_eq!(stream.cut, text.len());
    }
}
