//! An agent that wants to use another computer. Its limits are about this one, so
//! the user is asked, once for each chat and computer. Only `tive` asks, as it is
//! `tive` that then goes there: the way itself needs no bridge.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::{Access, State, text_of};

const FAR: &str = "tive-far";
const YES: &str = "Allow in this chat";

#[derive(Default)]
pub(super) struct Far {
    /// The computers it may use.
    allowed: BTreeSet<String>,
    /// Who waits for an answer, and what about.
    asks: Vec<(u64, Value)>,
}

impl Far {
    pub(super) fn forget(&mut self) {
        self.asks.clear();
    }
}

impl State {
    /// `computer_ask {computer, what}`: answered once the user has said yes or no.
    /// False if it is another command.
    pub(super) fn far_asked(&mut self, conn: u64, sid: &str, command: &Value) -> bool {
        if text_of(command, "type") != "computer_ask" {
            return false;
        }
        let computer = text_of(command, "computer").to_owned();
        // Without a chat it is the user, in a terminal of their own.
        if sid.is_empty() {
            self.send(conn, &json!({"type": "computer_allowed", "id": command["id"]}));
            return true;
        }
        if !self.ensure_session(sid) {
            let why = "there is no such chat, so nobody could be asked";
            self.send(conn, &json!({"type": "error", "cmd": "computer_ask", "id": command["id"], "message": why}));
            return true;
        }
        let Some(session) = self.sessions.get_mut(sid) else { return true };
        if session.far.allowed.contains(&computer) || session.access(sid, &self.marks) == Access::Full {
            self.send(conn, &json!({"type": "computer_allowed", "id": command["id"]}));
            return true;
        }
        session.far.asks.push((conn, command.clone()));
        self.show_far(sid);
        true
    }

    /// Asks the next one, if nothing else is asked.
    pub(super) fn show_far(&mut self, sid: &str) {
        let Some(session) = self.sessions.get_mut(sid).filter(|session| session.dialog.is_null()) else { return };
        let Some((_, ask)) = session.far.asks.first() else { return };
        session.dialog = json!({"id": FAR, "method": "select",
            "title": format!("Let this chat use the computer “{}”?", text_of(ask, "computer")),
            "message": text_of(ask, "what"), "options": [YES, "No"], "prefill": ""});
        self.emit_meta(sid);
        self.announce(sid);
    }

    /// Takes the answer. False if it was to another question.
    pub(super) fn far_answered(&mut self, sid: &str, command: &Value) -> bool {
        let Some(session) = self.sessions.get_mut(sid) else { return false };
        if !session.asks(FAR) || !(command["id"].is_null() || command["id"] == FAR) {
            return false;
        }
        session.dialog = Value::Null;
        let is_yes = command["cancelled"] != true && text_of(command, "value") == YES;
        let computer = session.far.asks.first().map(|(_, ask)| text_of(ask, "computer").to_owned()).unwrap_or_default();
        let (about, others) = std::mem::take(&mut session.far.asks)
            .into_iter()
            .partition::<Vec<_>, _>(|(_, ask)| text_of(ask, "computer") == computer);
        session.far.asks = others;
        if is_yes {
            session.far.allowed.insert(computer);
        }
        for (conn, ask) in about {
            let answer = match is_yes {
                true => json!({"type": "computer_allowed", "id": ask["id"]}),
                false => json!({"type": "error", "cmd": "computer_ask", "id": ask["id"], "code": "not_allowed",
                    "message": "the user does not want this chat to use that computer"}),
            };
            self.send(conn, &answer);
        }
        self.emit_meta(sid);
        self.announce(sid);
        self.show_far(sid);
        true
    }
}
