//! Comments on changed lines, collected until they are sent to the agent as one
//! message. They belong to a chat and are the same on all devices.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{State, text_of};

/// For one chat.
const MOST: usize = 200;
const LONGEST: usize = 8_000;
/// Of the line that is meant, as much as it takes to find it again.
const CODE: usize = 300;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
struct Comment {
    id: String,
    path: String,
    /// In the new file, or in the old one for a line that is gone.
    line: u32,
    removed: bool,
    code: String,
    text: String,
}

/// By chat.
pub(super) struct Comments {
    file: PathBuf,
    all: BTreeMap<String, Vec<Comment>>,
}

impl Comments {
    pub(super) fn load(file: PathBuf) -> Self {
        let all = std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { file, all }
    }

    pub(super) fn wire(&self, sid: &str) -> Value {
        json!({"type": "comments", "sid": sid, "comments": self.all.get(sid).map_or(&[][..], |all| all)})
    }

    /// A new one, or other words for the one at that line. Without words, it goes.
    fn set(&mut self, sid: &str, given: &Value) -> Result<(), &'static str> {
        let mut new: Comment = serde_json::from_value(given.clone()).map_err(|_| "that is not a comment")?;
        new.text = new.text.trim().to_owned();
        new.code = new.code.trim().chars().take(CODE).collect();
        if new.path.is_empty() {
            return Err("say which file it is about");
        }
        if new.text.len() > LONGEST {
            return Err("that is too long for a comment");
        }
        let all = self.all.entry(sid.to_owned()).or_default();
        let is_it = |one: &Comment| (&one.path, one.line, one.removed) == (&new.path, new.line, new.removed);
        let at = all.iter().position(is_it);
        match at {
            Some(at) if new.text.is_empty() => drop(all.remove(at)),
            Some(at) => (all[at].text, all[at].code) = (new.text, new.code),
            None if new.text.is_empty() => {}
            None if all.len() >= MOST => return Err("there are too many comments; send some first"),
            None => {
                new.id = uuid::Uuid::new_v4().to_string();
                all.push(new);
                all.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
            }
        }
        if all.is_empty() {
            self.all.remove(sid);
        }
        Ok(())
    }

    pub(super) fn forget(&mut self, sid: &str) {
        if self.all.remove(sid).is_some() {
            self.save();
        }
    }

    fn save(&self) {
        let body = serde_json::to_vec(&self.all).unwrap_or_default();
        if let Err(error) = crate::config::write_private(&self.file, &body) {
            crate::log!("could not save the comments: {error}");
        }
    }

    /// As the agent reads them, with what the user says besides.
    fn told(&self, sid: &str, also: &str) -> Option<String> {
        let all = self.all.get(sid).filter(|all| !all.is_empty())?;
        let mut told =
            String::from(if all.len() == 1 { "A comment on your change:\n" } else { "Comments on your changes:\n" });
        for one in all {
            let side = if one.removed { ", a line you removed" } else { "" };
            write!(told, "\n**{}:{}**{side}\n", one.path, one.line).ok();
            if !one.code.is_empty() {
                // Code may have backticks of its own.
                writeln!(told, "````\n{}\n````", one.code).ok();
            }
            writeln!(told, "{}", one.text).ok();
        }
        if !also.trim().is_empty() {
            write!(told, "\n{}\n", also.trim()).ok();
        }
        Some(told.trim_end().to_owned())
    }
}

impl State {
    /// `comments`, `comment_set {comment}`, `comments_drop` and `comments_send {text?}`, all with `sid`.
    pub(super) fn comment_command(&mut self, conn: u64, command: &Value) -> bool {
        let (kind, sid) = (text_of(command, "type"), text_of(command, "sid").to_owned());
        if !matches!(kind, "comments" | "comment_set" | "comments_drop" | "comments_send") {
            return false;
        }
        let refuse = |why: &str| json!({"type": "error", "cmd": kind, "id": command["id"], "message": why});
        if !self.sessions.contains_key(&sid) {
            let refused = refuse("there is no such chat");
            self.send(conn, &refused);
            return true;
        }
        match kind {
            "comments" => {
                self.send(conn, &self.comments.wire(&sid));
                return true;
            }
            "comment_set" => {
                if let Err(why) = self.comments.set(&sid, &command["comment"]) {
                    self.send(conn, &refuse(why));
                    return true;
                }
            }
            "comments_send" => {
                let Some(text) = self.comments.told(&sid, text_of(command, "text")) else {
                    self.send(conn, &refuse("there are no comments to send"));
                    return true;
                };
                let id = uuid::Uuid::new_v4().to_string();
                let mut prompt = json!({"type": "prompt", "sid": sid, "text": text, "localId": id});
                if let Some(when) = command["whenDone"].as_bool() {
                    prompt["whenDone"] = when.into();
                }
                self.command(conn, prompt, false);
                self.comments.all.remove(&sid);
            }
            _ => drop(self.comments.all.remove(&sid)),
        }
        self.comments.save();
        self.broadcast(&self.comments.wire(&sid));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_are_kept_changed_and_told_in_order() {
        let file = std::env::temp_dir().join(format!("tive-comments-{}.json", uuid::Uuid::new_v4()));
        let mut comments = Comments::load(file.clone());
        let on = |path: &str, line: u32, text: &str| json!({"path": path, "line": line, "code": "  let a = 1;", "text": text});
        comments.set("s", &on("b.rs", 3, "why?")).unwrap();
        comments.set("s", &on("a.rs", 9, "shorter")).unwrap();
        comments.set("s", &on("b.rs", 3, "why not 2?")).unwrap();
        comments.save();
        let mut back = Comments::load(file.clone());
        let told = back.told("s", "then run the tests").unwrap();
        let at = |words: &str| told.find(words).unwrap_or_else(|| panic!("{words} is not in {told}"));
        assert!(at("a.rs:9") < at("b.rs:3") && at("why not 2?") < at("then run the tests"));
        assert!(!told.contains("why?"));
        // Without words, one goes; and the last one leaves nothing behind.
        back.set("s", &on("a.rs", 9, " ")).unwrap();
        back.set("s", &on("b.rs", 3, "")).unwrap();
        assert!(back.all.is_empty() && back.told("s", "").is_none());
        assert!(back.set("s", &json!({"line": 1, "text": "x"})).is_err());
        std::fs::remove_file(file).unwrap();
    }
}
