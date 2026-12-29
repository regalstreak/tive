//! Live agent events -> transcript changes.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tive_proto::{ChatMessage, Role};

use crate::now_ms;
use crate::transcript::{
    TOOL_DIFF_CAP, TOOL_RESULT_CAP, cap, extract_diff, extract_text, from_agent_message, held_pictures, string,
    tool_calls, tool_message,
};

/// A long-running command can report output many times a second.
const TOOL_UPDATE_INTERVAL: Duration = Duration::from_millis(150);

#[derive(Debug, PartialEq)]
pub enum Op {
    /// The message with this id is new or changed.
    Upsert(String),
    Append {
        id: String,
        text: String,
        thinking: String,
    },
    Remove(String),
    Toast(String),
}

/// So many of the last messages may still change, and are written down each time.
const UNSETTLED: usize = 40;
/// No fewer than this many are put with those before them.
const PIECE: usize = 60;

/// The messages of a chat that do not change any more. They are written down once, in a file
/// that only grows, as a long chat has too much to write every few seconds.
#[derive(Clone, Default, Deserialize, Serialize)]
struct Settled {
    /// Which file: one that a message before its end changed in is not used again.
    file: u64,
    count: usize,
    /// How long the file was then. What comes after belongs to nothing.
    bytes: u64,
}

impl Settled {
    fn path(&self, folder: &Path, sid: &str) -> PathBuf {
        folder.join(format!("{sid}.{}.settled", self.file))
    }

    fn add(&mut self, folder: &Path, sid: &str, messages: &[ChatMessage]) -> std::io::Result<()> {
        if self.count == 0 {
            *self = Self { file: (now_ms() as u64).max(self.file + 1), count: 0, bytes: 0 };
        }
        let mut body = Vec::new();
        for message in messages {
            serde_json::to_writer(&mut body, message)?;
            body.push(b'\n');
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(self.path(folder, sid))?;
        file.set_len(self.bytes)?;
        file.seek(SeekFrom::End(0))?;
        file.write_all(&body)?;
        self.count += messages.len();
        self.bytes += body.len() as u64;
        Ok(())
    }

    fn is_there(&self, folder: &Path, sid: &str) -> bool {
        self.count == 0 || std::fs::metadata(self.path(folder, sid)).is_ok_and(|file| file.len() >= self.bytes)
    }

    /// None if not all of it is there.
    fn read(&self, folder: &Path, sid: &str) -> Option<Vec<ChatMessage>> {
        if self.count == 0 {
            return Some(Vec::new());
        }
        let file = std::fs::File::open(self.path(folder, sid)).ok()?;
        let lines = BufReader::new(file.take(self.bytes)).lines();
        let all: Option<Vec<_>> = lines.map(|line| serde_json::from_str(&line.ok()?).ok()).collect();
        all.filter(|all| all.len() == self.count)
    }
}

/// Removes the settled messages of a chat, but for those that `list` goes on from.
pub fn drop_settled(folder: &Path, sid: &str, list: Option<&Value>) {
    let kept = list.and_then(|list| list["settled"]["file"].as_u64()).map(|file| format!("{sid}.{file}.settled"));
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    for file in files {
        let name = file.file_name().to_string_lossy().into_owned();
        let is_its = name.ends_with(".settled") && name.split('.').next() == Some(sid);
        if is_its && kept.as_ref() != Some(&name) {
            std::fs::remove_file(file.path()).ok();
        }
    }
}

#[derive(Default)]
pub struct Messages {
    list: Vec<ChatMessage>,
    by_id: HashMap<String, usize>,
    /// The assistant message being streamed.
    live: Option<String>,
    counter: u64,
    tool_updates: HashMap<String, Instant>,
    settled: Settled,
}

impl Messages {
    pub fn replace(&mut self, list: Vec<ChatMessage>) {
        self.by_id = list.iter().enumerate().map(|(ix, m)| (m.id.clone(), ix)).collect();
        self.list = list;
        self.live = None;
        self.tool_updates.clear();
        self.settled.count = 0;
    }

