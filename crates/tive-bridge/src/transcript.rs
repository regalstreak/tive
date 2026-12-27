//! pi session files -> display-ready [`ChatMessage`]s.
//!
//! This is the only place that understands pi's on-disk message shapes. Files
//! reach hundreds of megabytes (inline base64 images), so entries are first
//! indexed with borrowed raw JSON and only the active branch is decoded.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{Map, Value};
use tive_proto::{Attachment, ChatMessage, Role};

pub const TOOL_RESULT_CAP: usize = 16 * 1024;
pub const TOOL_DIFF_CAP: usize = 64 * 1024;
const PREVIEW_CHARS: usize = 120;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionMeta {
    pub cwd: Option<String>,
    pub name: Option<String>,
    pub provider: Option<String>,
    pub model_id: Option<String>,
    pub thinking_level: Option<String>,
    pub preview: Option<String>,
    /// Why the last turn ended early, if it did.
    pub error: Option<String>,
}

#[derive(Debug)]
pub struct Transcript {
    pub meta: SessionMeta,
    pub messages: Vec<ChatMessage>,
}

/// The parts of a line needed to walk the tree, borrowing the rest.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry<'a> {
    #[serde(borrow, rename = "type", default)]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    parent_id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    message: Option<&'a RawValue>,
    #[serde(borrow, default)]
    cwd: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    name: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    provider: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    model_id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    thinking_level: Option<Cow<'a, str>>,
}

impl Entry<'_> {
    fn is(&self, kind: &str) -> bool {
        self.kind.as_deref() == Some(kind)
    }
}

/// Reads a session file. It is mapped rather than read: most of a large file is
/// base64 images that are skipped over and never need to be in memory at once.
pub fn read_session(path: &Path) -> std::io::Result<Transcript> {
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Ok(parse_session(b""));
    }
    // SAFETY: Agents only ever append to session files, so mapped bytes don't
    // change underneath us, and a file truncated by hand is not worth a copy.
    let map = unsafe { memmap2::Mmap::map(&file)? };
    Ok(parse_session(&map))
}

/// Parses a whole session. Lines that are not valid JSON are skipped: the last
/// one is routinely half-written while an agent is running.
pub fn parse_session(bytes: &[u8]) -> Transcript {
    let entries: Vec<Entry> = bytes
        .split(|b| *b == b'\n')
        .filter(|line| !line.trim_ascii().is_empty())
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect();
    let branch = active_branch(&entries);

    let mut meta = SessionMeta::default();
    for entry in &entries {
        if entry.is("session") && entry.cwd.is_some() {
            meta.cwd = owned(&entry.cwd);
        } else if (entry.is("session_info") || entry.is("session_name")) && entry.name.is_some() {
            meta.name = owned(&entry.name);
        }
    }
    for &ix in &branch {
        let entry = &entries[ix];
        if entry.is("model_change") {
            meta.provider = owned(&entry.provider).or(meta.provider);
            meta.model_id = owned(&entry.model_id).or(meta.model_id);
        } else if entry.is("thinking_level_change") {
            meta.thinking_level = owned(&entry.thinking_level).or(meta.thinking_level);
        }
    }

    let messages = flatten(branch.iter().map(|&ix| &entries[ix]), bytes);
    meta.preview = messages
        .iter()
        .find(|m| m.role == Role::User && !m.text.is_empty())
        .map(|m| m.text.trim().chars().take(PREVIEW_CHARS).collect());
    let last = branch.iter().rev().find_map(|&ix| entries[ix].message);
    let last = last.and_then(|raw| serde_json::from_str::<Value>(raw.get()).ok());
    meta.error = last.as_ref().and_then(failure).map(str::to_owned);
    Transcript { meta, messages }
}

/// Copies a session up to, not including, prompt number `prompts` of the active
/// branch, counted from zero. pi reads the copy as a session of its own.
pub fn branch_session(from: &Path, to: &Path, sid: &str, prompts: usize) -> std::io::Result<()> {
    use std::io::Write as _;
    let bytes = std::fs::read(from)?;
    let lines = bytes.split(|b| *b == b'\n').filter(|line| !line.trim_ascii().is_empty());
    let (lines, entries): (Vec<_>, Vec<Entry>) =
        lines.filter_map(|line| Some((line, serde_json::from_slice(line).ok()?))).unzip();
    let mut seen = 0;
    let mut kept = Vec::new();
    for ix in active_branch(&entries) {
        let message = entries[ix].message.and_then(|raw| serde_json::from_str::<Value>(raw.get()).ok());
        if message.is_some_and(|message| string(&message, "role") == Some("user")) {
            if seen == prompts {
                break;
            }
            seen += 1;
        }
        kept.push(ix);
    }
    let mut file = std::io::BufWriter::new(std::fs::File::create_new(to)?);
    let header =
        entries.iter().position(|entry| entry.is("session")).and_then(|ix| serde_json::from_slice(lines[ix]).ok());
    let mut header: Value = header.ok_or_else(|| std::io::Error::other("not a session file"))?;
    header["id"] = sid.into();
    header["parentSession"] = from.to_string_lossy().into();
    writeln!(file, "{header}")?;
    for ix in kept.into_iter().filter(|ix| !entries[*ix].is("session")) {
        file.write_all(lines[ix])?;
        file.write_all(b"\n")?;
    }
    file.flush()
}

