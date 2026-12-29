//! What programs in a terminal say about themselves, beside what they print: how
//! far they are, that a command began or ended, and what the user should hear of.
//! All of it are well-known sequences (`OSC 9`, `99`, `133` and `777`).

use serde::Serialize;

/// Nothing that is meant for us is longer. The rest of such a one is left out.
const LONGEST: usize = 4096;
/// Of what is shown to the user.
const WORDS: usize = 300;

/// How a program stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stand {
    Working,
    Waiting,
    Done,
    Failed,
}

impl Stand {
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "working" => Self::Working,
            "waiting" => Self::Waiting,
            "done" => Self::Done,
            "failed" => Self::Failed,
            _ => return None,
        })
    }

    pub fn is_over(self) -> bool {
        matches!(self, Self::Done | Self::Failed)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Says {
    pub stand: Stand,
    /// Of a hundred.
    pub progress: Option<u8>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// None takes back what was said.
    Stands(Option<Says>),
    Notice {
        title: String,
        text: String,
    },
    /// The shell runs a command: which one, if it says so.
    Begins(Option<String>),
    /// It ended, with its code if the shell says that.
    Ends(Option<i64>),
}

/// Reads along. A sequence may come in several pieces.
#[derive(Default)]
pub struct Listener {
    /// The start of one that is not over.
    held: Vec<u8>,
    /// It is too long to be for us, and only its end is waited for.
    skips: bool,
    /// Of a notice that comes in parts: title and text.
    parts: (String, String),
}

/// The command that begins, as fish and others say it: `C;cmdline_url=npm%20run%20dev`.
fn command_line(rest: &str) -> Option<String> {
    let told = rest.split_once(';')?.1;
    let line = match told.strip_prefix("cmdline_url=") {
        Some(line) => percent_encoding::percent_decode_str(line).decode_utf8().ok()?.into_owned(),
        None => told.strip_prefix("cmdline=")?.trim_matches(['\'', '"']).to_owned(),
    };
    let line = line.trim();
    (!line.is_empty() && line.len() < 2000 && !line.contains(char::is_control)).then(|| line.to_owned())
}

/// Words as they can be shown: one line, and not a long one.
pub fn shown(text: &str) -> String {
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(WORDS).collect()
}

impl Listener {
    pub fn take(&mut self, bytes: &[u8]) -> Vec<Heard> {
        let mut heard = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            // Most of what is printed is only that.
            if self.held.is_empty() {
                let Some(next) = bytes[at..].iter().position(|byte| *byte == 0x1b) else { break };
                at += next;
            }
            let byte = bytes[at];
            at += 1;
            let is_open = self.held.len() >= 2;
            match (byte, self.held.last()) {
                // The end of one: BEL, or ESC and a backslash.
                (7, _) if is_open => self.over(0, &mut heard),
                (b'\\', Some(0x1b)) if is_open => self.over(1, &mut heard),
                // Whatever else follows ESC has ended it, and may begin the next.
                (b']', Some(0x1b)) => {
                    self.held.clear();
                    self.held.extend(b"\x1b]");
                    self.skips = false;
                }
                (0x1b, _) if !is_open => self.held = vec![0x1b],
                (_, Some(0x1b)) => self.held.clear(),
                _ if is_open && (self.skips || self.held.len() >= LONGEST) && byte != 0x1b => {
                    self.skips = true;
                }
                _ if is_open => self.held.push(byte),
                _ => {}
            }
        }
        heard
    }

    /// One is complete, but for so many bytes at its end.
    fn over(&mut self, extra: usize, heard: &mut Vec<Heard>) {
        let held = std::mem::take(&mut self.held);
        if !std::mem::take(&mut self.skips)
            && let Ok(said) = std::str::from_utf8(&held[2..held.len() - extra])
        {
            heard.extend(self.read(said));
        }
    }

    fn read(&mut self, said: &str) -> Option<Heard> {
        let (number, rest) = said.split_once(';')?;
        match number {
            "9" => {
                let mut words = rest.splitn(3, ';');
                let first = words.next()?;
                if first == "4" {
                    return Some(Heard::Stands(progress(words.next()?, words.next())));
                }
                // Others of these have a number first and are about other things.
                let is_other = first.parse::<u32>().is_ok() && rest.contains(';');
                notice("", rest).filter(|_| !is_other)
            }
            "777" => {
                let (title, text) = rest.strip_prefix("notify;")?.split_once(';')?;
                notice(title, text)
            }
            "99" => self.part(rest),
            "133" => match rest.split(';').collect::<Vec<_>>()[..] {
                ["C", ..] => Some(Heard::Begins(command_line(rest))),
                ["D", code, ..] => Some(Heard::Ends(code.parse().ok())),
                ["D"] => Some(Heard::Ends(None)),
                _ => None,
            },
            _ => None,
        }
    }

    /// A notice as Kitty has it, `about;words`, in one part or several.
    fn part(&mut self, rest: &str) -> Option<Heard> {
        let (about, words) = rest.split_once(';')?;
        let about = |key: &str| about.split(':').filter_map(|one| one.split_once('=')).find(|(k, _)| *k == key);
        let words = match about("e") {
            Some((_, "1")) => {
                let bytes = base64::Engine::decode(&base64::prelude::BASE64_STANDARD, words).ok()?;
                String::from_utf8(bytes).ok()?
            }
            _ => words.to_owned(),
        };
        match about("p").map_or("title", |(_, kind)| kind) {
            "title" => self.parts.0 += &words,
            "body" => self.parts.1 += &words,
            // Asks what we can do, or closes one.
            _ => return None,
        }
        if about("d").is_some_and(|(_, done)| done == "0") {
            for part in [&mut self.parts.0, &mut self.parts.1] {
                *part = part.chars().take(LONGEST).collect();
            }
            return None;
        }
        let (title, text) = std::mem::take(&mut self.parts);
        if text.is_empty() { notice("", &title) } else { notice(&title, &text) }
    }
}

