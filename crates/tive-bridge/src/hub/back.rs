//! Going back in a chat. Nothing is thrown away by it: the chat as it was stays
//! as a version, and every prompt that was said in several ways leads to the
//! others. Files go back turn by turn, but for those that changed since.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tive_proto::ChatMessage;

use super::{Msg, Place, Role, Session, State, now_ms, retell, string, text_of};
use crate::git::{Repo, WentBack};
use crate::translate::{self, Access, Fork, Kind, Protocol};

/// The chat as it went on after some prompt.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Version {
    native: Option<String>,
    /// Its agent and model, as both can change in a chat.
    agent: String,
    model: Value,
    moved: bool,
    fork: Option<Fork>,
    carried: Option<String>,
    /// Where pi keeps it.
    path: Option<PathBuf>,
    /// By the number of a prompt: a set of prompts that stand in for each other,
    /// and which of them it is.
    places: BTreeMap<usize, (u32, u32)>,
    used: i64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Versions {
    all: Vec<Version>,
    at: usize,
}

/// What the last step back can be taken back with.
pub struct Undone {
    messages: usize,
    /// The version it was, and the prompt it went back to.
    from: Option<(usize, usize)>,
    files: Option<WentBack>,
}

fn is_prompt(message: &ChatMessage) -> bool {
    message.role == Role::User && message.notice().is_none()
}

/// How many messages people would count from there on.
fn said_from(messages: &[ChatMessage], at: usize) -> usize {
    let said = messages[at..].iter().filter(|one| one.role != Role::Tool && one.notice().is_none());
    said.filter(|one| !one.text.trim().is_empty()).count()
}

/// For a chat that goes on from another, up to one of its messages: the chat its
/// agent can take the memory from, and what was said for one that cannot.
pub fn goes_on_from(old: &Session, end: usize) -> (Option<Fork>, Option<String>) {
    let messages = old.messages.all();
    if end == 0 {
        return (None, None);
    }
    let kept = &messages[..end];
    let carried = retell(old.kind, kept, Place::Earlier);
    // It may not have started on its own yet.
    let native = old.fork.as_ref().map(|fork| fork.native.clone()).or_else(|| old.native.clone());
    let fork = native.map(|native| {
        let before = messages.get(end).map(|left_out| {
            let text = left_out.text.trim();
            let alike = |m: &&ChatMessage| m.role == Role::User && m.text.trim() == text;
            (text.to_owned(), kept.iter().filter(alike).count())
        });
        // All of a chat that was itself cut is cut where that one is.
        let before = before.or_else(|| old.fork.as_ref()?.before.clone());
        Fork { native, before }
    });
    (fork, Some(carried))
}

impl Versions {
    /// Those that stand in for a prompt, each by the version used last, and
    /// which of them this is.
    fn siblings(&self, prompt: usize) -> Option<(usize, Vec<usize>)> {
        let (set, own) = *self.all.get(self.at)?.places.get(&prompt)?;
        let mut latest: BTreeMap<u32, usize> = BTreeMap::new();
        for (at, version) in self.all.iter().enumerate() {
            let Some((_, which)) = version.places.get(&prompt).filter(|place| place.0 == set) else { continue };
            let best = latest.entry(*which).or_insert(at);
            if at == self.at || (*best != self.at && version.used > self.all[*best].used) {
                *best = at;
            }
        }
        let at = latest.keys().position(|which| *which == own)?;
        Some((at, latest.into_values().collect::<Vec<_>>())).filter(|(_, all)| all.len() > 1)
    }

    /// For apps, by the ids of prompts: which of how many.
    pub fn marks(&self, messages: &[ChatMessage]) -> Value {
        let prompts = messages.iter().filter(|message| is_prompt(message)).enumerate();
        let marked = prompts.filter_map(|(at, message)| {
            let (which, all) = self.siblings(at)?;
            Some((message.id.clone(), json!([which + 1, all.len()])))
        });
        Value::Object(marked.collect())
    }
}

pub fn load(state: &Path) -> HashMap<String, Versions> {
    let folders = std::fs::read_dir(state.join("versions")).into_iter().flatten().flatten();
    let read = |folder: std::fs::DirEntry| {
        let known = std::fs::read(folder.path().join("index.json")).ok()?;
        Some((folder.file_name().to_string_lossy().into_owned(), serde_json::from_slice(&known).ok()?))
    };
    folders.filter_map(read).collect()
}

