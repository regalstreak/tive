//! Searching what was said in every chat.
//!
//! Session files are mostly pictures. What was said is copied to a plain text
//! file per chat, which is small enough to read through on every search and so
//! costs no memory in between.

use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{Value, json};
use tive_proto::{ChatMessage, Role};

use crate::chats::read_messages;
use crate::transcript::read_session;

const MOST: usize = 30;
/// Characters shown around a match.
const BEFORE: usize = 10;
const AFTER: usize = 90;

/// A chat to be found: its id, file, and whether pi wrote it.
pub type Source = (String, PathBuf, bool);

fn copy_of(folder: &Path, sid: &str) -> PathBuf {
    folder.join(format!("{}.txt", sid.replace(['/', '\\'], "_")))
}

fn changed(path: &Path) -> Option<Duration> {
    path.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()
}

/// Brings the copies up to date. The first time takes seconds, later ones only
/// read chats that changed.
pub fn refresh(folder: &Path, sources: &[Source]) {
    std::fs::create_dir_all(folder).ok();
    for (sid, path, is_pi) in sources {
        let copy = copy_of(folder, sid);
        if changed(&copy).is_some_and(|copied| changed(path).is_none_or(|written| written <= copied)) {
            continue;
        }
        let messages = if *is_pi { read_session(path).map(|session| session.messages) } else { read_messages(path) };
        if let Ok(messages) = messages {
            crate::config::write_private(&copy, said(&messages).as_bytes()).ok();
        }
    }
}

/// One line per message.
fn said(messages: &[ChatMessage]) -> String {
    let spoken = messages.iter().filter(|message| message.role != Role::Tool && !message.text.trim().is_empty());
    spoken.map(|message| message.text.split_whitespace().collect::<Vec<_>>().join(" ") + "\n").collect()
}

/// Chats in which `query` was said, with the latest place it was.
pub fn find(folder: &Path, sources: &[Source], query: &str) -> Vec<Value> {
    let query = query.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let found = sources.iter().filter_map(|(sid, ..)| {
        let text = std::fs::read_to_string(copy_of(folder, sid)).ok()?;
        let line = text.lines().rfind(|line| line.to_lowercase().contains(&query))?;
        let count = text.lines().filter(|line| line.to_lowercase().contains(&query)).count();
        Some(json!({"sid": sid, "count": count, "snippet": snippet(line, &query)}))
    });
    found.take(MOST).collect()
}

fn snippet(line: &str, query: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    // Lowercasing can change how many characters there are, so this can be a
    // little off, which only moves the window.
    let lower = line.to_lowercase();
    let at = lower.find(query).map_or(0, |byte| lower[..byte].chars().count()).min(chars.len());
    let start = at.saturating_sub(BEFORE);
    let end = (at + AFTER).min(chars.len());
    let cut: String = chars[start..end].iter().collect();
    format!("{}{}{}", if start > 0 { "…" } else { "" }, cut.trim(), if end < chars.len() { "…" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_latest_place_and_notices_changes() {
        let folder = std::env::temp_dir().join(format!("tive-search-{}", uuid::Uuid::new_v4()));
        let chat = folder.join("chat.jsonl");
        std::fs::create_dir_all(&folder).unwrap();
        let entry = |id: &str, text: &str| {
            json!({"type": "message", "id": id, "message": {"role": "user", "content": text}}).to_string() + "\n"
        };
        std::fs::write(&chat, entry("a", "The Plum\ntree")).unwrap();
        let sources = [("s".to_owned(), chat.clone(), true)];
        let copies = folder.join("copies");
        refresh(&copies, &sources);
        assert_eq!(find(&copies, &sources, "plum TREE"), [json!({"sid": "s", "count": 1, "snippet": "The Plum tree"})]);
        assert!(find(&copies, &sources, "pear").is_empty());
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&chat, entry("a", "plum") + &entry("b", "pear")).unwrap();
        refresh(&copies, &sources);
        assert_eq!(find(&copies, &sources, "pear").len(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn snippets_are_cut_around_the_match() {
        let line = format!("{}needle{}", "x".repeat(100), "y".repeat(200));
        let cut = snippet(&line, "needle");
        assert!(cut.starts_with("…x") && cut.contains("needle") && cut.ends_with("y…"), "{cut}");
        assert_eq!(snippet("ÀÉ needle", "needle"), "ÀÉ needle");
    }
}
