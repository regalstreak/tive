//! What is kept of a chat beside what is in it: whether something was said in it
//! that nobody read, whether it may make a noise, and whether it is put away
//! until later. The bridge keeps it, so that all devices agree: what is read on
//! one is read on all.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Marks, Msg, State, now_ms};

/// The clock of a computer that slept stands still, so it is looked at now and then.
const LOOK: std::time::Duration = std::time::Duration::from_secs(60);

/// When a chat that was put away comes back.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub(super) struct Later {
    /// In milliseconds. Without it, once its agent is done.
    pub until: Option<i64>,
}

impl Marks {
    /// Brings back those whose time has come. They have news.
    fn due(&mut self, now: i64) -> bool {
        let is_due = |later: &Later| later.until.is_some_and(|until| until <= now);
        let due: Vec<_> = self.later.iter().filter(|(_, later)| is_due(later)).map(|(sid, _)| sid.clone()).collect();
        self.back(due)
    }

    fn back(&mut self, chats: Vec<String>) -> bool {
        for sid in &chats {
            self.later.remove(sid);
            self.unread.insert(sid.clone());
        }
        !chats.is_empty()
    }

    /// What is said of a chat in the lists.
    pub(super) fn kept_of(&self, sid: &str) -> Value {
        json!({"unread": self.unread.contains(sid), "muted": self.muted.contains(sid), "later": self.later.get(sid)})
    }
}

impl State {
    /// The part of `mark` that is about this.
    pub(super) fn mark_kept(&mut self, sid: &str, command: &Value) {
        let marks = &mut self.marks;
        for (key, chats) in [("unread", &mut marks.unread), ("muted", &mut marks.muted)] {
            match command[key].as_bool() {
                Some(true) => drop(chats.insert(sid.to_owned())),
                Some(false) => drop(chats.remove(sid)),
                None => {}
            }
        }
        match &command["later"] {
            Value::Bool(false) => drop(marks.later.remove(sid)),
            Value::Object(later) => {
                marks.unread.remove(sid);
                marks.later.insert(sid.to_owned(), Later { until: later.get("until").and_then(Value::as_i64) });
                self.watch_later();
            }
            _ => {}
        }
    }

    pub(super) fn later_due(&mut self) {
        self.watches_later = false;
        if self.marks.due(now_ms()) {
            self.save_marks();
        }
        self.watch_later();
    }

    pub(super) fn watch_later(&mut self) {
        let waits = self.marks.later.values().any(|later| later.until.is_some());
        if waits && !std::mem::replace(&mut self.watches_later, true) {
            self.hub.after(LOOK, Msg::Later);
        }
    }

    /// Someone looks at it, wherever that is.
    pub(super) fn read(&mut self, sid: &str) {
        if self.marks.unread.remove(sid) {
            self.save_marks();
        }
    }

    /// It is done, or needs the user.
    pub(super) fn has_news(&mut self, sid: &str, is_done: bool, is_known: bool) {
        let is_seen = self.sessions.get(sid).is_some_and(|session| !session.viewers.is_empty());
        let waited = is_done && self.marks.later.get(sid).is_some_and(|later| later.until.is_none());
        // What a chat started shows in that one.
        let is_own = self.marks.parent(sid).is_none();
        if waited {
            self.marks.back(vec![sid.to_owned()]);
        }
        if waited || (is_own && !is_seen && !is_known && self.marks.unread.insert(sid.to_owned())) {
            self.save_marks();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_put_away_comes_back_in_time_and_with_news() {
        let mut marks = Marks::default();
        marks.later.insert("a".into(), Later { until: Some(100) });
        marks.later.insert("b".into(), Later { until: Some(300) });
        marks.later.insert("c".into(), Later { until: None });
        assert!(!marks.due(99));
        assert!(marks.due(200));
        assert_eq!(marks.kept_of("a"), json!({"unread": true, "muted": false, "later": null}));
        assert_eq!(marks.kept_of("b")["later"], json!({"until": 300}));
        assert_eq!((marks.later.len(), marks.unread.len()), (2, 1));
    }
}