fn owned(value: &Option<Cow<str>>) -> Option<String> {
    value.as_deref().map(str::to_owned)
}

/// Follows `parentId` from the last entry to the root and returns the chain
/// oldest first. A broken chain falls back to file order.
fn active_branch(entries: &[Entry]) -> Vec<usize> {
    let Some(last) = entries.len().checked_sub(1) else {
        return Vec::new();
    };
    let by_id: HashMap<&str, usize> =
        entries.iter().enumerate().filter_map(|(ix, entry)| Some((entry.id.as_deref()?, ix))).collect();
    let mut chain = vec![last];
    let mut parent = entries[last].parent_id.as_deref();
    while let Some(id) = parent {
        // More links than entries means a cycle.
        let next = by_id.get(id).filter(|_| chain.len() <= entries.len());
        let Some(&ix) = next else {
            return (0..entries.len()).collect();
        };
        chain.push(ix);
        parent = entries[ix].parent_id.as_deref();
    }
    chain.reverse();
    chain
}

fn flatten<'a>(entries: impl Iterator<Item = &'a Entry<'a>>, file: &[u8]) -> Vec<ChatMessage> {
    let mut out: Vec<ChatMessage> = Vec::new();
    let mut tool_at: HashMap<String, usize> = HashMap::new();
    let mut anonymous = 0;
    for entry in entries {
        if !entry.is("message") {
            continue;
        }
        let Some(Ok(message)) = entry.message.map(|raw| serde_json::from_str::<Value>(raw.get())) else {
            continue;
        };
        let id = entry.id.as_deref().map(str::to_owned).unwrap_or_else(|| {
            anonymous += 1;
            format!("e{}", anonymous - 1)
        });
        match string(&message, "role") {
            Some("user" | "bashExecution") => {
                let mut row = from_agent_message(&message, &id);
                if let Some((row, raw)) = row.as_mut().zip(entry.message).filter(|(r, _)| !r.attachments.is_empty()) {
                    locate_images(&mut row.attachments, raw, file);
                }
                out.extend(row);
            }
            Some("assistant") => {
                let row = from_agent_message(&message, &id);
                out.extend(row.filter(|m| !m.text.is_empty() || !m.thinking.is_empty() || !m.attachments.is_empty()));
                for (call_id, name, args) in tool_calls(&message) {
                    tool_at.insert(call_id.to_owned(), out.len());
                    out.push(tool_message(call_id, name, args, false));
                }
            }
            Some("toolResult") => {
                let Some(call_id) = string(&message, "toolCallId") else {
                    continue;
                };
                let text = extract_text(&message).unwrap_or_default();
                let diff = extract_diff(&message);
                let mut attachments = pictures(&message, call_id);
                if let Some(raw) = entry.message.filter(|_| !attachments.is_empty()) {
                    locate_images(&mut attachments, raw, file);
                }
                if let Some(&ix) = tool_at.get(call_id) {
                    let row = &mut out[ix];
                    row.attachments = attachments;
                    if !text.is_empty() {
                        row.tool_result = cap(&text, TOOL_RESULT_CAP);
                    }
                    if let Some(diff) = diff.filter(|d| !d.is_empty()) {
                        row.tool_diff = cap(diff, TOOL_DIFF_CAP);
                    }
                } else {
                    let mut row = ChatMessage::new(call_id, Role::Tool);
                    row.tool_name = Some(tool_name(string(&message, "toolName")));
                    row.attachments = attachments;
                    row.tool_result = cap(&text, TOOL_RESULT_CAP);
                    row.tool_diff = cap(diff.unwrap_or_default(), TOOL_DIFF_CAP);
                    out.push(row);
                }
            }
            _ => {}
        }
    }
    out
}

