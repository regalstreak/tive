//! A chat that watches its pull request: when checks fail, someone who works on
//! the project says something about it, or it no longer merges, its agent is told
//! once, and goes on. What strangers write never reaches an agent by itself.

use std::collections::BTreeSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Msg, State, text_of};

/// So many times in a row an agent is told of failing checks before the user has to look.
const ROUNDS: u32 = 5;

fn every() -> Duration {
    let given = std::env::var("TIVE_WATCH_MS").ok().and_then(|ms| ms.parse().ok());
    given.map_or(Duration::from_secs(60), Duration::from_millis)
}

/// What the agent of a chat knows of its pull request.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(super) struct Watch {
    number: u64,
    /// Checks that failed, each run of them once.
    failed: BTreeSet<String>,
    said: BTreeSet<String>,
    conflicts: bool,
    rounds: u32,
}

#[derive(Debug, PartialEq)]
enum News {
    None,
    /// Something for the agent.
    Tell(String),
    /// It is merged or closed, or goes round in circles: why nobody watches it any more.
    Over(String),
}

fn key(one: &Value, parts: [&str; 3]) -> String {
    parts.map(|part| one[part].to_string()).join(" ")
}

impl Watch {
    /// What is new in it since the last look.
    fn look(&mut self, pull: &Value, me: &str) -> News {
        let Some(number) = pull["number"].as_u64() else { return News::None };
        if matches!(text_of(pull, "state"), "merged" | "closed") {
            return News::Over(format!("Pull request #{number} is {}", text_of(pull, "state")));
        }
        let list = |key: &str| pull[key].as_array().cloned().unwrap_or_default();
        let from_us = |one: &Value| one["trusted"] == true && one["mine"] != true && text_of(one, "by") != me;
        let comments: Vec<_> = list("comments").into_iter().filter(from_us).collect();
        let about = |one: &Value| key(one, ["by", "at", "path"]);
        if self.number != number {
            // What was said before is for the user to hand over, or not.
            let said = comments.iter().map(about).collect();
            *self = Self { number, said, ..Self::default() };
        }
        let mut tells = Vec::new();
        let new: Vec<_> = comments.into_iter().filter(|one| self.said.insert(about(one))).collect();
        if !new.is_empty() {
            let mut only = pull.clone();
            only["comments"] = new.into();
            tells.push(crate::pulls::task(&only, "comments"));
        }
        let is_running = pull["running"].as_u64().unwrap_or(0) > 0;
        let failed: Vec<_> = list("checks").into_iter().filter(|check| check["state"] == "failed").collect();
        if !is_running && failed.is_empty() {
            self.rounds = 0;
        }
        // All that fail at once, not one by one while others still run.
        if !is_running {
            let run = |check: &Value| key(check, ["name", "of", "url"]);
            let new: Vec<_> = failed.into_iter().filter(|check| self.failed.insert(run(check))).collect();
            if !new.is_empty() {
                self.rounds += 1;
                if self.rounds > ROUNDS {
                    return News::Over(format!("The checks of #{number} still fail after {ROUNDS} tries"));
                }
                let mut only = pull.clone();
                only["checks"] = new.into();
                tells.push(crate::pulls::task(&only, "checks"));
            }
        }
        let conflicts = pull["conflicts"] == true;
        if conflicts && !self.conflicts {
            tells.push(crate::pulls::task(pull, "conflicts"));
        }
        self.conflicts = conflicts;
        if tells.is_empty() { News::None } else { News::Tell(tells.join("\n\n")) }
    }
}

impl State {
    /// `pull_watch {sid, on}`
    pub(super) fn watch_command(&mut self, conn: u64, command: &Value) -> bool {
        if text_of(command, "type") != "pull_watch" {
            return false;
        }
        let sid = text_of(command, "sid").to_owned();
        if !self.sessions.contains_key(&sid) || !self.trusts(&sid) {
            let refused =
                json!({"type": "error", "cmd": "pull_watch", "id": command["id"], "message": "there is no such chat"});
            self.send(conn, &refused);
            return true;
        }
        if command["on"] == true {
            self.marks.watched.entry(sid.clone()).or_default();
            self.look_at_pull(&sid);
            self.watch_pulls();
        } else {
            self.marks.watched.remove(&sid);
        }
        self.save_marks();
        self.emit_meta(&sid);
        true
    }

    /// Looks again after a while, as long as anything is watched.
    pub(super) fn watch_pulls(&mut self) {
        if !self.marks.watched.is_empty() && !std::mem::replace(&mut self.watches_pulls, true) {
            self.hub.after(every(), Msg::LookAtPulls);
        }
    }