    /// All of it, for the next bridge: what may still change, and where the rest is.
    pub fn state(&mut self, folder: &Path, sid: &str) -> std::io::Result<Value> {
        let unsettled = self.list.len().saturating_sub(UNSETTLED);
        let calm = self.list.iter().take(unsettled).position(|m| m.is_streaming).unwrap_or(unsettled);
        // It goes with the end of each turn, and the next one starts it anew.
        if !self.settled.is_there(folder, sid) {
            self.settled.count = 0;
        }
        let from = self.settled.count;
        if calm >= from + PIECE {
            self.settled.add(folder, sid, &self.list[from..calm])?;
        }
        let list = &self.list[self.settled.count..];
        Ok(json!({"list": list, "settled": self.settled, "live": self.live, "counter": self.counter}))
    }

    /// Whether all of it was there.
    pub fn restore(&mut self, folder: &Path, sid: &str, state: &Value) -> bool {
        let settled: Settled = serde_json::from_value(state["settled"].clone()).unwrap_or_default();
        let Some(mut list) = settled.read(folder, sid) else { return false };
        list.extend(serde_json::from_value::<Vec<_>>(state["list"].clone()).unwrap_or_default());
        self.replace(list);
        self.settled = settled;
        self.live = string(state, "live").map(str::to_owned);
        self.counter = state["counter"].as_u64().unwrap_or_default();
        true
    }

    /// A message changed: if it was settled, all are written down anew.
    fn touch(&mut self, ix: usize) {
        if ix < self.settled.count {
            self.settled.count = 0;
        }
    }

    pub fn all(&self) -> &[ChatMessage] {
        &self.list
    }

    pub fn get(&self, id: &str) -> Option<&ChatMessage> {
        self.by_id.get(id).map(|&ix| &self.list[ix])
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut ChatMessage> {
        let ix = *self.by_id.get(id)?;
        self.touch(ix);
        self.list.get_mut(ix)
    }

    pub fn upsert(&mut self, message: ChatMessage) -> Op {
        let id = message.id.clone();
        match self.by_id.get(&id) {
            Some(&ix) => {
                self.touch(ix);
                self.list[ix] = message;
            }
            None => {
                self.by_id.insert(id.clone(), self.list.len());
                self.list.push(message);
            }
        }
        Op::Upsert(id)
    }

    /// Lets go of the bytes of all but the newest pictures of tools: an agent
    /// that uses a browser takes hundreds. `drops` takes away their traces too,
    /// where no file has them. What is settled may keep them until then: they are only let go again.
    pub fn forget_pictures(&mut self, keep: usize, drops: bool) {
        let tools = self.list.iter_mut().rev().filter(|m| m.role == Role::Tool);
        let mut held = 0;
        for message in tools.filter(|m| m.attachments.iter().any(|a| !a.data.is_empty())) {
            held += message.attachments.len();
            if held > keep {
                message.attachments.iter_mut().for_each(|picture| picture.data = String::new());
                if drops {
                    message.attachments.clear();
                }
            }
        }
    }

    fn remove(&mut self, id: &str) {
        if let Some(ix) = self.by_id.remove(id) {
            self.touch(ix);
            self.list.remove(ix);
            for at in self.by_id.values_mut().filter(|at| **at > ix) {
                *at -= 1;
            }
        }
    }

    /// The last thing the agent said, for a notification.
    pub fn snippet(&self) -> String {
        let last = self.list.iter().rev().find(|m| m.role == Role::Assistant && !m.text.trim().is_empty());
        let Some(last) = last else { return "Done".into() };
        let flat = last.text.split_whitespace().collect::<Vec<_>>().join(" ");
        match flat.char_indices().nth(180) {
            Some(_) => flat.chars().take(179).chain(['…']).collect(),
            None => flat,
        }
    }

    /// The latest step of the current turn, such as "Editing main.rs".
    pub fn activity(&self) -> Option<String> {
        let turn = self.list.iter().rev().take_while(|m| m.role != Role::User);
        let step = turn.into_iter().find(|m| m.role == Role::Tool || !m.text.trim().is_empty())?;
        let path = step.tool_path.as_deref().unwrap_or_default();
        let file = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path);
        let command = step.tool_command.as_deref().unwrap_or_default().trim();
        Some(match step.tool_name.as_deref() {
            None => "Replying".into(),
            Some("bash") if !command.is_empty() => command.into(),
            Some("read") => format!("Reading {file}"),
            Some("edit" | "write") => format!("Editing {file}"),
            Some("grep" | "find" | "ls") => "Searching files".into(),
            Some(tool) => format!("Using {}", tool.replace('_', " ")),
        })
    }