impl State {
    fn versions_of(&self, sid: &str) -> PathBuf {
        self.config.state_dir.join("versions").join(sid)
    }

    fn save_versions(&self, sid: &str) -> Result<(), String> {
        let index = self.versions_of(sid).join("index.json");
        let known = serde_json::to_vec(&self.versions.get(sid)).unwrap_or_default();
        crate::config::write_private(&index, &known).map_err(|error| format!("could not keep the chat: {error}"))
    }

    /// Writes down the chat as it is, as the version it is.
    fn stash(&mut self, sid: &str) -> Result<usize, String> {
        let folder = self.versions_of(sid);
        let failed = |error: std::io::Error| format!("could not keep the chat: {error}");
        crate::config::private_folder(&folder).map_err(failed)?;
        let session = self.sessions.get(sid).ok_or("no such session")?;
        let known = self.versions.entry(sid.to_owned()).or_default();
        if known.all.is_empty() {
            known.all.push(Version::default());
        }
        let at = known.at;
        let messages = serde_json::to_vec(session.messages.all()).unwrap_or_default();
        crate::config::write_private(&folder.join(format!("{at}.json")), &messages).map_err(failed)?;
        let path = session.path.clone().filter(|path| session.is_pi() && path.exists());
        if let Some(path) = &path {
            std::fs::copy(path, folder.join(format!("{at}.jsonl"))).map_err(failed)?;
        }
        let version = &mut known.all[at];
        version.native.clone_from(&session.native);
        (version.agent, version.model, version.moved) = (session.kind.id.into(), session.model.clone(), session.moved);
        version.fork.clone_from(&session.fork);
        version.carried.clone_from(&session.carried);
        (version.path, version.used) = (path, now_ms());
        self.save_versions(sid)?;
        Ok(at)
    }

    /// The agent's own chat behind this one is not the one it goes on with, and
    /// is no chat of its own either.
    fn leave(&mut self, sid: &str) {
        let native = self.sessions.get(sid).and_then(|session| session.native.clone());
        if native.is_some_and(|native| self.marks.left.insert(native)) {
            self.save_marks();
        }
    }

    /// Makes the chat what it is in a version.
    fn put_on(&mut self, sid: &str, at: usize) -> Result<(), String> {
        let folder = self.versions_of(sid);
        let version = self.versions.get(sid).and_then(|known| known.all.get(at)).cloned().ok_or("it is gone")?;
        let messages = std::fs::read(folder.join(format!("{at}.json"))).map_err(|error| error.to_string())?;
        let messages: Vec<ChatMessage> = serde_json::from_slice(&messages).map_err(|error| error.to_string())?;
        self.kill(sid);
        self.leave(sid);
        let session = self.sessions.get_mut(sid).ok_or("no such session")?;
        // As it is now, which the version may not be.
        if session.is_pi() && !version.moved {
            match &version.path {
                Some(path) => {
                    std::fs::copy(folder.join(format!("{at}.jsonl")), path).map_err(|error| error.to_string())?;
                }
                None => session.path.iter().for_each(|path| drop(std::fs::remove_file(path))),
            }
            session.path.clone_from(&version.path);
        }
        if !version.agent.is_empty() {
            session.kind = translate::kind(&version.agent);
            (session.model, session.moved) = (version.model, version.moved);
        }
        (session.native, session.fork, session.carried) = (version.native, version.fork, version.carried);
        session.messages.replace(messages);
        session.loaded = true;
        session.problem = Value::Null;
        session.outstanding.clear();
        if let Some(known) = self.versions.get_mut(sid) {
            known.at = at;
        }
        self.save_versions(sid)?;
        self.save_chat(sid);
        let viewers = self.sessions.get(sid).map(|session| session.viewers.clone()).unwrap_or_default();
        viewers.into_iter().for_each(|conn| self.send_snapshot(conn, sid));
        self.schedule_scan();
        // The next message should not have to wait for it.
        self.ensure_process(sid);
        Ok(())
    }

