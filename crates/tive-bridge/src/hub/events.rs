//! What happens, as frames: a block opened, changed state, was renamed or closed.
//! One place, so that `tive events`, an app and a plugin all hear the same thing.
//!
//! Nothing is emitted until someone follows, and then what changed is what is new
//! against the last look, which keeps every kind of block in one place. An agent
//! hears of its own project only: it is handed the folder of its chat.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{State, string, text_of};

/// How often what changed is looked for, while someone follows.
const TICK: std::time::Duration = std::time::Duration::from_millis(400);
/// Blocks of a project at most, so that a huge project costs no more than this.
const MOST: usize = 400;

/// What a follower hears of.
#[derive(Clone, PartialEq)]
pub(super) enum Scope {
    /// Everything on this computer. Never for an agent.
    All,
    Project(PathBuf),
    /// One block, and what it started.
    Block(String),
}

impl Scope {
    /// The name of what was seen, which is kept as long as someone follows it.
    fn key(&self) -> String {
        match self {
            Scope::All => "all".into(),
            Scope::Project(folder) => format!("project:{}", folder.display()),
            Scope::Block(id) => format!("block:{id}"),
        }
    }
}

#[derive(Default)]
pub(super) struct Events {
    /// Who follows what, by connection.
    follow: HashMap<u64, Scope>,
    /// How each scope was when it was last looked at, by block id.
    seen: HashMap<String, HashMap<String, Value>>,
    /// It is being looked at again, and one look is enough.
    ticking: bool,
}

impl Events {
    pub(super) fn is_empty(&self) -> bool {
        self.follow.is_empty()
    }

    pub(super) fn forget(&mut self, conn: u64) {
        self.follow.remove(&conn);
        if self.follow.is_empty() {
            self.seen.clear();
        }
    }

    pub(super) fn follow(&mut self, conn: u64, scope: Scope) {
        self.follow.insert(conn, scope);
    }

    /// Takes what is there now as what was there, without saying anything about
    /// it: what happens from here on is the news.
    fn observe(&mut self, scope: &Scope, now: Vec<Value>) {
        let kept: HashMap<String, Value> = now.into_iter().map(|one| (text_of(&one, "id").to_owned(), one)).collect();
        self.seen.insert(scope.key(), kept);
    }

    /// The events since the last look: opened, closed, renamed, another state.
    fn changed(&mut self, scope: &Scope, now: Vec<Value>) -> Vec<Value> {
        let key = scope.key();
        let before = self.seen.remove(&key).unwrap_or_default();
        let mut events = Vec::new();
        for one in &now {
            let id = text_of(one, "id").to_owned();
            let was = before.get(&id);
            let event = match was {
                None => "opened",
                Some(was) if text_of(was, "state") != text_of(one, "state") => "state",
                Some(was) if text_of(was, "title") != text_of(one, "title") => "renamed",
                Some(_) => continue,
            };
            events.push(json!({"type": "event", "at": crate::now_ms(), "event": event, "block": one}));
        }
        for (id, was) in &before {
            if !now.iter().any(|one| text_of(one, "id") == id) {
                events.push(json!({"type": "event", "at": crate::now_ms(), "event": "closed", "block": was}));
            }
        }
        let kept: HashMap<String, Value> = now.into_iter().map(|one| (text_of(&one, "id").to_owned(), one)).collect();
        self.seen.insert(key, kept);
        events
    }
}

impl State {
    /// `events_follow`: it answers once, and then an `event` frame each time.
    pub(super) fn events_follow(&mut self, conn: u64, command: &Value) -> bool {
        let id = command["id"].clone();
        let what = &command["what"];
        let sid = text_of(command, "sid");
        let asked = string(what, "block").map(|block| Scope::Block(block.to_owned()));
        let scope = match (asked, what["all"] == true) {
            (Some(scope), _) => scope,
            // An agent hears of its own project, whatever it asked for.
            (None, true) if sid.is_empty() => Scope::All,
            (None, _) => {
                let own = self.sessions.get(sid).map(|session| session.cwd.clone());
                let wanted = string(what, "cwd").map(PathBuf::from).filter(|_| sid.is_empty());
                match own.or(wanted).or_else(|| self.project_of(sid, command)) {
                    Some(folder) => Scope::Project(folder),
                    None => Scope::All,
                }
            }
        };
        // Not another project's business, and not a block outside of it.
        if let Some(folder) = self.project_of(sid, command).filter(|_| !sid.is_empty()) {
            let is_ours = match &scope {
                Scope::All => false,
                Scope::Project(asked) => asked.starts_with(&folder) || folder.starts_with(asked),
                Scope::Block(block) => self.blocks_of(&folder).iter().any(|one| text_of(one, "id") == block),
            };
            if !is_ours {
                self.send(
                    conn,
                    &json!({"type": "error", "cmd": "events_follow", "id": id, "code": "not_allowed",
                        "message": "an agent hears of its own project only"}),
                );
                return true;
            }
        }
        let described = match &scope {
            Scope::All => "everything".to_owned(),
            Scope::Project(folder) => folder.display().to_string(),
            Scope::Block(block) => block.clone(),
        };
        self.send(conn, &json!({"type": "events_started", "id": id, "scope": described}));
        // What is there now is not news; what changes from here is.
        let now = self.now_in(&scope);
        self.events.observe(&scope, now);
        self.events.follow(conn, scope);
        self.events_poll();
        true
    }