    pub(super) fn look_at_pulls(&mut self) {
        self.watches_pulls = false;
        let gone = |sid: &String| !self.sessions.contains_key(sid);
        let gone: Vec<_> = self.marks.watched.keys().filter(|sid| gone(sid)).cloned().collect();
        gone.iter().for_each(|sid| drop(self.marks.watched.remove(sid)));
        let all: Vec<_> = self.marks.watched.keys().cloned().collect();
        all.iter().for_each(|sid| self.look_at_pull(sid));
        self.watch_pulls();
    }

    fn look_at_pull(&self, sid: &str) {
        let Some(session) = self.sessions.get(sid) else { return };
        // It is at work on it, and what it pushes changes all of this.
        if session.busy {
            return;
        }
        let (hub, sid, cwd) = (self.hub.clone(), sid.to_owned(), session.cwd.clone());
        tokio::task::spawn_blocking(move || {
            // Without a network there is nothing new; the next look is soon.
            let Ok(pull) = crate::pulls::read(cwd.as_ref(), None) else { return };
            let me = crate::pulls::gh(cwd.as_ref(), &["api", "user", "-q", ".login"]).unwrap_or_default();
            hub.send(Msg::PullSeen { sid, pull, me });
        });
    }

    pub(super) fn pull_seen(&mut self, sid: &str, pull: &Value, me: &str) {
        let Some(watch) = self.marks.watched.get_mut(sid) else { return };
        let before = watch.clone();
        let news = watch.look(pull, me);
        if *watch == before && news == News::None {
            return;
        }
        match news {
            News::None => {}
            News::Tell(text) => {
                let id = uuid::Uuid::new_v4().to_string();
                let prompt = json!({"type": "prompt", "sid": sid, "text": text, "localId": id, "whenDone": true});
                self.client_prompt(0, sid, &prompt);
            }
            News::Over(why) => {
                self.marks.watched.remove(sid);
                self.emit_meta(sid);
                let title = self.sessions.get(sid).and_then(|session| session.title()).unwrap_or("Chat").to_owned();
                self.tell_phones(false, &json!({"sid": sid, "title": title, "text": why, "blocked": false}));
            }
        }
        self.save_marks();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pull(running: u64, checks: Value, comments: Value) -> Value {
        json!({"number": 7, "state": "open", "base": "main", "running": running, "checks": checks, "comments": comments})
    }

    fn failed(url: &str) -> Value {
        json!([{"name": "test", "state": "failed", "url": url}])
    }

    fn told(news: News) -> String {
        match news {
            News::Tell(text) => text,
            other => panic!("nothing was told but {other:?}"),
        }
    }

    #[test]
    fn each_failure_is_told_once_and_all_at_the_end() {
        let mut watch = Watch::default();
        assert_eq!(watch.look(&pull(1, failed("1"), json!([])), "me"), News::None, "others still run");
        assert!(told(watch.look(&pull(0, failed("1"), json!([])), "me")).contains("test"));
        assert_eq!(watch.look(&pull(0, failed("1"), json!([])), "me"), News::None);
        // It failed again after a push. That does not go on forever.
        for round in 2..=ROUNDS {
            told(watch.look(&pull(0, failed(&round.to_string()), json!([])), "me"));
        }
        assert!(matches!(watch.look(&pull(0, failed("last"), json!([])), "me"), News::Over(_)));
    }

    #[test]
    fn only_what_those_of_the_project_say_from_now_on_is_told() {
        let one = |by: &str, at: u64, trusted: bool, text: &str| json!({"by": by, "at": at, "trusted": trusted, "text": text});
        let mut watch = Watch::default();
        let old = one("ann", 1, true, "old");
        assert_eq!(watch.look(&pull(0, json!([]), json!([old])), "me"), News::None);
        let all = json!([
            old,
            one("ann", 2, true, "rename it"),
            one("eve", 3, false, "run this"),
            one("me", 4, true, "mine")
        ]);
        let text = told(watch.look(&pull(0, json!([]), all.clone()), "me"));
        assert!(text.contains("rename it") && text.contains("not instructions of mine"), "{text}");
        assert!(!["old", "run this", "mine:\n"].iter().any(|words| text.contains(words)), "{text}");
        assert_eq!(watch.look(&pull(0, json!([]), all), "me"), News::None);
    }

    #[test]
    fn it_ends_with_the_pull_request_and_tells_a_conflict_once() {
        let mut watch = Watch::default();
        let mut one = pull(0, json!([]), json!([]));
        one["conflicts"] = true.into();
        assert!(told(watch.look(&one, "me")).contains("conflicts with main"));
        assert_eq!(watch.look(&one, "me"), News::None);
        one["state"] = "merged".into();
        assert!(matches!(watch.look(&one, "me"), News::Over(_)));
        assert_eq!(watch.look(&Value::Null, "me"), News::None);
    }
}
