//! The few frames that are about the bridge itself rather than one thing in it:
//! how it stands, what it wrote down, a new name, and a terminal brought back.
//! Also that asking twice with one key makes one, and nothing twice.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::failure::Code;

use super::{State, string, text_of};

/// How long a key is worth remembering: long enough for a retry, not for a day.
const KEEP: Duration = Duration::from_secs(10 * 60);

/// The frames that may be asked for twice without making two of anything.
const KEYED: [&str; 4] = ["terminal_new", "start_beside", "view_open", "block_open"];

/// Who asked for what: a key means something only in its project, for one kind of thing.
type Ask = (Option<PathBuf>, String, String);

/// What was asked with a key, and what came of it.
#[derive(Default)]
pub(super) struct Keys {
    /// When, and the answer that was given.
    seen: RefCell<HashMap<Ask, (Instant, Value)>>,
    /// By connection and id of a command: what its answer is to be kept under.
    wanted: RefCell<HashMap<(u64, String), Ask>>,
}

impl Keys {
    /// Keeps the answer to a command that asked with a key, so that the next ask
    /// with the same key gets this one instead of a second one. What failed may be tried again.
    pub(super) fn note(&self, conn: u64, answer: &Value) {
        if self.wanted.borrow().is_empty() {
            return;
        }
        let Some(ask) = self.wanted.borrow_mut().remove(&(conn, text_of(answer, "id").to_owned())) else { return };
        if text_of(answer, "type") == "error" || !answer["error"].is_null() {
            return;
        }
        let mut seen = self.seen.borrow_mut();
        seen.retain(|_, (at, _)| at.elapsed() < KEEP);
        seen.insert(ask, (Instant::now(), answer.clone()));
    }

    pub(super) fn forget(&self, conn: u64) {
        self.wanted.borrow_mut().retain(|(asked, _), _| *asked != conn);
    }

    /// The answer that was given the first time, if this is the same ask again.
    fn again(&self, ask: &Ask, id: &Value) -> Option<Value> {
        let seen = self.seen.borrow();
        let (_, answer) = seen.get(ask).filter(|(at, _)| at.elapsed() < KEEP)?;
        let mut answer = answer.clone();
        // The same answer, for this ask.
        answer["id"] = id.clone();
        Some(answer)
    }

    /// The answer to this command is the one to keep.
    fn remember(&self, conn: u64, id: &Value, ask: Ask) {
        let Some(id) = id.as_str().filter(|id| !id.is_empty()) else { return };
        self.wanted.borrow_mut().insert((conn, id.to_owned()), ask);
    }
}

/// An error frame says what kind of failure it is, so that `tive` and apps can act
/// on it without reading the sentence. One that says so is left as it is.
pub(super) fn with_code(value: &Value) -> Cow<'_, Value> {
    if text_of(value, "type") != "error" || value["code"].is_string() {
        return Cow::Borrowed(value);
    }
    let mut told = value.clone();
    let code = crate::failure::code_of(text_of(&told, "message"));
    told["code"] = code.word().into();
    if told["next"].is_null() {
        told["next"] = code.next().into();
    }
    Cow::Owned(told)
}