    pub fn first_prompt(&self) -> Option<String> {
        let first = self.list.iter().find(|m| m.role == Role::User && !m.text.is_empty())?;
        Some(first.text.trim().chars().take(120).collect())
    }

    fn new_live(&mut self) -> String {
        self.counter += 1;
        format!("a{:x}-{}", now_ms(), self.counter)
    }

    fn start_live(&mut self, ops: &mut Vec<Op>) -> String {
        let id = self.new_live();
        let mut message = ChatMessage::new(&id, Role::Assistant);
        message.is_streaming = true;
        self.live = Some(id.clone());
        ops.push(self.upsert(message));
        id
    }

    /// The message a delta belongs to, for a stream that was joined midway.
    fn live_target(&mut self, ops: &mut Vec<Op>) -> String {
        if let Some(id) = self.live.clone().filter(|id| self.by_id.contains_key(id)) {
            return id;
        }
        self.touch(self.list.len().saturating_sub(1));
        let Some(last) = self.list.last_mut().filter(|m| m.role == Role::Assistant) else {
            return self.start_live(ops);
        };
        let id = last.id.clone();
        if !std::mem::replace(&mut last.is_streaming, true) {
            ops.push(Op::Upsert(id.clone()));
        }
        self.live = Some(id.clone());
        id
    }

    pub fn apply(&mut self, event: &Value) -> Vec<Op> {
        let mut ops = Vec::new();
        match string(event, "type").unwrap_or_default() {
            "message_start" => {
                if string(&event["message"], "role") == Some("assistant") {
                    self.start_live(&mut ops);
                }
            }
            "message_update" => self.message_update(&event["assistantMessageEvent"], &mut ops),
            "message_end" => {
                if string(&event["message"], "role") == Some("assistant") {
                    self.message_end(&event["message"], &mut ops);
                }
            }
            kind @ ("tool_execution_start" | "tool_execution_update" | "tool_execution_end") => {
                self.tool_execution(kind, event, &mut ops);
            }
            "agent_end" | "agent_settled" => {
                // Settled ones never are.
                for message in self.list.iter_mut().filter(|m| m.is_streaming) {
                    message.is_streaming = false;
                    ops.push(Op::Upsert(message.id.clone()));
                }
                self.live = None;
                self.tool_updates.clear();
            }
            "auto_retry_end" if event["success"] != true => {
                let error = string(event, "finalError").unwrap_or("provider error");
                ops.push(Op::Toast(format!("Turn failed: {error}")));
            }
            _ => {}
        }
        ops
    }

    fn message_update(&mut self, event: &Value, ops: &mut Vec<Op>) {
        match string(event, "type") {
            Some(kind @ ("text_delta" | "thinking_delta")) => {
                let id = self.live_target(ops);
                let delta = string(event, "delta").or_else(|| string(event, "content")).unwrap_or_default();
                if delta.is_empty() {
                    return;
                }
                let Some(message) = self.get_mut(&id) else { return };
                let (mut text, mut thinking) = (String::new(), String::new());
                if kind == "text_delta" {
                    message.text.push_str(delta);
                    text.push_str(delta);
                } else {
                    message.thinking.push_str(delta);
                    thinking.push_str(delta);
                }
                ops.push(Op::Append { id, text, thinking });
            }
            Some("toolcall_end") => {
                let call = &event["toolCall"];
                if let Some(id) = string(call, "id") {
                    let args = call.get("arguments").or_else(|| call.get("args"));
                    ops.push(self.upsert_tool(id, string(call, "name").unwrap_or("tool"), args));
                }
            }
            _ => {}
        }
    }

