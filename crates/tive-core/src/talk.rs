//! Talking back and forth: listens until one has said something and is quiet, sends that,
//! has the answer read out, and listens again. This decides what comes next; the apps
//! have the ears and the voice. They ask every so often, with what they see.

use std::time::{Duration, Instant};

/// How often the apps ask.
pub const BEAT: Duration = Duration::from_millis(200);
/// Whoever says nothing for so long is done. Shorter ones are for thinking.
const QUIET: Duration = Duration::from_millis(1700);
/// So much of it has to be loud, as a door is not a sentence.
const SAID: Duration = Duration::from_millis(500);
/// Nobody is there.
const NOBODY: Duration = Duration::from_secs(25);
/// What was said may have been nothing, and then no agent begins.
const NOTHING_CAME: Duration = Duration::from_secs(5);
/// Longer ones are for the eyes.
const LONGEST: usize = 1500;

#[derive(Clone, Debug, PartialEq)]
pub enum Next {
    Wait,
    /// Turn the microphone on.
    Listen,
    /// End the recording and send what was said.
    Send,
    Say(String),
    /// It is over, and why, if one should know.
    End(Option<&'static str>),
}

/// What an app sees right now.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// How loud it was since the last time, from 0 to 1, while it listens.
    pub level: Option<f32>,
    /// What was said is still being written down or on its way.
    pub writes: bool,
    /// The voice reads something out.
    pub speaks: bool,
    pub busy: bool,
    /// What the agent asks the user, and by which name that is known.
    pub asks: Option<(String, String)>,
    /// The last answer, and by which name that is known.
    pub answer: Option<(String, String)>,
}

#[derive(Debug)]
enum Phase {
    Listens {
        since: Instant,
        floor: f32,
        loud: Duration,
        heard: Option<Instant>,
    },
    /// Until the agent is done, from when nothing was on its way any more.
    Waits {
        idle: Option<Instant>,
    },
    Speaks {
        then_waits: bool,
    },
}

#[derive(Debug)]
pub struct Talk {
    phase: Phase,
    /// What was read out already, or was there before.
    told: Option<String>,
    asked: Option<String>,
}

/// So much of it as one wants to hear.
fn short(text: &str) -> String {
    if text.len() <= LONGEST {
        return text.to_owned();
    }
    let mut end = LONGEST;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let end = text[..end].rfind(['.', '\n', '!', '?']).map_or(end, |at| at + 1);
    format!("{}\nThe rest is in the chat.", text[..end].trim_end())
}

impl Talk {
    /// `answer` is the name of the last one, which is not read out.
    pub fn new(now: Instant, answer: Option<String>) -> Self {
        Self { phase: Self::listens(now), told: answer, asked: None }
    }

    fn listens(now: Instant) -> Phase {
        Phase::Listens { since: now, floor: 1., loud: Duration::ZERO, heard: None }
    }

    /// The user wants to say something now.
    pub fn interrupt(&mut self, now: Instant) -> Next {
        self.phase = Self::listens(now);
        Next::Listen
    }

    /// The user sent it off before being quiet for long enough.
    pub fn sent(&mut self) {
        self.phase = Phase::Waits { idle: None };
    }