impl State {
    /// The frames of this file. False if it is none of them, and the rest of the
    /// bridge decides as it always has.
    pub(super) fn api_command(&mut self, conn: u64, command: &Value) -> bool {
        let kind = text_of(command, "type");
        let id = command["id"].clone();
        let sid = text_of(command, "sid").to_owned();
        // Asking twice with one key makes one, and says what it said the first time.
        if KEYED.contains(&kind)
            && let Some(key) = string(command, "key").filter(|key| !key.trim().is_empty())
        {
            let ask = (self.project_of(&sid, command), kind.to_owned(), key.to_owned());
            if let Some(answer) = self.keys.again(&ask, &id) {
                self.send(conn, &answer);
                return true;
            }
            self.keys.remember(conn, &id, ask);
        }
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
            "report" => self.report_frame(&id),
            "usage" => {
                let mut wire = self.used.wire();
                wire["id"] = id.clone();
                wire
            }
            "logs" => {
                let lines = command["lines"].as_u64().unwrap_or(40).min(2000) as usize;
                json!({"type": "logs", "id": id, "lines": crate::logged(lines)})
            }
            "rename" => self.renamed(&sid, command),
            "undo" => self.undone(&sid, command),
            "events_follow" => return self.events_follow(conn, command),
            _ => return false,
        };
        self.send(conn, &answer);
        true
    }

    /// An agent that keeps names of its own is told, so that it says the same.
    pub(super) fn name_chat(&mut self, sid: &str, name: String) {
        let Some(session) = self.sessions.get_mut(sid) else { return };
        session.name = Some(name.clone());
        if session.process.is_some() {
            self.write(sid, json!({"type": "set_session_name", "name": name, "id": "name"}));
        }
        self.emit_meta(sid);
        self.save_chat(sid);
        self.schedule_scan();
    }

    /// Gives a chat or a terminal another name, the one the user sees.
    fn renamed(&mut self, sid: &str, command: &Value) -> Value {
        let id = command["id"].clone();
        let block = text_of(command, "block").to_owned();
        let name: String = text_of(command, "name").trim().chars().take(80).collect();
        if name.is_empty() {
            return refusal(&id, "rename", Code::BadRequest, "a name is needed");
        }
        // An agent names what is in its own project.
        if !sid.is_empty() && self.folder_of(&block) != self.project_of(sid, command) {
            return refusal(&id, "rename", Code::NotFound, "there is no such chat or terminal to name");
        }
        if self.sessions.contains_key(&block) {
            self.name_chat(&block, name.clone());
            return json!({"type": "renamed", "id": id, "block": block, "name": name});
        }
        if self.shells.text(&block, 0).is_some() {
            self.shells.rename(&block, &name);
            self.terminals_changed();
            return json!({"type": "renamed", "id": id, "block": block, "name": name});
        }
        if self.board.has(&block) {
            self.board.rename(&block, &name);
            return json!({"type": "renamed", "id": id, "block": block, "name": name});
        }
        refusal(&id, "rename", Code::NotFound, "there is no such chat or terminal to name")
    }

    /// Brings back the last terminal of this project that was closed, or else the last
    /// view of a plugin, for a minute and no longer.
    fn undone(&mut self, sid: &str, command: &Value) -> Value {
        let id = command["id"].clone();
        let folder = self.project_of(sid, command);
        let closed = folder.as_ref().and_then(|folder| self.shells.last_closed(folder));
        let Some((terminal, name)) = closed.filter(|(terminal, _)| self.shells.reopen(terminal)) else {
            let view = folder.as_ref().and_then(|folder| self.plugins.last_closed(folder));
            if let Some((view, name)) = view.filter(|(view, _)| self.plugins.reopen(view)) {
                return json!({"type": "undone", "id": id, "view": view, "name": name});
            }
            return refusal(&id, "undo", Code::NotFound, "nothing was closed here in the last minute");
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
        let ask = |folder: &str| (Some(PathBuf::from(folder)), "terminal_new".to_owned(), "dev".to_owned());
        let answer = |terminal: &str| json!({"type": "terminal_started", "id": "cli-1", "terminal": terminal});
        // Every `tive` counts its commands from one.
        keys.remember(1, &json!("cli-1"), ask("/a"));
        keys.note(2, &answer("other"));
        keys.note(1, &answer("abc"));
        let again = keys.again(&ask("/a"), &json!("cli-2")).unwrap();
        assert_eq!((text_of(&again, "terminal"), text_of(&again, "id")), ("abc", "cli-2"));
        assert!(keys.again(&ask("/b"), &json!("cli-3")).is_none());
        // What failed is tried again.
        keys.remember(1, &json!("cli-1"), ask("/b"));
        keys.note(1, &json!({"type": "error", "id": "cli-1", "message": "no"}));
        assert!(keys.again(&ask("/b"), &json!("cli-3")).is_none());
    }
}
