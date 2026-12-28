//! The few frames that are about the bridge itself rather than one thing in it:
//! how it stands, what it wrote down, a new name, and a terminal brought back.
//! Also that asking twice with one key makes one, and nothing twice.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{State, string, text_of};

/// How long a key is worth remembering: long enough for a retry, not for a day.
const KEEP: Duration = Duration::from_secs(10 * 60);

/// The frames that may be asked for twice without making two of anything.
const KEYED: [&str; 3] = ["terminal_new", "start_beside", "view_open"];

/// What was asked with a key, and what came of it.
#[derive(Default)]
pub(super) struct Keys {
    /// By key: when, and the answer that was given.
    seen: RefCell<HashMap<String, (Instant, Value)>>,
    /// By command id: the key its answer is to be kept under.
    wanted: RefCell<HashMap<String, String>>,
}

impl Keys {
    /// Keeps the answer to a command that asked with a key, so that the next ask
    /// with the same key gets this one instead of a second one.
    pub(super) fn note(&self, answer: &Value) {
        let id = text_of(answer, "id");
        let Some(key) = self.wanted.borrow_mut().remove(id) else { return };
        let mut seen = self.seen.borrow_mut();
        seen.retain(|_, (at, _)| at.elapsed() < KEEP);
        seen.insert(key, (Instant::now(), answer.clone()));
    }

    /// The answer that was given the first time, if this is the same ask again.
    fn again(&self, key: &str, id: &Value) -> Option<Value> {
        let seen = self.seen.borrow();
        let (at, answer) = seen.get(key)?.clone();
        if at.elapsed() > KEEP {
            return None;
        }
        let mut answer = answer;
        // The same answer, for this ask.
        answer["id"] = id.clone();
        Some(answer)
    }

    /// The answer to this command is the one to keep.
    fn remember(&self, id: &Value, key: &str) {
        let Some(id) = id.as_str().filter(|id| !id.is_empty()) else { return };
        self.wanted.borrow_mut().insert(id.to_owned(), key.to_owned());
    }
}

/// An error frame says what kind of failure it is, so that `tive` and apps can act
/// on it without reading the sentence. One that says so is left as it is.
pub(super) fn with_code(value: &Value) -> Cow<'_, Value> {
    if text_of(value, "type") != "error" || value["code"].is_string() {
        return Cow::Borrowed(value);
    }
    let mut told = value.clone();
    let message = text_of(&told, "message").to_owned();
    told["code"] = crate::failure::code_of(&message).word().into();
    if told["next"].is_null()
        && let Some(next) = crate::failure::Code::parse(crate::failure::code_of(&message).word()).next()
    {
        told["next"] = next.into();
    }
    Cow::Owned(told)
}

impl State {
    /// The frames of this file. False if it is none of them, and the rest of the
    /// bridge decides as it always has.
    pub(super) fn api_command(&mut self, conn: u64, command: &Value) -> bool {
        let kind = text_of(command, "type");
        let id = command["id"].clone();
        // Asking twice with one key makes one, and says what it said the first time.
        if KEYED.contains(&kind)
            && let Some(key) = string(command, "key").filter(|key| !key.trim().is_empty())
        {
            if let Some(answer) = self.keys.again(key, &id) {
                self.send(conn, &answer);
                return true;
            }
            self.keys.remember(&id, key);
        }
        let sid = text_of(command, "sid").to_owned();
        let answer = match kind {
            "status" => {
                let sessions = self.sessions.values();
                let working = sessions.filter(|session| session.busy).count();
                let folder = self.project_of(&sid, command);
                json!({"type": "status", "id": id,
                    "version": env!("CARGO_PKG_VERSION"),
                    "uptime": self.started.elapsed().as_secs(),
                    "clients": self.connections.len(),
                    "chats": self.chats.iter().count(),
                    "working": working,
                    "terminals": self.shells.wire()["terminals"].as_array().map_or(0, Vec::len),
                    "pages": self.pages.wire()["pages"].as_array().map_or(0, Vec::len),
                    "views": self.plugins.views()["views"].as_array().map_or(0, Vec::len),
                    "folder": folder,
                    "owner": self.config.owner, "port": self.config.port, "held": self.lock.held})
            }
            "logs" => {
                let lines = command["lines"].as_u64().unwrap_or(40).min(2000) as usize;
                json!({"type": "logs", "id": id, "lines": crate::logged(lines)})
            }
            "rename" => self.renamed(command),
            "undo" => self.undone(&sid, command),
            "events_follow" => return self.events_follow(conn, command),
            _ => return false,
        };
        self.send(conn, &answer);
        true
    }

