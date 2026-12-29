//! Notifications that can be answered where they are. A phone that is woken
//! shows the answers an agent offers and a field for what comes next; what is
//! tapped comes back over a short connection of its own (`notice_answer`), so
//! nothing is ever allowed without someone saying so, and a question that was
//! answered meanwhile is not answered twice.

use serde_json::{Value, json};

use super::{Session, State, string, text_of};

/// What a phone is woken with. The answers of a question go along, so that they
/// can be tapped on the lock screen; `sid` names the chat all of it is about.
pub(super) fn waking(sid: &str, title: &str, text: &str, blocked: bool, dialog: &Value) -> Value {
    let options: Vec<Value> = dialog["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|option| option.is_string())
        .take(3)
        .cloned()
        .collect();
    let asked = json!({
        "id": dialog["id"], "method": dialog["method"], "title": dialog["title"], "options": options,
    });
    json!({
        "sid": sid, "title": title, "text": text, "blocked": blocked,
        // A secret is typed in the app, never on a lock screen.
        "dialog": if dialog["method"] != "secret" && !options.is_empty() { asked } else { Value::Null },
    })
}

impl Session {
    /// The answer that was asked for, in the words of whoever asked.
    fn offered(&self, option: &str) -> bool {
        self.dialog["options"].as_array().into_iter().flatten().any(|each| each.as_str() == Some(option))
    }
}

impl State {
    /// An answer that came from a notification. It is only taken if the question
    /// that it is about is still the one being asked.
    pub(super) fn notice_answer(&mut self, conn: u64, sid: &str, command: &Value) {
        let told =
            |ok: bool, why: &str| json!({"type": "answered", "id": command["id"], "sid": sid, "ok": ok, "why": why});
        let Some(session) = self.sessions.get(sid) else { return self.send(conn, &told(false, "gone")) };
        // What is typed now may be the secret itself, which must not become a message.
        if session.dialog["method"] == "secret" {
            return self.send(conn, &told(false, "open the chat to answer this"));
        }
        let text = text_of(command, "text").trim().to_owned();
        let tapping = string(command, "value").map(str::to_owned);
        let wants_words = matches!(session.dialog["method"].as_str(), Some("input" | "editor"));
        // Words are the answer to a question that asks for words, and what comes
        // next to a chat that asks nothing.
        let answer = tapping.clone().or_else(|| wants_words.then(|| text.clone()).filter(|said| !said.is_empty()));
        let Some(answer) = answer else {
            if text.is_empty() {
                return self.send(conn, &told(false, "nothing was said"));
            }
            let prompt = json!({"type": "prompt", "sid": sid, "text": text, "id": command["id"],
                "localId": command["localId"]});
            self.client_prompt(conn, sid, &prompt);
            return self.send(conn, &told(true, ""));
        };
        // A question that was answered meanwhile, or another one than it thinks.
        let asked = string(command, "dialog").filter(|id| !id.is_empty());
        let open = session.dialog["id"].as_str();
        if !session.dialog.is_object() || asked.is_some_and(|asked| Some(asked) != open) {
            return self.send(conn, &told(false, "the question is not open any more"));
        }
        if tapping.is_some() && !session.offered(&answer) {
            return self.send(conn, &told(false, "that is not one of the answers"));
        }
        // One of ours is none of the agent's business.
        if self.answered(sid, &json!({"value": answer})) {
            return self.send(conn, &told(true, ""));
        }
        let Some(session) = self.sessions.get(sid) else { return };
        // What a confirm means by its first answer, as every app reads it.
        let first = session.dialog["options"][0].as_str() == Some(answer.as_str());
        let dialog = session.dialog["id"].clone();
        let mut response = json!({"type": "extension_ui_response", "id": dialog});
        if session.dialog["method"] == "confirm" {
            response["confirmed"] = first.into();
        } else {
            response["value"] = answer.as_str().into();
        }
        if let Some(process) = session.process.as_ref().filter(|process| process.live) {
            process.agent.write(&response);
        }
        if let Some(session) = self.sessions.get_mut(sid).filter(|session| session.dialog["id"] == dialog) {
            session.dialog = Value::Null;
        }
        self.emit_meta(sid);
        self.announce(sid);
        self.send(conn, &told(true, ""));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::waking;

    #[test]
    fn what_is_asked_goes_with_the_waking() {
        let dialog = json!({"id": "d1", "method": "select", "options": ["Allow once", "Don't allow"]});
        let said = waking("s", "Chat", "Run this command?", true, &dialog);
        assert_eq!(said["blocked"], true);
        assert_eq!(said["dialog"]["options"], json!(["Allow once", "Don't allow"]));
        assert_eq!(said["dialog"]["id"], "d1");
        // Nothing to tap is nothing to carry.
        assert_eq!(waking("s", "Chat", "done", false, &Value::Null)["dialog"], Value::Null);
        // Neither is a question for a secret, which an answer there would not reach.
        let secret = json!({"id": "d", "method": "secret", "options": ["No"]});
        assert_eq!(waking("s", "Chat", "", true, &secret)["dialog"], Value::Null);
        // As many as a phone shows.
        let many = json!({"id": "d2", "method": "select", "options": ["a", "b", "c", "d"]});
        assert_eq!(waking("s", "t", "", true, &many)["dialog"]["options"], json!(["a", "b", "c"]));
    }
}