/// Records where each image's base64 sits in the file, so it can be read on its
/// own later. Base64 never needs JSON escapes, so the raw bytes are the payload.
fn locate_images(attachments: &mut [Attachment], message: &RawValue, file: &[u8]) {
    #[derive(Deserialize)]
    struct Message<'a> {
        #[serde(borrow)]
        content: Vec<Part<'a>>,
    }
    #[derive(Deserialize)]
    struct Part<'a> {
        #[serde(borrow, rename = "type")]
        kind: Cow<'a, str>,
        #[serde(borrow, default)]
        data: Option<&'a RawValue>,
    }
    let Ok(message) = serde_json::from_str::<Message>(message.get()) else { return };
    let images = message.content.iter().filter(|p| p.kind == "image").filter_map(|p| p.data);
    for (image, data) in attachments.iter_mut().zip(images) {
        // Without the surrounding quotes.
        let start = data.get().as_ptr() as usize + 1 - file.as_ptr() as usize;
        image.file_range = Some((start as u64, (start + image.size) as u64));
    }
}

/// Why the model did not finish this message.
pub fn failure(message: &Value) -> Option<&str> {
    let failed = string(message, "role") == Some("assistant") && string(message, "stopReason") == Some("error");
    failed.then(|| string(message, "errorMessage").unwrap_or("unknown error"))
}

