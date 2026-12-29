//! What the user was told is sent, but the agent does not have yet: it is only
//! starting, or what the project looks like is being written down first. If the bridge
//! is killed just then, the next one sends it.
//!
//! The agent may have it as well, while the chat was not written down with it yet. Then the
//! next bridge shows it, and it stays here until the chat is written down.

use std::collections::HashSet;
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
    /// Those that the agent has, though no chat on disk does.
    with_agent: HashSet<String>,
}

impl Unreached {
    pub(super) fn load(state: &Path) -> Self {
        let file = state.join("unreached.json");
        let all = std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { file, all, with_agent: HashSet::new() }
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

    /// All that the agent of this chat was told is in the chat on disk.
    pub(super) fn written_down(&mut self, sid: &str) {
        let known = std::mem::take(&mut self.with_agent);
        self.drop_if(|given| given.sid == sid && known.contains(&given.id));
        self.with_agent = known.into_iter().filter(|id| self.all.iter().any(|given| given.id == *id)).collect();
    }

    /// Stopped by the user, or failed in a way they were told of.
    pub(super) fn over(&mut self, sid: &str) {
        self.drop_if(|given| given.sid == sid);
    }
}

impl State {
    /// Sends what the bridge before this one no longer could. `reached` is what agents got from it.
    pub(super) fn send_unreached(&mut self, reached: &[Value]) {
        let goes_on = |sid: &str| self.sessions.get(sid).is_some_and(|session| session.process.is_some());
        let got = self.unreached.all.iter().filter(|given| goes_on(&given.sid)).filter_map(|given| {
            let name = format!("p_{}", given.id);
            Some((given.clone(), reached.iter().find(|command| text_of(command, "id") == name)?.clone()))
        });
        let got: Vec<_> = got.collect();
        self.unreached.with_agent = got.iter().map(|(given, _)| given.id.clone()).collect();
        // Before anybody can say more, so that it comes before that.
        got.into_iter().for_each(|(given, command)| self.show_reached(&given, command));
        let now = now_ms();
        let with_agent = self.unreached.with_agent.clone();
        self.unreached.drop_if(|given| now - given.at > TOO_OLD && !with_agent.contains(&given.id));
        for given in self.unreached.all.clone() {
            if with_agent.contains(&given.id) {
                continue;
            }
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

    /// The agent works on it, or did, but the chat as it was written down does not have it.
    fn show_reached(&mut self, given: &Given, command: Value) {
        let sid = &*given.sid;
        let Some(session) = self.sessions.get_mut(sid).filter(|s| s.messages.get(&given.id).is_none()) else { return };
        log!("shows {} what its agent got before", short(sid));
        // What it did since then comes after this, and says so if it is done.
        (session.busy, session.since, session.undone) = (true, now_ms(), None);
        session.outstanding.insert(text_of(&command, "id").to_owned(), command.clone());
        let run = session.process.as_ref().map_or(0, |process| process.run);
        self.show_prompt(sid, super::shown(&given.id, &given.command));
        self.hub.after(super::TURN_START, super::Msg::TurnOverdue { sid: sid.to_owned(), run, watch: 0, command });
        self.emit_meta(sid);
        self.broadcast_status(sid, false);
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
        // One that the agent has waits for the chat to be written down, whatever others are.
        unreached.with_agent = HashSet::from(["2".to_owned(), "3".to_owned()]);
        unreached.written_down("b");
        assert_eq!(ids(&Unreached::load(&state)), ["2"]);
        assert_eq!(unreached.with_agent, HashSet::from(["2".to_owned()]));
        unreached.given("b", "3", &json!({"text": "three"}));
        unreached.over("a");
        assert_eq!(ids(&Unreached::load(&state)), ["3"]);
        std::fs::remove_dir_all(state).unwrap();
    }
}