fn notice(title: &str, text: &str) -> Option<Heard> {
    let (title, text) = (shown(title), shown(text));
    (!title.is_empty() || !text.is_empty()).then_some(Heard::Notice { title, text })
}

/// `OSC 9;4;state;percent`: 0 takes it away, 1 is usual, 2 failed, 3 does not know how far, 4 waits.
fn progress(state: &str, percent: Option<&str>) -> Option<Says> {
    let progress = percent.and_then(|n| n.trim().parse::<u8>().ok()).map(|n| n.min(100));
    let (stand, progress) = match state {
        "1" => (Stand::Working, progress.or(Some(0))),
        "2" => (Stand::Failed, progress.filter(|n| *n > 0)),
        "3" => (Stand::Working, None),
        "4" => (Stand::Waiting, progress.filter(|n| *n > 0)),
        _ => return None,
    };
    Some(Says { stand, progress, message: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Vec<Heard> {
        Listener::default().take(text.as_bytes())
    }

    fn told(title: &str, text: &str) -> Heard {
        Heard::Notice { title: title.into(), text: text.into() }
    }

    #[test]
    fn progress_and_commands_are_heard() {
        let says = |stand, progress| Heard::Stands(Some(Says { stand, progress, message: None }));
        let text = "a\x1b]9;4;1;40\x07b\x1b]9;4;3\x1b\\\x1b]9;4;2;70\x07\x1b]9;4;0;0\x07";
        let wanted = [
            says(Stand::Working, Some(40)),
            says(Stand::Working, None),
            says(Stand::Failed, Some(70)),
            Heard::Stands(None),
        ];
        assert_eq!(all(text), wanted);
        assert_eq!(
            all("\x1b]133;A\x07$ \x1b]133;C;cmdline=x\x07out\x1b]133;D;3\x07\x1b]133;D\x07"),
            [Heard::Begins(Some("x".into())), Heard::Ends(Some(3)), Heard::Ends(None)]
        );
    }

    #[test]
    fn notices_of_all_kinds_are_heard() {
        assert_eq!(all("\x1b]9;Build  is\tdone\x07"), [told("", "Build is done")]);
        assert_eq!(all("\x1b]777;notify;Tests;2; failed\x1b\\"), [told("Tests", "2; failed")]);
        assert_eq!(all("\x1b]99;;Hello\x1b\\"), [told("", "Hello")]);
        assert_eq!(all("\x1b]99;i=1:d=0;Title\x1b\\\x1b]99;i=1:p=body:e=1;Ym9keQ==\x1b\\"), [told("Title", "body")]);
        // Those with a number are about something else, and so are other sequences.
        assert!(all("\x1b]9;9;C:/work\x07\x1b]2;title\x07\x1b]99;i=1:p=?;\x07\x1b[31m\x1b]9;\x07").is_empty());
    }

    #[test]
    fn one_in_pieces_is_heard_once_and_a_long_one_is_left_out() {
        let mut listener = Listener::default();
        let heard: Vec<_> = "x\x1b]9;hi\x1b\\y".bytes().flat_map(|byte| listener.take(&[byte])).collect();
        assert_eq!(heard, [told("", "hi")]);
        let long = format!("\x1b]52;c;{}\x07\x1b]9;after\x07", "a".repeat(LONGEST * 3));
        assert_eq!(all(&long), [told("", "after")]);
        // One that never ended does not take the next along.
        assert_eq!(all("\x1b]9;lost\x1b]9;kept\x07"), [told("", "kept")]);
    }
}
