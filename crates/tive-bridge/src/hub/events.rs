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

/// By id, how each block was when it was last looked at.
type Seen = HashMap<String, Value>;

#[derive(Default)]
pub(super) struct Events {
    /// Who follows what, and what they were told so far. Several may follow the same.
    follow: HashMap<u64, (Scope, Seen)>,
    /// It will be looked at again anyway.
    ticking: bool,
}

impl Events {
    pub(super) fn forget(&mut self, conn: u64) {
        self.follow.remove(&conn);
    }
}

fn by_id(now: Vec<Value>) -> Seen {
    now.into_iter().map(|one| (text_of(&one, "id").to_owned(), one)).collect()
}

/// What is new since the last look: opened, closed, renamed, another state.
fn changed(before: &Seen, now: &[Value]) -> Vec<Value> {
    let event =
        |event: &str, block: &Value| json!({"type": "event", "at": crate::now_ms(), "event": event, "block": block});
    let mut events = Vec::new();
    for one in now {
        match before.get(text_of(one, "id")) {
            None => events.push(event("opened", one)),
            Some(was) => {
                if was["state"] != one["state"] {
                    events.push(event("state", one));
                }
                if was["title"] != one["title"] {
                    events.push(event("renamed", one));
                }
            }
        }
    }
    let is_gone = |id: &str| !now.iter().any(|one| text_of(one, "id") == id);
    events.extend(before.iter().filter(|(id, _)| is_gone(id)).map(|(_, was)| event("closed", was)));
    events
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
                let wanted = wanted.map(|cwd| crate::config::real(&cwd).unwrap_or(cwd));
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
        let now = by_id(self.now_in(&scope));
        self.events.follow.insert(conn, (scope, now));
        self.events_later();
        true
    }

    /// Looks at what is followed, says what changed, and comes back for more.
    pub(super) fn events_poll(&mut self) {
        self.events.ticking = false;
        let mut following = std::mem::take(&mut self.events.follow);
        for (conn, (scope, seen)) in &mut following {
            let now = self.now_in(scope);
            changed(seen, &now).iter().for_each(|event| self.send(*conn, event));
            *seen = by_id(now);
        }
        self.events.follow = following;
        self.events_later();
    }

    fn events_later(&mut self) {
        if !self.events.follow.is_empty() && !std::mem::replace(&mut self.events.ticking, true) {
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
    pub(super) fn folders(&self) -> Vec<PathBuf> {
        let chats = self.sessions.values().map(|session| session.cwd.clone());
        let terminals = self.shells.folders().map(Path::to_owned);
        let pages = self.board.folders();
        let mut all: Vec<PathBuf> = chats.chain(terminals).chain(pages).collect();
        all.sort();
        all.dedup();
        all
    }

    /// Every block there is, of every kind that runs or is kept, as the same short shape.
    pub(super) fn every_block(&self) -> Vec<Value> {
        let mut all: Vec<Value> = Vec::new();
        for (sid, session) in &self.sessions {
            let by = self.marks.children.get(sid).map(|child| child.by.clone());
            all.push(json!({"id": sid, "kind": "chat", "agent": session.kind.id, "state": session.state(),
                "title": session.title().unwrap_or("New chat"), "by": by, "folder": session.cwd}));
        }
        let shells = self.shells.wire()["terminals"].take();
        for shell in shells.as_array().into_iter().flatten() {
            all.push(json!({"id": shell["id"], "kind": "terminal", "title": shell_name(shell),
                "state": shell_state(shell), "by": shell["job"]["by"], "folder": shell["folder"]}));
        }
        let pages = self.pages.wire()["pages"].take();
        for page in pages.as_array().into_iter().flatten() {
            all.push(json!({"id": page["id"], "kind": "page", "title": page["title"],
                "state": if page["problem"].is_null() { "open" } else { "failed" }, "by": page["by"],
                "folder": page["folder"], "address": page["address"]}));
        }
        all.extend(self.board.cards());
        all.extend(self.quiets.cards());
        let views = self.plugins.views()["views"].take();
        for view in views.as_array().into_iter().flatten() {
            all.push(json!({"id": view["id"], "kind": "view", "title": view["title"], "state": view["state"],
                "by": view["by"], "agent": view["plugin"], "folder": view["folder"]}));
        }
        all
    }

    /// Everything of one project. Chats may be further down in it.
    pub(super) fn blocks_of(&self, folder: &Path) -> Vec<Value> {
        let mut all = self.every_block();
        all.retain(|one| match text_of(one, "kind") {
            "chat" => Path::new(text_of(one, "folder")).starts_with(folder),
            _ => Path::new(text_of(one, "folder")) == folder,
        });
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
    pub(super) fn folder_of(&self, id: &str) -> Option<PathBuf> {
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
            .or_else(|| self.board.project_of(id))
            .or_else(|| {
                let card = self.quiets.cards().find(|card| text_of(card, "id") == id)?;
                Some(PathBuf::from(text_of(&card, "folder")))
            })
            // Closed a moment ago, and still running.
            .or_else(|| self.shells.project_of(id))
    }
}

/// What a terminal of the bridge is called, as the apps show it.
pub(super) fn shell_name(shell: &Value) -> String {
    let name = string(shell, "name").or(string(&shell["job"], "command"));
    name.map_or_else(|| format!("Terminal {}", shell["number"]), str::to_owned)
}

/// How a terminal stands: open, working, waiting, done or failed. While it runs, as its program says.
pub(super) fn shell_state(shell: &Value) -> &str {
    let job = &shell["job"];
    if let Some(says) = shell["says"]["stand"].as_str().filter(|_| job["has_ended"] != true) {
        return says;
    }
    match (job.is_object(), job["has_ended"] == true) {
        (false, _) => "open",
        (true, false) => "working",
        (true, true) if job["code"] == 0 => "done",
        _ => "failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_changed_is_told() {
        let block = |id: &str, title: &str, state: &str| json!({"id": id, "title": title, "state": state});
        let before = by_id(vec![block("a", "A", "working"), block("b", "B", "open"), block("c", "C", "open")]);
        let now = [block("a", "Done", "done"), block("b", "B", "open"), block("d", "D", "open")];
        let told: Vec<_> = changed(&before, &now)
            .iter()
            .map(|one| format!("{} {}", text_of(one, "event"), text_of(&one["block"], "id")))
            .collect();
        assert_eq!(told, ["state a", "renamed a", "opened d", "closed c"]);
    }
}