    /// Where going back to a message leads: its place, and the number of the
    /// prompt. From something the agent said, that is the prompt after it.
    fn way_back(&self, sid: &str, message: &str) -> Result<(usize, usize), String> {
        let session = self.sessions.get(sid).ok_or("no such session")?;
        if session.busy {
            return Err("stop the agent first".into());
        }
        if session.terminal.is_some() {
            return Err("go back in the terminal that runs this chat".into());
        }
        let messages = session.messages.all();
        let from = messages.iter().position(|one| one.id == message).ok_or("no such message")?;
        let at = messages.iter().skip(from).position(is_prompt).ok_or("that is where the chat is")? + from;
        Ok((at, messages[..at].iter().filter(|one| is_prompt(one)).count()))
    }

    /// Goes on with another agent in the same chat, which is told what was said.
    pub(super) fn change_agent(&mut self, sid: &str, kind: &'static Kind) -> Result<(), String> {
        let session = self.sessions.get(sid).ok_or("no such session")?;
        if session.busy {
            return Err("stop the agent first".into());
        }
        if session.terminal.is_some() {
            return Err("this chat runs in a terminal, with the agent that is there".into());
        }
        let (old, is_pi, path) = (session.kind, session.is_pi(), session.path.clone());
        let access = session.access(sid, &self.marks);
        let mut messages = session.messages.all().to_vec();
        for message in messages.iter_mut().filter(|message| message.role != Role::User) {
            message.agent.get_or_insert_with(|| old.id.to_owned());
        }
        // The file of pi, which has the pictures, is not looked into any more.
        for picture in messages.iter_mut().flat_map(|message| &mut message.attachments) {
            if picture.data.is_empty()
                && let Some(data) = path.as_deref().and_then(|path| super::read_picture(path, picture, is_pi))
            {
                picture.data = data;
            }
        }
        self.kill(sid);
        self.leave(sid);
        let carried = retell(old, &messages, Place::Taken);
        let session = self.sessions.get_mut(sid).ok_or("no such session")?;
        session.messages.replace(messages);
        (session.kind, session.moved, session.loaded) = (kind, true, true);
        (session.native, session.fork) = (None, None);
        (session.carried, session.carried_from) = (Some(carried), None);
        (session.thinking, session.thinking_levels) = (None, None);
        (session.usage, session.limits) = (Value::Null, Vec::new());
        // A pi without limits has none to pass on; all others are kept.
        let had_none = old.protocol == Protocol::Pi && access == Access::Full;
        session.access = if had_none { Access::default() } else { access };
        if kind.protocol == Protocol::Pi {
            self.limit(sid, access);
        }
        self.save_chat(sid);
        let viewers = self.sessions.get(sid).map(|session| session.viewers.clone()).unwrap_or_default();
        viewers.into_iter().for_each(|conn| self.send_snapshot(conn, sid));
        self.schedule_scan();
        Ok(())
    }

    /// The commands about it. False if it is none of them.
    pub(super) fn back_command(&mut self, conn: u64, sid: &str, command: &Value) -> bool {
        let done = match text_of(command, "type") {
            "going_back" => self.going_back(conn, sid, command),
            "go_back" => self.go_back(conn, sid, command),
            "bring_back" => self.bring_back(conn, sid, command),
            "version" => self.change_version(sid, command),
            _ => return false,
        };
        if let Err(why) = done {
            let kind = &command["type"];
            self.send(conn, &json!({"type": "error", "cmd": kind, "id": command["id"], "sid": sid, "message": why}));
        }
        true
    }

    /// What it would do, before it is done.
    fn going_back(&mut self, conn: u64, sid: &str, command: &Value) -> Result<(), String> {
        let (at, prompt) = self.way_back(sid, text_of(command, "message"))?;
        let Some(session) = self.sessions.get(sid) else { return Ok(()) };
        let count = said_from(session.messages.all(), at);
        let mut frame = json!({"type": "going_back", "id": command["id"], "sid": sid, "message": command["message"],
            "messages": count, "files": [], "left": []});
        let (hub, cwd, sid) = (self.hub.clone(), session.cwd.clone(), sid.to_owned());
        self.in_order(&sid.clone(), move || {
            if let Some((files, left)) = Repo::find(&cwd).and_then(|repo| repo.changed_since(&sid, prompt).ok()) {
                (frame["files"], frame["left"]) = (json!(files), json!(left));
            }
            hub.send(Msg::Reply { conn, frame });
        });
        Ok(())
    }