    /// In a word, for the bar.
    pub fn doing(&self) -> &'static str {
        match self.phase {
            Phase::Listens { .. } => "Listening…",
            Phase::Waits { .. } => "Working…",
            Phase::Speaks { .. } => "Speaking…",
        }
    }

    pub fn next(&mut self, now: Instant, seen: Seen) -> Next {
        match &mut self.phase {
            Phase::Listens { since, floor, loud, heard } => {
                let Some(level) = seen.level else {
                    // The microphone did not come on, or someone turned it off.
                    let is_late = now.duration_since(*since) > Duration::from_secs(3);
                    return if is_late && !seen.writes { Next::End(None) } else { Next::Wait };
                };
                *floor = floor.min(level).max(0.02) + 0.002;
                if level > (*floor + 0.22).clamp(0.3, 0.8) {
                    *loud += BEAT;
                    *heard = Some(now);
                }
                match heard {
                    Some(at) if *loud >= SAID && now.duration_since(*at) >= QUIET => {
                        self.phase = Phase::Waits { idle: None };
                        Next::Send
                    }
                    _ if now.duration_since(*since) > NOBODY && *loud < SAID => {
                        Next::End(Some("Nobody said anything, so this does not listen any more"))
                    }
                    _ => Next::Wait,
                }
            }
            Phase::Waits { idle } => {
                if let Some((id, question)) = seen.asks.filter(|(id, _)| self.asked.as_ref() != Some(id)) {
                    self.asked = Some(id);
                    self.phase = Phase::Speaks { then_waits: true };
                    return Next::Say(format!("It needs you. {}", short(&question)));
                }
                if seen.busy || seen.writes {
                    *idle = None;
                    return Next::Wait;
                }
                if let Some((id, text)) = seen.answer.filter(|(id, _)| self.told.as_ref() != Some(id)) {
                    self.told = Some(id);
                    self.phase = Phase::Speaks { then_waits: false };
                    return Next::Say(short(&text));
                }
                let since = *idle.get_or_insert(now);
                if now.duration_since(since) < NOTHING_CAME { Next::Wait } else { self.interrupt(now) }
            }
            Phase::Speaks { .. } if seen.speaks => Next::Wait,
            Phase::Speaks { then_waits: true } => {
                self.phase = Phase::Waits { idle: None };
                Next::Wait
            }
            Phase::Speaks { then_waits: false } => self.interrupt(now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Room {
        talk: Talk,
        now: Instant,
    }

    impl Room {
        /// So many beats of the same; what came of the last one, or of the first that is not to wait.
        fn hears(&mut self, beats: usize, seen: Seen) -> Next {
            for _ in 0..beats {
                self.now += BEAT;
                let next = self.talk.next(self.now, seen.clone());
                if next != Next::Wait {
                    return next;
                }
            }
            Next::Wait
        }
    }

    fn room() -> Room {
        let now = Instant::now();
        Room { talk: Talk::new(now, Some("old".into())), now }
    }

    fn loud(level: f32) -> Seen {
        Seen { level: Some(level), ..Seen::default() }
    }

    fn named(name: &str, text: &str) -> Option<(String, String)> {
        Some((name.into(), text.into()))
    }

    #[test]
    fn it_goes_back_and_forth() {
        let mut room = room();
        assert_eq!(room.hears(10, loud(0.05)), Next::Wait);
        assert_eq!(room.hears(8, loud(0.7)), Next::Wait);
        assert_eq!(room.hears(5, loud(0.1)), Next::Wait, "a pause to think");
        assert_eq!(room.hears(8, loud(0.6)), Next::Wait);
        assert_eq!(room.hears(12, loud(0.1)), Next::Send);
        let old = named("old", "from before");
        assert_eq!(room.hears(20, Seen { writes: true, answer: old.clone(), ..Seen::default() }), Next::Wait);
        assert_eq!(room.hears(90, Seen { busy: true, answer: named("new", "Half"), ..Seen::default() }), Next::Wait);
        let asks = Seen { busy: true, asks: named("q1", "Run this?"), ..Seen::default() };
        assert_eq!(room.hears(1, asks.clone()), Next::Say("It needs you. Run this?".into()));
        assert_eq!(room.hears(5, Seen { speaks: true, ..asks.clone() }), Next::Wait);
        assert_eq!(room.hears(50, asks), Next::Wait, "it asks once");
        let done = Seen { answer: named("new", "Whole."), ..Seen::default() };
        assert_eq!(room.hears(3, done.clone()), Next::Say("Whole.".into()));
        assert_eq!(room.hears(30, Seen { speaks: true, ..done.clone() }), Next::Wait);
        assert_eq!(room.hears(1, done), Next::Listen);
    }

    #[test]
    fn it_ends_when_nobody_is_there_and_goes_on_after_nothing() {
        let mut quiet = room();
        // A noisy room is not somebody speaking.
        assert!(matches!(quiet.hears(200, loud(0.4)), Next::End(Some(_))));
        let mut off = room();
        assert_eq!(off.hears(100, Seen::default()), Next::End(None));

        let mut unclear = room();
        unclear.hears(5, loud(0.05));
        unclear.hears(8, loud(0.8));
        assert_eq!(unclear.hears(12, loud(0.05)), Next::Send);
        let nothing = Seen { answer: named("old", "from before"), ..Seen::default() };
        assert_eq!(unclear.hears(100, nothing), Next::Listen);
    }

    #[test]
    fn long_answers_end_with_a_sentence() {
        let text = "One sentence. ".repeat(300);
        let said = short(&text);
        assert!(said.len() < LONGEST + 40 && said.ends_with("One sentence.\nThe rest is in the chat."), "{said}");
        assert!(!short(&"ä".repeat(2000)).is_empty());
    }
}