/// Maps one pi AgentMessage to a row. Assistant tool calls are separate rows,
/// see [`tool_calls`].
pub fn from_agent_message(message: &Value, id: &str) -> Option<ChatMessage> {
    let role = match string(message, "role")? {
        "bashExecution" => {
            let mut row = ChatMessage::new(id, Role::Tool);
            row.tool_name = Some("bash".into());
            row.tool_command = string(message, "command").map(str::to_owned);
            row.tool_result = cap(string(message, "output").unwrap_or_default(), TOOL_RESULT_CAP);
            return Some(row);
        }
        "user" => Role::User,
        "assistant" => Role::Assistant,
        "toolResult" => Role::Tool,
        _ => return None,
    };
    let id = match role {
        Role::Tool => string(message, "toolCallId").unwrap_or(id),
        _ => id,
    };
    let mut row = ChatMessage::new(id, role);
    let mut text = String::new();
    let mut thinking = String::new();
    match message.get("content") {
        Some(Value::String(content)) => text.push_str(content),
        Some(Value::Array(parts)) => {
            for part in parts {
                match string(part, "type") {
                    Some("text") => {
                        if let Some(t) = string(part, "text") {
                            text.push_str(t);
                            text.push('\n');
                        }
                    }
                    Some("thinking") => {
                        thinking.push_str(string(part, "thinking").or_else(|| string(part, "text")).unwrap_or_default())
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    row.attachments = pictures(message, id);
    let text = if role == Role::User { tive_proto::typed(&text) } else { &text };
    row.text = trim(text).to_owned();
    row.thinking = trim(&thinking).to_owned();
    if role == Role::Tool {
        row.tool_name = Some(tool_name(string(message, "toolName")));
        row.tool_result = cap(&std::mem::take(&mut row.text), TOOL_RESULT_CAP);
        row.tool_diff = cap(extract_diff(message).unwrap_or_default(), TOOL_DIFF_CAP);
    }
    Some(row)
}

/// The pictures in what someone said or a tool returned, by reference.
fn pictures(container: &Value, id: &str) -> Vec<Attachment> {
    let parts = container.get("content").and_then(Value::as_array).into_iter().flatten().enumerate();
    let pictures = parts.filter(|(_, part)| string(part, "type") == Some("image")).filter_map(|(ix, part)| {
        Some(Attachment {
            name: "image".into(),
            mime_type: non_empty(string(part, "mimeType")).unwrap_or("image/png").into(),
            blob: format!("{id}/{ix}"),
            size: string(part, "data")?.len(),
            is_text: false,
            data: String::new(),
            file_range: None,
        })
    });
    pictures.collect()
}

/// The same with their bytes, for as long as no file has them.
pub fn held_pictures(container: &Value, id: &str) -> Vec<Attachment> {
    let mut pictures = pictures(container, id);
    for picture in &mut pictures {
        let ix = picture.blob.rsplit_once('/').and_then(|(_, ix)| ix.parse::<usize>().ok());
        picture.data = ix.and_then(|ix| string(&container["content"][ix], "data")).unwrap_or_default().to_owned();
    }
    pictures
}

/// `(call id, tool name, arguments)` for every tool call in an assistant message.
pub fn tool_calls(message: &Value) -> impl Iterator<Item = (&str, &str, Option<&Value>)> {
    let parts = message.get("content").and_then(Value::as_array);
    parts.into_iter().flatten().filter_map(|part| {
        (string(part, "type") == Some("toolCall")).then_some(())?;
        let args = part.get("arguments").or_else(|| part.get("args"));
        Some((string(part, "id")?, string(part, "name").unwrap_or("tool"), args))
    })
}

/// A tool card built from the call itself, before (or without) its result.
pub fn tool_message(id: &str, name: &str, args: Option<&Value>, streaming: bool) -> ChatMessage {
    let mut row = ChatMessage::new(id, Role::Tool);
    let name = tool_name(Some(name));
    if let Some(args) = args.and_then(Value::as_object) {
        let get = |key| args.get(key).and_then(Value::as_str);
        row.tool_path = get("path").map(str::to_owned);
        row.tool_command = get("command").or_else(|| get("cmd")).map(str::to_owned);
        row.tool_diff = cap(&synth_diff(&name, args), TOOL_DIFF_CAP);
    }
    row.tool_name = Some(name);
    row.is_streaming = streaming;
    row
}

/// The diff implied by an edit/write call, shown until the tool reports its own.
fn synth_diff(name: &str, args: &Map<String, Value>) -> String {
    let mut lines = Vec::new();
    if name == "write" {
        let content = args.get("content").and_then(Value::as_str);
        push_lines(&mut lines, '+', non_empty(content));
        return lines.join("\n");
    }
    if let Some(edits) = args.get("edits").and_then(Value::as_array) {
        for edit in edits {
            if let Some(edit) = edit.as_object() {
                push_lines(&mut lines, '-', old_text(edit));
                push_lines(&mut lines, '+', new_text(edit));
            }
            lines.push(String::new());
        }
    } else if let (Some(old), Some(new)) = (old_text(args), new_text(args)) {
        push_lines(&mut lines, '-', Some(old));
        push_lines(&mut lines, '+', Some(new));
    }
    lines.join("\n").trim_end().to_owned()
}

fn push_lines(lines: &mut Vec<String>, prefix: char, text: Option<&str>) {
    // The end of the last line is not a line of its own.
    let text = text.map(|t| t.strip_suffix('\n').unwrap_or(t));
    let text = text.into_iter().flat_map(|t| t.split('\n'));
    lines.extend(text.map(|line| format!("{prefix}{line}")));
}

fn old_text(args: &Map<String, Value>) -> Option<&str> {
    args.get("oldText").or_else(|| args.get("old_string"))?.as_str()
}

fn new_text(args: &Map<String, Value>) -> Option<&str> {
    args.get("newText").or_else(|| args.get("new_string"))?.as_str()
}

/// Joined text parts of a tool result, `None` when there is nothing to show.
pub fn extract_text(container: &Value) -> Option<String> {
    let parts = container.get("content")?.as_array()?;
    let mut text = String::new();
    for part in parts.iter().filter(|p| string(p, "type") == Some("text")) {
        if let Some(t) = string(part, "text") {
            text.push_str(t);
            text.push('\n');
        }
    }
    let text = trim(&text);
    (!text.is_empty()).then(|| text.to_owned())
}

pub fn extract_diff(container: &Value) -> Option<&str> {
    let details = container.get("details")?;
    string(details, "diff").or_else(|| string(details, "patch"))
}

/// Truncates to `limit` UTF-16 units, the unit the limits were defined in.
pub fn cap(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut units = 0;
    for (at, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > limit {
            return format!("{}\n…[truncated]", &text[..at]);
        }
    }
    text.to_owned()
}

pub(crate) fn string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str()
}

/// Trims whitespace and byte-order marks, which tools echo from Windows files.
fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !v.is_empty())
}

fn tool_name(name: Option<&str>) -> String {
    non_empty(name).unwrap_or("tool").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn session(lines: &[Value]) -> Transcript {
        parse_session(lines.iter().map(|l| format!("{l}\n")).collect::<String>().as_bytes())
    }

    fn entry(id: &str, parent: Option<&str>, message: Value) -> Value {
        json!({"type": "message", "id": id, "parentId": parent, "message": message})
    }

    #[test]
    fn follows_the_active_branch_and_ignores_the_abandoned_one() {
        let t = session(&[
            json!({"type": "session", "cwd": "/w"}),
            entry("a", None, json!({"role": "user", "content": "first"})),
            entry("b", Some("a"), json!({"role": "assistant", "content": [{"type": "text", "text": "old"}]})),
            entry("c", Some("a"), json!({"role": "assistant", "content": [{"type": "text", "text": "new"}]})),
        ]);
        assert_eq!(t.messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["first", "new"]);
        assert_eq!(t.meta.cwd.as_deref(), Some("/w"));
        assert_eq!(t.meta.preview.as_deref(), Some("first"));
    }

    #[test]
    fn a_branch_ends_before_the_given_prompt() {
        let folder = std::env::temp_dir().join(format!("tive-branch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let (from, to) = (folder.join("a.jsonl"), folder.join("b.jsonl"));
        let lines = [
            json!({"type": "session", "version": 3, "id": "old", "cwd": "/w"}),
            entry("a", None, json!({"role": "user", "content": "first"})),
            entry("b", Some("a"), json!({"role": "assistant", "content": [{"type": "text", "text": "one"}]})),
            entry("c", Some("b"), json!({"role": "user", "content": "second"})),
        ];
        std::fs::write(&from, lines.map(|line| format!("{line}\n")).concat()).unwrap();
        branch_session(&from, &to, "new", 1).unwrap();
        let copy = read_session(&to).unwrap();
        assert_eq!(copy.messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["first", "one"]);
        assert_eq!(copy.meta.cwd.as_deref(), Some("/w"));
        assert!(std::fs::read_to_string(&to).unwrap().contains(r#""id":"new""#));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_parent_cycle_falls_back_to_file_order() {
        let t = session(&[
            entry("a", Some("b"), json!({"role": "user", "content": "one"})),
            entry("b", Some("a"), json!({"role": "user", "content": "two"})),
        ]);
        assert_eq!(t.messages.len(), 2);
    }

    #[test]
    fn a_half_written_last_line_is_skipped() {
        let line = entry("a", None, json!({"role": "user", "content": "hi"}));
        assert_eq!(parse_session(format!("{line}\n{{\"type\":\"mess").as_bytes()).messages.len(), 1);
    }

    #[test]
    fn a_tool_result_fills_the_card_of_its_call() {
        let t = session(&[
            entry(
                "a",
                None,
                json!({"role": "assistant", "content": [
                {"type": "toolCall", "id": "t1", "name": "edit", "arguments":
                    {"path": "x.rs", "edits": [{"oldText": "a", "newText": "b\nc"}]}}]}),
            ),
            entry(
                "b",
                Some("a"),
                json!({"role": "toolResult", "toolCallId": "t1",
                "content": [{"type": "text", "text": "ok"}]}),
            ),
        ]);
        let [card] = &t.messages[..] else { panic!("{:?}", t.messages) };
        assert_eq!(card.tool_path.as_deref(), Some("x.rs"));
        assert_eq!(card.tool_diff, "-a\n+b\n+c");
        assert_eq!(card.tool_result, "ok");
    }

    #[test]
    fn images_are_referenced_not_inlined() {
        let t = session(&[entry(
            "a",
            None,
            json!({"role": "user", "content": [
            {"type": "text", "text": "see"}, {"type": "image", "data": "AAAA", "mimeType": "image/jpeg"}]}),
        )]);
        let image = &t.messages[0].attachments[0];
        let file = entry(
            "a",
            None,
            json!({"role": "user", "content": [
            {"type": "text", "text": "see"}, {"type": "image", "data": "AAAA", "mimeType": "image/jpeg"}]}),
        )
        .to_string();
        let (start, end) = image.file_range.unwrap();
        assert_eq!(&file[start as usize..end as usize], "AAAA");
        assert_eq!((image.blob.as_str(), image.size, image.mime_type.as_str()), ("a/1", 4, "image/jpeg"));
    }

    #[test]
    fn pictures_of_tools_are_found_in_the_file() {
        let call = json!({"role": "assistant", "content": [
            {"type": "toolCall", "id": "t1", "name": "read", "arguments": {"path": "a.png"}}]});
        let result = json!({"role": "toolResult", "toolCallId": "t1", "content": [
            {"type": "text", "text": "Read image"}, {"type": "image", "data": "AAAA", "mimeType": "image/png"}]});
        let t = session(&[entry("a", None, call), entry("b", Some("a"), result)]);
        let [tool] = &t.messages[..] else { panic!("{:?}", t.messages) };
        let [picture] = &tool.attachments[..] else { panic!("{tool:?}") };
        assert_eq!((&*picture.blob, &*picture.data, &*tool.tool_result), ("t1/1", "", "Read image"));
        assert!(picture.file_range.is_some());
    }

    #[test]
    fn cap_never_splits_a_character() {
        assert_eq!(cap("ab🙂c", 3), "ab\n…[truncated]");
        assert_eq!(cap("ab🙂c", 5), "ab🙂c");
    }
}
