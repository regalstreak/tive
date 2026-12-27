//! Chats of agents other than pi, kept ready to draw.
//!
//! Each agent has its own storage, and most can only be read by starting it.
//! So the bridge writes down what it showed: one file per chat, whose first
//! line describes the chat and whose other lines are its messages.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tive_proto::ChatMessage;

use crate::config::write_private;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Head {
    pub agent: String,
    /// The agent's own name for the chat.
    pub native: Option<String>,
    pub cwd: PathBuf,
    pub name: Option<String>,
    pub preview: Option<String>,
    pub mtime: i64,
    pub model: Value,
    pub thinking: Option<String>,
    pub access: Option<String>,
    pub origin: Value,
    pub usage: Value,
    /// It went from one agent to another, and is kept by us alone.
    pub moved: bool,
    /// Found in the agent's own list; its messages have not been fetched.
    pub is_listed_only: bool,
}

pub struct Chats {
    folder: PathBuf,
    heads: HashMap<String, Head>,
}

impl Chats {
    pub fn load(folder: PathBuf) -> Self {
        let files = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path());
        // One that was being written when the bridge was killed is no chat.
        let is_whole = |path: &std::path::PathBuf| {
            let is_partial = path.extension().is_some_and(|extension| extension == "tmp");
            if is_partial {
                std::fs::remove_file(path).ok();
            }
            !is_partial
        };
        let files = files.filter(is_whole);
        let heads = files.filter(|path| path.extension().is_some_and(|e| e == "jsonl")).filter_map(|path| {
            let mut first = String::new();
            BufReader::new(std::fs::File::open(&path).ok()?).read_line(&mut first).ok()?;
            Some((path.file_stem()?.to_string_lossy().into_owned(), serde_json::from_str(&first).ok()?))
        });
        Self { heads: heads.collect(), folder }
    }

    pub fn path(&self, sid: &str) -> PathBuf {
        self.folder.join(format!("{sid}.jsonl"))
    }

    pub fn get(&self, sid: &str) -> Option<&Head> {
        self.heads.get(sid)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Head)> {
        self.heads.iter()
    }

    pub fn knows(&self, agent: &str, native: &str) -> bool {
        self.heads.iter().any(|(sid, head)| {
            head.agent == agent && (head.native.as_deref() == Some(native) || (head.native.is_none() && sid == native))
        })
    }

    pub fn save(&mut self, sid: &str, head: Head, messages: &[ChatMessage]) -> std::io::Result<()> {
        let mut body = serde_json::to_vec(&head)?;
        for message in messages {
            body.push(b'\n');
            serde_json::to_writer(&mut body, message)?;
        }
        body.push(b'\n');
        self.heads.insert(sid.to_owned(), head);
        write_private(&self.path(sid), &body)
    }
}

pub fn read_messages(path: &Path) -> std::io::Result<Vec<ChatMessage>> {
    let lines = BufReader::new(std::fs::File::open(path)?).lines().skip(1);
    Ok(lines.map_while(Result::ok).filter_map(|line| serde_json::from_str(&line).ok()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tive_proto::Role;

    #[test]
    fn a_chat_comes_back_as_it_was() {
        let folder = std::env::temp_dir().join(format!("tive-chats-{}", uuid::Uuid::new_v4()));
        let mut chats = Chats::load(folder.clone());
        let head = Head { agent: "codex".into(), native: Some("n".into()), name: Some("Hi".into()), ..Head::default() };
        let mut message = ChatMessage::new("a", Role::Assistant);
        message.text = "two\nlines".into();
        chats.save("s", head.clone(), &[message.clone()]).unwrap();
        let again = Chats::load(folder.clone());
        assert_eq!(again.get("s"), Some(&head));
        assert!(again.knows("codex", "n") && !again.knows("claude", "n"));
        assert_eq!(read_messages(&again.path("s")).unwrap(), [message]);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