    /// (Re)builds a running tool's card, keeping what was already reported.
    fn upsert_tool(&mut self, id: &str, name: &str, args: Option<&Value>) -> Op {
        let mut message = tool_message(id, name, args, true);
        if let Some(existing) = self.get(id) {
            message.tool_result = existing.tool_result.clone();
            message.attachments = existing.attachments.clone();
            if message.tool_diff.is_empty() {
                message.tool_diff = existing.tool_diff.clone();
            }
        }
        self.upsert(message)
    }

    fn message_end(&mut self, message: &Value, ops: &mut Vec<Op>) {
        let live = self.live.take().filter(|id| self.by_id.contains_key(id));
        let id = live.clone().unwrap_or_else(|| self.new_live());
        let finished = from_agent_message(message, &id);
        if let Some(id) = live {
            if let Some(current) = self.get_mut(&id) {
                current.is_streaming = false;
                if let Some(finished) = finished {
                    if !finished.text.is_empty() {
                        current.text = finished.text;
                    }
                    if !finished.thinking.is_empty() {
                        current.thinking = finished.thinking;
                    }
                }
                // A turn that was only tool calls, or that failed before its
                // first token, would leave an empty bubble.
                if current.text.is_empty() && current.thinking.is_empty() && current.attachments.is_empty() {
                    self.remove(&id);
                    ops.push(Op::Remove(id));
                } else {
                    ops.push(Op::Upsert(id));
                }
            }
        } else if let Some(finished) = finished.filter(|m| !m.text.is_empty() || !m.thinking.is_empty()) {
            ops.push(self.upsert(finished));
        }
        for (id, name, args) in tool_calls(message) {
            if !self.by_id.contains_key(id) {
                ops.push(self.upsert(tool_message(id, name, args, true)));
            }
        }
    }