    /// Back to just before a prompt: the chat, the files, or both.
    fn go_back(&mut self, conn: u64, sid: &str, command: &Value) -> Result<(), String> {
        let (_, prompt) = self.way_back(sid, text_of(command, "message"))?;
        if command["files"] != true {
            return self.went_back(conn, command.clone(), None);
        }
        let cwd = self.sessions.get(sid).map(|session| session.cwd.clone()).unwrap_or_default();
        let (hub, command, sid) = (self.hub.clone(), command.clone(), sid.to_owned());
        // Nobody may change them meanwhile.
        if let Some(session) = self.sessions.get_mut(&sid) {
            session.busy = true;
        }
        self.in_order(&sid.clone(), move || {
            let files = Repo::find(&cwd).ok_or("this folder is not a git repository".to_owned());
            let files = files.and_then(|repo| repo.undo_since(&sid, prompt));
            hub.send(Msg::WentBack { conn, command, files });
        });
        Ok(())
    }

    /// Once the files are, if they had to.
    pub(super) fn files_went_back(&mut self, conn: u64, command: Value, files: Result<WentBack, String>) {
        let sid = text_of(&command, "sid").to_owned();
        if let Some(session) = self.sessions.get_mut(&sid) {
            session.busy = false;
        }
        let done = match command["type"] == "bring_back" {
            true => files.and_then(|_| self.brought_back(conn, &sid, &command)),
            false => files.and_then(|files| self.went_back(conn, command.clone(), Some(files))),
        };
        if let Err(why) = done {
            let kind = &command["type"];
            self.send(conn, &json!({"type": "error", "cmd": kind, "id": command["id"], "sid": sid, "message": why}));
            self.emit_meta(&sid);
        }
        self.count_changes(&sid);
    }

    fn went_back(&mut self, conn: u64, command: Value, files: Option<WentBack>) -> Result<(), String> {
        let sid = text_of(&command, "sid").to_owned();
        let (at, prompt) = self.way_back(&sid, text_of(&command, "message"))?;
        let session = self.sessions.get(&sid).ok_or("no such session")?;
        let messages = session.messages.all();
        let (text, count) = (messages[at].text.clone(), said_from(messages, at));
        let left = files.as_ref().map(|files| files.left.clone()).unwrap_or_default();
        let mut undone = Undone { messages: 0, from: None, files };
        if command["chat"] != false {
            undone.from = Some((self.cut(&sid, at, prompt)?, prompt));
            undone.messages = count;
        }
        if let Some(session) = self.sessions.get_mut(&sid) {
            session.undone = Some(undone);
        }
        self.emit_meta(&sid);
        // What was asked there can be asked in another way.
        let frame = json!({"type": "went_back", "id": command["id"], "sid": sid, "text": text, "left": left,
            "chat": command["chat"] != false, "then": command["then"].is_object()});
        self.send(conn, &frame);
        if command["then"].is_object() {
            self.command(conn, command["then"].clone(), false);
        }
        Ok(())
    }

