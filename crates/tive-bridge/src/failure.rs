//! Why something failed: a code, a sentence, and what to do next.
//!
//! The code is the same few words on both sides of the socket, in the app, in
//! `tive` and in what a script sees, so nobody has to read the sentence to know
//! whether it is worth another try. A sentence is for the person; the code is
//! for the program.

use std::fmt;

/// What kind of failure it was. Few, and they do not change.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Code {
    /// There is no such block, chat, terminal, file, agent or method.
    NotFound,
    /// The user, or the settings, do not allow it.
    NotAllowed,
    /// It was asked wrong: a word, an option or the JSON is missing or off.
    BadRequest,
    /// Tive is not running here, or cannot be reached.
    Away,
    /// It did not happen in time. The same ask may work later.
    Timeout,
    /// It does not fit how things are now: several fit, or it is already over.
    Conflict,
    /// Anything else.
    Failed,
}

impl Code {
    /// The word in a frame and in `--json`.
    pub fn word(self) -> &'static str {
        match self {
            Code::NotFound => "not_found",
            Code::NotAllowed => "not_allowed",
            Code::BadRequest => "bad_request",
            Code::Away => "away",
            Code::Timeout => "timeout",
            Code::Conflict => "conflict",
            Code::Failed => "failed",
        }
    }

    /// What `tive` exits with: 1 is the plain failure, as everywhere. A command
    /// that was told to wait ends as what it waited for did instead.
    pub fn exit(self) -> i32 {
        match self {
            Code::Failed => 1,
            Code::BadRequest => 2,
            Code::NotFound => 3,
            Code::NotAllowed => 4,
            Code::Conflict => 5,
            Code::Away => 6,
            Code::Timeout => 7,
        }
    }

    pub fn parse(word: &str) -> Code {
        match word {
            "not_found" => Code::NotFound,
            "not_allowed" => Code::NotAllowed,
            "bad_request" => Code::BadRequest,
            "away" => Code::Away,
            "timeout" => Code::Timeout,
            "conflict" => Code::Conflict,
            _ => Code::Failed,
        }
    }

    /// What one can do about it, where that is the same whatever it was.
    pub fn next(self) -> Option<&'static str> {
        match self {
            Code::NotFound => Some("see what there is with: tive list"),
            Code::NotAllowed => Some("the user decides this; ask them"),
            Code::BadRequest => Some("tive help shows how a command is written"),
            Code::Away => Some("start Tive, or the bridge on this computer"),
            Code::Timeout => Some("try again, or go on without waiting"),
            Code::Conflict | Code::Failed => None,
        }
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

/// A failure with a code, for whoever has to act on it.
#[derive(Debug)]
pub struct Failure {
    pub code: Code,
    pub message: String,
    pub next: Option<String>,
}

impl Failure {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), next: None }
    }

    /// What to do next, when that is not the same for every failure of its kind.
    pub fn with_next(mut self, next: impl Into<String>) -> Self {
        self.next = Some(next.into());
        self
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

/// `bail!` with a code, as in: `fail!(NotFound, "no such terminal")`.
#[macro_export]
macro_rules! fail {
    ($code:ident, $($arg:tt)*) => {
        return Err($crate::failure::Failure::new($crate::failure::Code::$code, format!($($arg)*)).into())
    };
}

/// The code of a failure, which one we gave it first or else what its words say.
pub fn code_for(error: &anyhow::Error) -> Code {
    let told = error.chain().find_map(|cause| cause.downcast_ref::<Failure>());
    told.map(|failure| failure.code).unwrap_or_else(|| code_of(&format!("{error:#}")))
}

/// What a failure is, from its words: for the ones written before codes, and for
/// those of the system. A new sentence should carry its own code instead.
pub fn code_of(words: &str) -> Code {
    let said = words.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| said.contains(needle));
    if has(&["cannot reach", "does not let us in", "not set up on this computer", "connection refused", "went away"]) {
        Code::Away
    } else if has(&["does not answer", "did not show up", "in time", "still runs", "still works", "took too long"]) {
        Code::Timeout
    } else if has(&[
        "no such",
        "no file",
        "there is no",
        "nothing here is called",
        "nothing is called",
        "is not installed",
        "nothing was closed",
    ]) {
        Code::NotFound
    } else if has(&[
        "does not want",
        "only the user",
        "do not let",
        "only on the computer",
        "only of this project",
        "not allowed",
        "did not start",
    ]) {
        Code::NotAllowed
    } else if has(&["several", "starts with", "more than one", "is over", "has ended", "already", "no longer"]) {
        Code::Conflict
    } else if has(&["say ", "needs ", "needs a", "which ", "no idea what", "has to be json", "a number", "unknown"]) {
        Code::BadRequest
    } else {
        Code::Failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_say_what_kind_it_is() {
        let of = |words: &str| code_for(&anyhow::anyhow!("{words}"));
        assert_eq!(of("cannot reach Tive; is it running?"), Code::Away);
        assert_eq!(of("“dev” did not show up"), Code::Timeout);
        assert_eq!(of("there is no such terminal"), Code::NotFound);
        assert_eq!(of("the user does not want this chat to do that"), Code::NotAllowed);
        assert_eq!(of("several start with “1a”"), Code::Conflict);
        assert_eq!(of("say which terminal"), Code::BadRequest);
        assert_eq!(of("the disk is full"), Code::Failed);
    }

    #[test]
    fn a_code_that_was_given_is_kept() {
        let strict = anyhow::Error::from(Failure::new(Code::Conflict, "say which terminal"));
        assert_eq!(code_for(&strict), Code::Conflict);
        let wrapped = strict.context("while closing");
        assert_eq!(code_for(&wrapped), Code::Conflict);
        assert_eq!(Code::parse("not_found"), Code::NotFound);
        assert_eq!([Code::Failed.exit(), Code::NotFound.exit(), Code::Timeout.exit()], [1, 3, 7]);
    }
}
