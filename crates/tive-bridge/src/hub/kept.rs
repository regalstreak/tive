//! What the bridge keeps about a chat beyond the chat itself: whether it was
//! read since it last said something, whether it is muted, and until when it is
//! put away. Every device is told the same, so reading a chat on one phone
//! clears the mark on the others, and a muted one wakes nobody.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{State, now_ms, string, text_of};

/// Until a chat comes back, and why it was put away.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Later {
    /// `evening`, `morning`, `week` or `done`.
    pub kind: String,
    /// When it comes back, in milliseconds. Nothing for `done`, which waits for
    /// the agent instead of the clock.
    #[serde(default)]
    pub until: i64,
}

impl Later {
    /// How it is said in a list, in plain words.
    pub fn says(&self) -> &'static str {
        match self.kind.as_str() {
            "morning" => "Tomorrow morning",
            "week" => "Next week",
            "done" => "When it is done",
            _ => "This evening",
        }
    }

    /// True when it is done with being away.
    fn due(&self) -> bool {
        self.until != 0 && self.until <= now_ms()
    }
}

/// What "this evening", "tomorrow morning" and "next week" mean from now.
/// Evenings are 18:00, mornings 08:00, and a week is seven days of the clock.
pub fn until(kind: &str, now: i64) -> i64 {
    const MINUTE: i64 = 60_000;
    let hours = now.div_euclid(3_600_000);
    let at_hour = |hour: i64| hours.div_euclid(24) * 24 * 3_600_000 + hour * 3_600_000;
    match kind {
        "morning" => {
            // Tomorrow, unless it is still the middle of the night.
            let today = at_hour(8);
            if today > now + 30 * MINUTE { today } else { today + 24 * 3_600_000 }
        }
        "week" => now + 7 * 24 * 3_600_000,
        _ => {
            let evening = at_hour(18);
            if evening > now + 30 * MINUTE { evening } else { at_hour(18 + 24) }
        }
    }
}

impl State {
    /// Puts a chat away until later, or takes it back at once.
    pub(super) fn set_later(&mut self, sid: &str, kind: Option<&str>) {
        let Some(kind) = kind.filter(|kind| !kind.is_empty()) else {
            self.marks.later.remove(sid);
            return self.save_marks();
        };
        let later = Later { kind: kind.to_owned(), until: if kind == "done" { 0 } else { until(kind, now_ms()) } };
        self.marks.later.insert(sid.to_owned(), later);
        self.save_marks();
        self.watch_later();
    }

    /// What is put away and is due back is brought back, at the top and marked.
    pub(super) fn later_due(&mut self) {
        let now = now_ms();
        let due: Vec<String> = self
            .marks
            .later
            .iter()
            .filter(|(_, later)| later.until != 0 && later.until <= now)
            .map(|(sid, _)| sid.clone())
            .collect();
        if due.is_empty() {
            return self.watch_later();
        }
        for sid in due {
            self.marks.later.remove(&sid);
            self.marks.unread.insert(sid);
        }
        self.save_marks();
    }

    /// Asks to be woken when the next one is due, which nothing else would do.
    fn watch_later(&mut self) {
        let soonest = self.marks.later.values().filter(|later| later.until != 0).map(|later| later.until).min();
        let Some(until) = soonest else { return };
        let wait = std::time::Duration::from_millis((until - now_ms()).clamp(250, 60 * 60 * 1000) as u64);
        self.hub.after(wait, super::Msg::Later);
    }

    /// A chat that said something while nobody was looking is marked unread.
    pub(super) fn mark_unread_quietly(&mut self, sid: &str) {
        if self.marks.unread.insert(sid.to_owned()) {
            self.save_marks();
        }
    }

    /// Reading it, wherever that was done, clears it for every device.
    pub(super) fn mark_read(&mut self, sid: &str) {
        // Nothing waits behind a chat that is put away.
        if self.marks.later.get(sid).is_some_and(Later::due) {
            self.marks.later.remove(sid);
        }
        if self.marks.unread.remove(sid) {
            self.save_marks();
        }
    }

    /// What reading, muting and putting away are asked with.
    pub(super) fn kept_command(&mut self, conn: u64, sid: &str, command: &Value) -> bool {
        let which = text_of(command, "type");
        match which {
            "mark_read" => self.mark_read(sid),
            "mark_unread" => self.mark_unread_quietly(sid),
            "mute" => {
                match command["on"].as_bool() {
                    Some(true) => drop(self.marks.muted.insert(sid.to_owned())),
                    Some(false) => drop(self.marks.muted.remove(sid)),
                    None => {}
                }
                self.save_marks();
            }
            "later" => {
                let kind = string(command, "kind").map(str::to_owned);
                self.set_later(sid, kind.as_deref());
            }
            _ => return false,
        }
        let _ = conn;
        true
    }

    /// What a row carries of the three, for whoever draws it.
    pub(super) fn kept_of(&self, sid: &str) -> Value {
        let later = self.marks.later.get(sid);
        json!({
            "unread": self.marks.unread.contains(sid),
            "muted": self.marks.muted.contains(sid),
            "later": later.map(|later| json!({"kind": later.kind, "until": later.until, "says": later.says()})),
        })
    }
}