    /// Leaves out a message and all after it. Returns the version it was.
    fn cut(&mut self, sid: &str, at: usize, prompt: usize) -> Result<usize, String> {
        let from = self.stash(sid)?;
        let folder = self.versions_of(sid);
        let session = self.sessions.get(sid).ok_or("no such session")?;
        let kept = &session.messages.all()[..at];
        let known = self.versions.get_mut(sid).ok_or("no versions")?;
        let to = known.all.len();
        let mut version = Version {
            used: now_ms(),
            agent: session.kind.id.into(),
            model: session.model.clone(),
            moved: session.moved,
            ..Version::default()
        };
        if session.is_pi() {
            let prompts = kept.iter().filter(|one| one.role == Role::User).count();
            if prompts > 0 {
                let path = session.path.clone().filter(|path| path.exists()).ok_or("this chat is not saved yet")?;
                let file = folder.join(format!("{to}.jsonl"));
                super::branch_session(&path, &file, sid, prompts).map_err(|error| error.to_string())?;
                version.path = Some(path);
            }
        } else {
            (version.fork, version.carried) = goes_on_from(session, at);
            // Claude is told the name of its new chat; others tell it.
            let is_told = session.kind.protocol == Protocol::Claude;
            version.native = is_told.then(|| uuid::Uuid::new_v4().to_string());
        }
        let messages = serde_json::to_vec(kept).unwrap_or_default();
        let written = crate::config::write_private(&folder.join(format!("{to}.json")), &messages);
        written.map_err(|error| format!("could not keep the chat: {error}"))?;
        let places = known.all.iter().flat_map(|version| version.places.values()).copied().collect::<Vec<_>>();
        let next_set = places.iter().map(|(set, _)| set + 1).max().unwrap_or(0);
        let (set, _) = *known.all[from].places.entry(prompt).or_insert((next_set, 0));
        let next = places.iter().filter(|(one, _)| *one == set).map(|(_, which)| which + 1).max().unwrap_or(1);
        version.places = known.all[from].places.range(..prompt).map(|(at, place)| (*at, *place)).collect();
        version.places.insert(prompt, (set, next));
        known.all.push(version);
        self.put_on(sid, to)?;
        Ok(from)
    }

    /// Takes the last step back back.
    fn bring_back(&mut self, conn: u64, sid: &str, command: &Value) -> Result<(), String> {
        let session = self.sessions.get_mut(sid).ok_or("no such session")?;
        if session.busy {
            return Err("stop the agent first".into());
        }
        let undone = session.undone.as_ref().ok_or("there is nothing to bring back")?;
        let Some(files) = undone.files.clone() else { return self.brought_back(conn, sid, command) };
        session.busy = true;
        let (hub, cwd, sid, command) = (self.hub.clone(), session.cwd.clone(), sid.to_owned(), command.clone());
        tokio::task::spawn_blocking(move || {
            let repo = Repo::find(&cwd).ok_or("this folder is not a git repository".to_owned());
            let files = repo.and_then(|repo| repo.bring_back(&sid, files));
            hub.send(Msg::WentBack { conn, command, files });
        });
        Ok(())
    }

    fn brought_back(&mut self, conn: u64, sid: &str, command: &Value) -> Result<(), String> {
        let undone = self.sessions.get_mut(sid).and_then(|session| session.undone.take());
        if let Some((from, prompt)) = undone.and_then(|undone| undone.from) {
            // Nothing was said in the one that is left.
            if let Some(known) = self.versions.get_mut(sid).filter(|known| known.at + 1 == known.all.len()) {
                known.all.pop();
                let set = known.all[from].places.get(&prompt).map(|place| place.0);
                let alike = known.all.iter().filter(|one| one.places.get(&prompt).map(|place| place.0) == set);
                if alike.count() == 1 {
                    known.all[from].places.remove(&prompt);
                }
            }
            self.put_on(sid, from)?;
        }
        self.emit_meta(sid);
        self.send(conn, &json!({"type": "brought_back", "id": command["id"], "sid": sid}));
        Ok(())
    }

    /// Shows the chat as it went on after another wording of a prompt.
    fn change_version(&mut self, sid: &str, command: &Value) -> Result<(), String> {
        let (at, prompt) = self.way_back(sid, text_of(command, "message"))?;
        let session = self.sessions.get(sid).ok_or("no such session")?;
        if session.messages.all().get(at).is_none_or(|one| Some(&*one.id) != string(command, "message")) {
            return Err("no such message".into());
        }
        let known = self.versions.get(sid).ok_or("there is only this one")?;
        let (_, all) = known.siblings(prompt).ok_or("there is only this one")?;
        let to =
            command["to"].as_u64().and_then(|to| all.get((to as usize).checked_sub(1)?)).ok_or("no such version")?;
        let to = *to;
        self.stash(sid)?;
        if let Some(session) = self.sessions.get_mut(sid) {
            session.undone = None;
        }
        self.put_on(sid, to)?;
        self.emit_meta(sid);
        Ok(())
    }
}

impl Undone {
    /// For apps, as long as it can be brought back.
    pub fn wire(&self) -> Value {
        let files = self.files.as_ref().map_or(0, |files| files.count);
        json!({"messages": self.messages, "files": files})
    }
}
