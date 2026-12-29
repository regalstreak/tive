//! What the user was told is sent, but the agent does not have yet: it is only
//! starting, or what the project looks like is being written down first. If the bridge
//! is killed just then, the next one sends it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{State, text_of};
use crate::config::write_private;
use crate::{log, now_ms, short};

/// Later than this, a message that comes by itself would surprise more than one that is missing.
const TOO_OLD: i64 = 60 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Given {
    sid: String,
    /// The app's own name for it.
    id: String,
    at: i64,
    command: Value,
}

pub(super) struct Unreached {
    file: PathBuf,
    all: Vec<Given>,
}

impl Unreached {
    pub(super) fn load(state: &Path) -> Self {
        let file = state.join("unreached.json");
        let all = std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { file, all }
    }

    fn save(&self) {
        let body = serde_json::to_vec(&self.all).unwrap_or_default();
        if let Err(why) = write_private(&self.file, &body) {
            log!("could not save what is on its way to agents: {why}");
        }
    }

    /// Before the app hears that it was taken.
    pub(super) fn given(&mut self, sid: &str, id: &str, command: &Value) {
        self.all.retain(|given| given.id != id);
        self.all.push(Given { sid: sid.into(), id: id.into(), at: now_ms(), command: command.clone() });
        self.save();
    }

    fn drop_if(&mut self, is_over: impl Fn(&Given) -> bool) {
        let before = self.all.len();
        self.all.retain(|given| !is_over(given));
        if self.all.len() != before {
            self.save();
        }
    }

    /// `command` is what the agent calls it.
    pub(super) fn reached(&mut self, command: &str) {
        if let Some(id) = command.strip_prefix("p_") {
            self.drop_if(|given| given.id == id);
        }
    }

    /// Stopped by the user, or failed in a way they were told of.
    pub(super) fn over(&mut self, sid: &str) {
        self.drop_if(|given| given.sid == sid);
    }
}

impl State {
    /// Sends what the bridge before this one no longer could. `reached` is what agents got from it.
    pub(super) fn send_unreached(&mut self, reached: &[String]) {
        for given in self.unreached.all.clone() {
            if !reached.iter().any(|command| command.strip_prefix("p_") == Some(&*given.id)) {
                continue;
            }
            // The agent has it, but this was not written down any more. It has its place before whatever comes next.
            let is_shown = |session: &super::Session| session.messages.get(&given.id).is_some();
            if self.sessions.get(&given.sid).is_some_and(|session| !is_shown(session)) {
                self.show_prompt(&given.sid, super::shown(&given.id, &given.command));
            }
            self.unreached.drop_if(|other| other.id == given.id);
        }
        let now = now_ms();
        self.unreached.drop_if(|given| now - given.at > TOO_OLD);
        for given in self.unreached.all.clone() {
            log!("sends {} what it did not get before", short(&given.sid));
            let name = format!("p_{}", given.id);
            if let Some(process) = self.sessions.get_mut(&given.sid).and_then(|session| session.process.as_mut()) {
                process.queued.retain(|command| text_of(command, "id") != name);
            }
            let mut command = given.command;
            command["again"] = true.into();
            command["localId"] = given.id.into();
            self.command(0, command, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_is_given_is_kept_until_it_is_there() {
        let state = std::env::temp_dir().join(format!("tive-unreached-{}", uuid::Uuid::new_v4().simple()));
        crate::config::private_folder(&state).unwrap();
        let mut unreached = Unreached::load(&state);
        unreached.given("a", "1", &json!({"text": "one"}));
        unreached.given("a", "2", &json!({"text": "two"}));
        unreached.given("b", "3", &json!({"text": "three"}));
        unreached.reached("p_1");
        unreached.reached("get_state");
        let ids = |unreached: &Unreached| unreached.all.iter().map(|given| given.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&Unreached::load(&state)), ["2", "3"]);
        unreached.over("a");
        assert_eq!(ids(&Unreached::load(&state)), ["3"]);
        std::fs::remove_dir_all(state).unwrap();
    }
}