    /// Looks at what is followed, says what changed, and comes back for more.
    pub(super) fn events_poll(&mut self) {
        self.events.ticking = false;
        if self.events.is_empty() {
            self.events.ticking = false;
            return;
        }
        let following: Vec<(u64, Scope)> =
            self.events.follow.iter().map(|(conn, scope)| (*conn, scope.clone())).collect();
        for (conn, scope) in following {
            if !self.connections.contains_key(&conn) {
                self.events.forget(conn);
                continue;
            }
            let now = self.now_in(&scope);
            for event in self.events.changed(&scope, now) {
                self.send(conn, &event);
            }
        }
        if !self.events.ticking {
            self.events.ticking = true;
            self.hub.after(TICK, super::Msg::EventsTick);
        }
    }

    /// What is in a scope now, as the same short shape for every kind of block.
    fn now_in(&self, scope: &Scope) -> Vec<Value> {
        let all = match scope {
            Scope::All => {
                let mut all = Vec::new();
                for folder in self.folders() {
                    all.extend(self.blocks_of(&folder));
                }
                all
            }
            Scope::Project(folder) => self.blocks_of(folder),
            Scope::Block(id) => self.started_by(id),
        };
        let mut seen = Vec::new();
        for one in all {
            if seen.iter().any(|before: &Value| text_of(before, "id") == text_of(&one, "id")) {
                continue;
            }
            seen.push(one);
            if seen.len() >= MOST {
                break;
            }
        }
        seen
    }

    /// The folders that have anything in them.
    fn folders(&self) -> Vec<PathBuf> {
        let chats = self.sessions.values().map(|session| session.cwd.clone());
        let terminals = self.shells.folders().map(Path::to_owned);
        let mut all: Vec<PathBuf> = chats.chain(terminals).collect();
        all.sort();
        all.dedup();
        all
    }

    /// Everything of one project, as `tive list` shows it.
    fn blocks_of(&self, folder: &Path) -> Vec<Value> {
        let mut all: Vec<Value> = Vec::new();
        let sessions = self.sessions.iter().filter(|(_, session)| session.cwd.starts_with(folder));
        for (sid, session) in sessions {
            let by = self.marks.children.get(sid).map(|child| child.by.clone());
            all.push(json!({"id": sid, "kind": "chat", "agent": session.kind.id, "state": session.state(),
                "title": session.title().unwrap_or("New chat"), "by": by}));
        }
        let here = folder.to_string_lossy();
        let shells = self.shells.wire()["terminals"].take();
        for shell in shells.as_array().into_iter().flatten() {
            if text_of(shell, "folder") != here {
                continue;
            }
            all.push(json!({"id": shell["id"], "kind": "terminal", "title": shell_name(shell),
                "state": shell_state(shell), "by": shell["job"]["by"], "folder": shell["folder"]}));
        }
        let pages = self.pages.wire()["pages"].take();
        for page in pages.as_array().into_iter().flatten() {
            if text_of(page, "folder") != here {
                continue;
            }
            all.push(json!({"id": page["id"], "kind": "page", "title": page["title"],
                "state": if page["problem"].is_null() { "open" } else { "failed" }, "by": page["by"],
                "folder": page["folder"]}));
        }
        let views = self.plugins.views()["views"].take();
        for view in views.as_array().into_iter().flatten() {
            if text_of(view, "folder") != here {
                continue;
            }
            all.push(json!({"id": view["id"], "kind": "view", "title": view["title"], "state": view["state"],
                "by": view["by"], "agent": view["plugin"], "folder": view["folder"]}));
        }
        all
    }

    /// One block and what it started.
    fn started_by(&self, id: &str) -> Vec<Value> {
        let Some(folder) = self.folder_of(id) else { return Vec::new() };
        let mut all = self.blocks_of(&folder);
        let is_child = |one: &Value| text_of(one, "by") == id;
        all.retain(|one| text_of(one, "id") == id || is_child(one));
        all
    }

    /// The project that a block is in, whatever kind it is.
    fn folder_of(&self, id: &str) -> Option<PathBuf> {
        if let Some(session) = self.sessions.get(id) {
            return Some(session.cwd.clone());
        }
        let in_folder = |mut wire: Value, kind: &str| -> Option<PathBuf> {
            let all = wire[kind].take();
            let all = all.as_array()?.iter().find(|one| text_of(one, "id") == id)?;
            Some(PathBuf::from(text_of(all, "folder")))
        };
        in_folder(self.shells.wire(), "terminals")
            .or_else(|| in_folder(self.pages.wire(), "pages"))
            .or_else(|| in_folder(self.plugins.views(), "views"))
    }
}

/// What a terminal of the bridge is called, as the apps show it.
fn shell_name(shell: &Value) -> String {
    string(shell, "name").map(str::to_owned).unwrap_or_else(|| format!("Terminal {}", shell["number"]))
}

/// How a terminal stands: open, working, done or failed.
fn shell_state(shell: &Value) -> &'static str {
    let job = &shell["job"];
    match (job.is_object(), job["has_ended"] == true) {
        (false, _) => "open",
        (true, false) => "working",
        (true, true) if job["code"] == 0 => "done",
        _ => "failed",
    }
}