    fn tool_execution(&mut self, kind: &str, event: &Value, ops: &mut Vec<Op>) {
        let Some(id) = string(event, "toolCallId") else { return };
        let name = string(event, "toolName").unwrap_or("tool");
        if kind == "tool_execution_start" {
            ops.push(self.upsert_tool(id, name, event.get("args")));
            return;
        }
        let ended = kind == "tool_execution_end";
        if !ended {
            let now = Instant::now();
            if self.tool_updates.get(id).is_some_and(|at| now - *at < TOOL_UPDATE_INTERVAL) {
                return;
            }
            self.tool_updates.insert(id.to_owned(), now);
        }
        let result = &event[if ended { "result" } else { "partialResult" }];
        let text = extract_text(result);
        if !ended && text.is_none() {
            return;
        }
        let mut message = self.get(id).cloned().unwrap_or_else(|| tool_message(id, name, event.get("args"), true));
        message.is_streaming = !ended;
        if let Some(text) = text {
            message.tool_result = cap(&text, TOOL_RESULT_CAP);
        }
        if let Some(diff) = extract_diff(result).filter(|d| ended && !d.is_empty()) {
            message.tool_diff = cap(diff, TOOL_DIFF_CAP);
        }
        if ended {
            message.attachments = held_pictures(result, id);
        }
        if event["isError"] == true && message.tool_result.is_empty() {
            message.tool_result = "(tool error)".into();
        }
        ops.push(self.upsert(message));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn update(event: Value) -> Value {
        json!({"type": "message_update", "assistantMessageEvent": event})
    }

    #[test]
    fn deltas_build_one_message() {
        let mut m = Messages::default();
        m.apply(&json!({"type": "message_start", "message": {"role": "assistant"}}));
        m.apply(&update(json!({"type": "thinking_delta", "delta": "hm"})));
        m.apply(&update(json!({"type": "text_delta", "delta": "Hel"})));
        m.apply(&update(json!({"type": "text_delta", "delta": "lo"})));
        m.apply(&json!({"type": "message_end", "message": {"role": "assistant",
            "content": [{"type": "text", "text": "Hello"}]}}));
        let [message] = m.all() else { panic!() };
        assert_eq!((message.text.as_str(), message.thinking.as_str(), message.is_streaming), ("Hello", "hm", false));
    }

    #[test]
    fn a_turn_of_only_tool_calls_leaves_no_empty_bubble() {
        let mut m = Messages::default();
        m.apply(&json!({"type": "message_start", "message": {"role": "assistant"}}));
        m.apply(&json!({"type": "message_end", "message": {"role": "assistant",
            "content": [{"type": "toolCall", "id": "t", "name": "bash", "arguments": {"command": "ls"}}]}}));
        m.apply(&json!({"type": "tool_execution_end", "toolCallId": "t",
            "result": {"content": [{"type": "text", "text": "a.txt"}]}}));
        let [card] = m.all() else { panic!("{:?}", m.all()) };
        assert_eq!((card.tool_command.as_deref(), card.tool_result.as_str()), (Some("ls"), "a.txt"));
        assert!(!card.is_streaming);
        assert_eq!(m.get("t"), Some(card));
    }

    #[test]
    fn only_the_newest_pictures_are_held() {
        let mut m = Messages::default();
        for id in ["a", "b", "c"] {
            m.apply(&json!({"type": "tool_execution_end", "toolCallId": id, "toolName": "read",
                "result": {"content": [{"type": "image", "data": "AAAA", "mimeType": "image/png"}]}}));
        }
        let held = |m: &Messages| m.all().iter().map(|m| m.attachments[0].data.len()).collect::<Vec<_>>();
        assert_eq!(held(&m), [4, 4, 4]);
        m.forget_pictures(2, false);
        assert_eq!(held(&m), [0, 4, 4]);
        m.forget_pictures(1, true);
        assert_eq!(m.all().iter().map(|m| m.attachments.len()).collect::<Vec<_>>(), [1, 0, 1]);
    }

    #[test]
    fn a_long_chat_is_written_down_piece_by_piece() {
        let folder = std::env::temp_dir().join(format!("tive-live-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let message = |ix: usize| {
            let mut message = ChatMessage::new(format!("m{ix}"), Role::User);
            message.text = format!("said {ix}");
            message
        };
        let mut m = Messages::default();
        m.replace((0..300).map(message).collect());
        let state = m.state(&folder, "s").unwrap();
        assert_eq!((state["list"].as_array().unwrap().len(), &state["settled"]["count"]), (40, &json!(260)));
        let back = |state: &Value| {
            let mut back = Messages::default();
            back.restore(&folder, "s", state).then(|| back.all().to_vec())
        };
        assert_eq!(back(&state).unwrap(), m.all());

        // It only grows, and what was written after the last mark does not count.
        m.replace(m.all().to_vec());
        assert!(m.restore(&folder, "s", &state));
        (300..400).for_each(|ix| drop(m.upsert(message(ix))));
        let next = m.state(&folder, "s").unwrap();
        assert_eq!((&next["settled"]["file"], &next["settled"]["count"]), (&state["settled"]["file"], &json!(360)));
        assert_eq!(back(&next).unwrap(), m.all());
        assert_eq!(back(&state).unwrap(), m.all()[..300]);

        // An old message changes after all.
        let mut old = message(3);
        old.text = "changed".into();
        m.upsert(old);
        let last = m.state(&folder, "s").unwrap();
        assert_ne!(last["settled"]["file"], next["settled"]["file"]);
        assert_eq!(back(&last).unwrap(), m.all());
        drop_settled(&folder, "s", Some(&last));
        assert!(back(&last).is_some() && back(&next).is_none());
        drop_settled(&folder, "s", None);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);

        // That was the end of a turn, and the chat goes on: all of it is there again.
        (400..500).for_each(|ix| drop(m.upsert(message(ix))));
        let again = m.state(&folder, "s").unwrap();
        assert_eq!(back(&again).unwrap(), m.all());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn joining_midway_continues_the_last_message() {
        let mut m = Messages::default();
        let mut partial = ChatMessage::new("x", Role::Assistant);
        partial.text = "so ".into();
        m.replace(vec![partial]);
        m.apply(&update(json!({"type": "text_delta", "delta": "far"})));
        assert_eq!(m.all()[0].text, "so far");
        assert!(m.all()[0].is_streaming);
    }
}