    /// Gives a chat or a terminal another name, the one the user sees.
    fn renamed(&mut self, command: &Value) -> Value {
        let id = command["id"].clone();
        let block = text_of(command, "block").to_owned();
        let name: String = text_of(command, "name").trim().chars().take(80).collect();
        if name.is_empty() {
            return refusal(&id, "rename", crate::failure::Code::BadRequest, "a name is needed");
        }
        if self.sessions.contains_key(&block) {
            if let Some(session) = self.sessions.get_mut(&block) {
                session.name = Some(name.clone());
            }
            // An agent that chooses its own names is told, so that it says the same.
            let running = self.sessions.get(&block).is_some_and(|session| session.process.is_some());
            if running {
                self.write(&block, json!({"type": "set_session_name", "name": name, "id": "name"}));
            }
            self.emit_meta(&block);
            self.save_chat(&block);
            self.schedule_scan();
            return json!({"type": "renamed", "id": id, "block": block, "name": name});
        }
        if self.shells.text(&block, 0).is_some() {
            self.shells.rename(&block, &name);
            self.terminals_changed();
            return json!({"type": "renamed", "id": id, "block": block, "name": name});
        }
        refusal(&id, "rename", crate::failure::Code::NotFound, "there is no such chat or terminal to name")
    }

    /// Brings back the last terminal of this project that was closed, while that
    /// still runs: a minute, and no longer.
    fn undone(&mut self, sid: &str, command: &Value) -> Value {
        let id = command["id"].clone();
        let folder = self.project_of(sid, command);
        let closed = folder.as_ref().and_then(|folder| self.shells.last_closed(folder));
        let Some((terminal, name)) = closed.filter(|(terminal, _)| self.shells.reopen(terminal)) else {
            return refusal(&id, "undo", crate::failure::Code::NotFound, "nothing was closed here in the last minute");
        };
        self.terminals_changed();
        json!({"type": "undone", "id": id, "terminal": terminal, "name": name})
    }
}

/// A failure of these frames, with its code.
fn refusal(id: &Value, kind: &str, code: crate::failure::Code, why: &str) -> Value {
    json!({"type": "error", "cmd": kind, "id": id, "code": code.word(), "message": why,
        "next": code.next()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_says_what_kind_it_is() {
        let error = json!({"type": "error", "id": "1", "message": "there is no such terminal"});
        let coded = with_code(&error);
        assert_eq!((text_of(&coded, "code"), coded["next"].as_str().is_some()), ("not_found", true));
        // One that says so is left alone, and so is anything that is not a failure.
        let told = json!({"type": "error", "code": "conflict", "message": "several fit"});
        assert!(matches!(with_code(&told), Cow::Borrowed(_)));
        assert!(matches!(with_code(&json!({"type": "pong"})), Cow::Borrowed(_)));
    }

    #[test]
    fn one_key_makes_one_of_it() {
        let keys = Keys::default();
        let first = json!({"type": "terminal_new", "id": "cli-1", "key": "dev", "terminal": "abc"});
        keys.remember(&first["id"], "dev");
        let answer = json!({"type": "terminal_started", "id": "cli-1", "terminal": "abc"});
        keys.note(&answer);
        let again = keys.again("dev", &json!("cli-2")).unwrap();
        assert_eq!((text_of(&again, "terminal"), text_of(&again, "id")), ("abc", "cli-2"));
        assert!(keys.again("other", &json!("cli-3")).is_none());
    }
}
