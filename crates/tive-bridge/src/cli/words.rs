//! The words of a command line, with its options taken out of them. Options may
//! come before or after what they are about, as people write them either way.

use anyhow::{bail, ensure};

use crate::failure::{Code, Failure};

pub struct Words(pub Vec<String>);

impl Words {
    /// Everything after `tive`.
    pub fn given() -> Self {
        Self(std::env::args().skip(1).collect())
    }

    pub fn first(&self) -> Option<&str> {
        self.0.first().map(String::as_str)
    }

    /// Whether this word is anywhere in them, and takes it out.
    pub fn flag(&mut self, name: &str) -> bool {
        let at = self.0.iter().position(|word| word == name);
        at.map(|at| self.0.remove(at)).is_some()
    }

    /// What came after an option, which has to be something.
    pub fn option(&mut self, name: &str) -> anyhow::Result<Option<String>> {
        let Some(at) = self.0.iter().position(|word| word == name) else { return Ok(None) };
        ensure!(at + 1 < self.0.len(), "{name} needs something after it");
        self.0.remove(at);
        Ok(Some(self.0.remove(at)))
    }

    pub fn number(&mut self, name: &str) -> anyhow::Result<Option<u64>> {
        let given = self.option(name)?;
        given.map(|given| super::bridge::number(&given, name)).transpose()
    }

    /// The next word, which has to be there.
    pub fn next(&mut self, what: &str) -> anyhow::Result<String> {
        ensure!(!self.0.is_empty(), "say {what}; see: tive help");
        Ok(self.0.remove(0))
    }

    /// All that is left, as one line.
    /// Two words that belong together, as an array.
    pub fn next_two(&mut self, one: &str, other: &str) -> anyhow::Result<serde_json::Value> {
        let pair = [self.next(one)?, self.next(other)?];
        self.nothing_left("help")?;
        Ok(serde_json::json!(pair))
    }

    pub fn rest(&mut self) -> String {
        self.0.join(" ")
    }

    /// Refuses what is left over, so that a typo never passes for an argument.
    pub fn nothing_left(&self, what: &str) -> anyhow::Result<()> {
        match self.0.first() {
            Some(word) => {
                Err(Failure::new(Code::BadRequest, format!("no idea what “{word}” means; see: tive {what}")).into())
            }
            None => Ok(()),
        }
    }

    /// The words before `--` and the task after it, which is not an option of it.
    pub fn split_at_task(&mut self, how: &str) -> anyhow::Result<Vec<String>> {
        let Some(at) = self.0.iter().position(|word| word == "--") else { bail!("say: {how}") };
        let task = self.0.split_off(at + 1);
        self.0.pop();
        Ok(task)
    }
}

/// The words that only some commands take, which may come before or after an id.
#[derive(Default)]
pub struct Options {
    pub waits: bool,
    pub seconds: Option<u64>,
    pub lines: Option<u64>,
    pub format: Option<String>,
    pub all: bool,
    pub trim: bool,
    pub unwrap: bool,
}

impl Options {
    /// Takes those that are there, wherever they are, but not from what is said.
    pub fn take(&mut self, words: &mut Words) -> anyhow::Result<()> {
        self.waits |= words.flag("--wait");
        self.all |= words.flag("--all");
        self.trim |= words.flag("--trim");
        self.unwrap |= words.flag("--unwrap");
        if let Some(seconds) = words.number("--seconds")? {
            self.seconds = Some(seconds);
        }
        if let Some(lines) = words.number("--lines")? {
            self.lines = Some(lines);
        }
        if let Some(format) = words.option("--format")? {
            if !["text", "ansi", "html"].contains(&&*format) {
                let why = format!("a format is text, ansi or html, not “{format}”");
                return Err(Failure::new(Code::BadRequest, why).into());
            }
            self.format = Some(format);
        }
        Ok(())
    }

    /// The same for what a terminal shows: `--all` is all that is kept.
    pub fn shown(&self) -> super::terminal::Showing {
        super::terminal::Showing {
            lines: match self.all {
                true => 0,
                false => self.lines.unwrap_or(100),
            },
            format: self.format.clone().unwrap_or_else(|| "text".into()),
            trim: self.trim,
            unwrap: self.unwrap,
        }
    }
}
