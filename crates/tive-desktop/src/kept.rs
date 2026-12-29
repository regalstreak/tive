//! What was on the screen when the app was last used is there again with its first
//! picture, before the bridge has said a word. The bridge then puts right what changed.

use std::path::PathBuf;

use gpui::{App, Context, Entity};
use serde_json::{Value, json};
use tive_core::replica::Change;
use tive_core::service::write_private;

use crate::transcript::Transcript;
use crate::workspace::Workspace;

/// Of each computer that is looked at, one.
fn file(computer: Option<&str>) -> PathBuf {
    let name: String = computer.unwrap_or("here").chars().filter(char::is_ascii_alphanumeric).take(60).collect();
    crate::prefs::path().with_file_name("kept").join(format!("{name}.json"))
}

pub fn forget(computer: &str) {
    std::fs::remove_file(file(Some(computer))).ok();
}

/// What was kept, without the chat if another one is wanted now.
fn fitting(mut kept: Value, wanted: Option<&str>) -> Value {
    let sid = kept["sid"].as_str().unwrap_or_default().to_owned();
    let is_listed = kept["sessions"].as_array().is_some_and(|all| all.iter().any(|row| row["sid"] == *sid));
    if sid.is_empty() || !is_listed || wanted.is_some_and(|wanted| !sid.contains(wanted)) {
        (kept["sid"], kept["meta"], kept["messages"]) = (Value::Null, json!({}), json!([]));
        kept["start"] = 0.into();
    }
    kept
}

/// A transcript as it was; an empty one if nothing was kept.
pub fn transcript(computer: Option<&str>, wanted: Option<&str>, cx: &mut App) -> Entity<Transcript> {
    use gpui::AppContext as _;
    let kept = std::fs::read(file(computer)).ok().and_then(|raw| serde_json::from_slice::<Value>(&raw).ok());
    cx.new(|cx| {
        let mut transcript = Transcript::new(cx);
        if let Some(kept) = kept.filter(Value::is_object) {
            let restore = |replica: &mut tive_core::replica::Replica| {
                replica.restore(fitting(kept, wanted));
                vec![Change::Reset]
            };
            transcript.update(restore, cx);
        }
        transcript
    })
}

impl Workspace {
    fn to_keep(&self, cx: &App) -> Option<(PathBuf, Value)> {
        let column = self.columns.iter().find(|column| column.id == self.home)?;
        let replica = &column.transcript.read(cx).replica;
        // Not what was only shown because it had been kept.
        (self.is_first() && replica.connected && !replica.sessions.is_empty())
            .then(|| (file(self.computer.as_deref()), replica.keep()))
    }

    /// Written when the user turns to another app, so that a crash loses little, and when Tive ends.
    pub fn keep_screen(&self, is_end: bool, cx: &Context<Self>) {
        let Some((file, kept)) = self.to_keep(cx) else { return };
        let write = move || {
            if let Err(why) = write_private(&file, kept.to_string().as_bytes()) {
                eprintln!("could not keep what is shown: {why}");
            }
        };
        match is_end {
            true => write(),
            false => drop(std::thread::spawn(write)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_is_shown_again_only_if_it_is_there_and_wanted() {
        let kept = json!({"sid": "abc", "sessions": [{"sid": "abc"}], "messages": [{"text": "a"}], "start": 4});
        assert_eq!(fitting(kept.clone(), None), kept);
        assert_eq!(fitting(kept.clone(), Some("bc")), kept);
        assert_eq!(fitting(kept.clone(), Some("x"))["messages"], json!([]));
        let gone = json!({"sid": "abc", "sessions": [], "messages": [{"text": "a"}]});
        assert_eq!(fitting(gone, None)["sid"], Value::Null);
    }
}
