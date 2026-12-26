//! Whatever runs, seen as one kind of thing: a chat or a terminal, each with an
//! id, a state, and the chat that started it. Apps show those of the open chat
//! as cards; `tive` lists, reads, tells and ends them. An agent that works
//! beside another is a chat that belongs to a chat, and nothing more.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Marks, Role, Session, State, brief, retell, string, text_of};
use crate::translate::{self, Access};

/// Agents may start agents, but one that does nothing else must end somewhere.
const DEEPEST: usize = 3;

/// A chat that another one started.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Child {
    pub by: String,
    /// Its card was put away. The chat stays.
    #[serde(default)]
    pub closed: bool,
}

impl Marks {
    /// The chat that started this one, as long as that shows.
    pub fn parent(&self, sid: &str) -> Option<&str> {
        self.children.get(sid).filter(|child| !child.closed).map(|child| &*child.by)
    }

    /// How many chats are above it.
    fn depth(&self, sid: &str) -> usize {
        let up = |sid: &&str| self.children.get(*sid).map(|child| &*child.by);
        std::iter::successors(Some(sid), up).take(DEEPEST + 1).count() - 1
    }
}

impl Session {
    fn state(&self) -> &'static str {
        match self.doing().0 {
            true => "waiting",
            false if self.busy => "working",
            false if self.problem.is_object() => "failed",
            false => "done",
        }
    }

    /// What it said last, all of it.
    fn last_words(&self) -> String {
        let said = self.messages.all().iter().rfind(|m| m.role == Role::Assistant && !m.text.trim().is_empty());
        said.map(|message| message.text.clone()).unwrap_or_default()
    }
}

impl State {
    /// Everything in the folder of a chat, and what it started elsewhere.
    fn blocks(&mut self, sid: &str, command: &Value) -> Vec<Value> {
        let folder = self.project_of(sid, command);
        let shells = self.shells.wire()["terminals"].take();
        let shells = shells.as_array().into_iter().flatten().filter(|shell| {
            Some(text_of(shell, "folder")) == folder.as_ref().and_then(|folder| folder.to_str())
                || shell["job"]["by"] == *sid
        });
        let shells = shells.map(|shell| {
            let job = &shell["job"];
            let state = match (job.is_object(), job["has_ended"] == true) {
                (false, _) => "open",
                (true, false) => "working",
                (true, true) if job["code"] == 0 => "done",
                _ => "failed",
            };
            let title = string(shell, "name").or(string(job, "command"));
            let title = title.map_or_else(|| format!("Terminal {}", shell["number"]), str::to_owned);
            json!({"id": shell["id"], "kind": "terminal", "title": title, "state": state, "by": job["by"],
                "code": job["code"], "folder": shell["folder"]})
        });
        let mut all: Vec<_> = shells.collect();
        let pages = self.pages.wire()["pages"].take();
        let here = folder.as_ref().and_then(|folder| folder.to_str());
        let pages = pages.as_array().into_iter().flatten().filter(|page| Some(text_of(page, "folder")) == here);
        all.extend(pages.map(|page| {
            json!({"id": page["id"], "kind": "page", "title": page["title"], "state": "open", "by": page["by"],
                "folder": page["folder"], "activity": page["address"]})
        }));
        let views = self.plugins.views()["views"].take();
        let views = views.as_array().into_iter().flatten().filter(|view| Some(text_of(view, "folder")) == here);
        all.extend(views.map(|view| {
            json!({"id": view["id"], "kind": "view", "title": view["title"], "state": view["state"], "by": view["by"],
                "folder": view["folder"], "activity": view["note"], "agent": view["plugin"]})
        }));
        let chats = self.marks.children.iter().filter(|(_, child)| !child.closed);
        let chats = chats.filter_map(|(id, child)| Some((id, child, self.sessions.get(id)?)));
        all.extend(chats.filter(|(_, child, _)| child.by == sid).map(|(id, child, session)| {
            json!({"id": id, "kind": "chat", "title": session.title().unwrap_or("New chat"), "agent": session.kind.id,
                    "state": session.state(), "by": child.by, "folder": session.cwd, "activity": session.doing().1})
        }));
        all
    }

    /// Starts an agent beside the one of this chat. It knows what was said here,
    /// and works in the same folder or in a copy of it.
    fn start_beside(&mut self, conn: u64, sid: &str, command: &Value) -> Result<String, &'static str> {
        // Or what already waits for the agent here.
        let waits = string(command, "message").map(str::to_owned);
        let given = match &waits {
            Some(message) => {
                let queue = self.sessions.get(sid).map(|session| &session.queue);
                let prompt = queue.and_then(|queue| queue.iter().find(|prompt| prompt["localId"] == **message));
                prompt.cloned().ok_or("it does not wait any more")?
            }
            None => json!({"text": command["text"], "attachments": command["attachments"]}),
        };
        let text = text_of(&given, "text");
        let has_files = given["attachments"].as_array().is_some_and(|files| !files.is_empty());
        if text.trim().is_empty() && !has_files {
            return Err("say what it is to do");
        }
        if self.marks.depth(sid) >= DEEPEST {
            return Err("agents that were started by agents cannot go on like this; do it yourself");
        }
        let Some(old) = self.sessions.get(sid) else { return Err("no such session") };
        let agent = string(command, "agent").unwrap_or(old.kind.id);
        if !self.programs.contains_key(agent) {
            return Err("that agent is not installed");
        }
        let mut session = Session::new(old.cwd.clone());
        session.kind = translate::kind(agent);
        let model = command.get("model").filter(|m| m["modelId"].is_string()).cloned();
        let same = (agent == old.kind.id).then(|| (old.model.clone(), old.thinking.clone()));
        (session.model, session.thinking) = match (model, same) {
            (Some(model), _) => (model, None),
            (None, Some(same)) => same,
            (None, None) => (self.default_model(agent), None),
        };
        // Never more than the one that starts it: pi has no such limit to pass on.
        let access = string(command, "access").and_then(Access::parse);
        session.access = access.unwrap_or(if old.is_pi() { Access::default() } else { old.access });
        session.wants_copy = command["copy"] == true;
        if command["fresh"] != true && !old.messages.all().is_empty() {
            let place = "in another chat, whose agent goes on with its own work beside you";
            session.carried = Some(retell(old.kind, old.messages.all(), place));
            session.carried_from = Some(old.title().map_or_else(|| "another chat".into(), brief));
        }
        session.name = string(command, "name").filter(|name| !name.trim().is_empty()).map(brief);
        session.loaded = true;
        let id = uuid::Uuid::new_v4().to_string();
        self.sessions.insert(id.clone(), session);
        self.marks.children.insert(id.clone(), Child { by: sid.to_owned(), closed: false });
        let local = string(command, "localId").map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_owned);
        let prompt = json!({"type": "prompt", "sid": id, "text": text, "localId": local,
            "attachments": given["attachments"]});
        if let (Some(message), Some(session)) = (waits, self.sessions.get_mut(sid)) {
            session.queue.retain(|prompt| prompt["localId"] != *message);
            self.queue_changed(sid);
        }
        self.client_prompt(conn, &id, &prompt);
        self.save_marks();
        Ok(id)
    }

    /// Stops what works; puts away what does not.
    fn close_block(&mut self, conn: u64, block: &str) {
        if self.pages.has(block) {
            return self.command(conn, json!({"type": "page_close", "page": block}), false);
        }
        if self.plugins.has(block) {
            return self.command(conn, json!({"type": "view_close", "view": block}), false);
        }
        let Some(session) = self.sessions.get(block) else {
            return self.command(conn, json!({"type": "terminal_close", "terminal": block}), false);
        };
        if session.busy {
            return self.command(conn, json!({"type": "abort", "sid": block}), false);
        }
        if let Some(child) = self.marks.children.get_mut(block) {
            child.closed = true;
            self.save_marks();
        }
    }

    /// The commands about blocks. False if it is none of them.
    pub(super) fn block_command(&mut self, conn: u64, sid: &str, command: &Value) -> bool {
        let (kind, id, block) = (text_of(command, "type"), &command["id"], text_of(command, "block"));
        let error = |message: &str| {
            json!({"type": "error", "cmd": kind, "id": id, "sid": sid,
            "localId": command["localId"], "message": message})
        };
        let is_chat = self.sessions.contains_key(block);
        // A chat has a say only in those it started: another may do more than it.
        let is_foreign = is_chat && self.marks.children.get(block).is_none_or(|child| child.by != sid);
        if is_foreign && matches!(kind, "block_text" | "block_tell" | "block_close") {
            self.send(conn, &error("this chat did not start that one"));
            return true;
        }
        let answer = match kind {
            "start_beside" => match self.start_beside(conn, sid, command) {
                Ok(block) => json!({"type": "started_beside", "id": id, "sid": sid, "block": block}),
                Err(why) => error(why),
            },
            "blocks" => json!({"type": "blocks", "id": id, "blocks": self.blocks(sid, command)}),
            "block_text" if is_chat => {
                let text = self.sessions.get(block).map(Session::last_words);
                json!({"type": "block_text", "id": id, "text": text})
            }
            "block_text" if self.plugins.has(block) => {
                json!({"type": "block_text", "id": id, "text": self.plugins.outline(block)})
            }
            "block_text" => match self.shells.text(block, command["lines"].as_u64().unwrap_or(100) as usize) {
                Some(text) => json!({"type": "block_text", "id": id, "text": text}),
                None => error("there is no such block"),
            },
            "block_tell" if is_chat => {
                let prompt = json!({"type": "prompt", "sid": block, "text": command["text"], "whenDone": true,
                    "localId": uuid::Uuid::new_v4().to_string()});
                self.client_prompt(conn, block, &prompt);
                json!({"type": "told", "id": id})
            }
            "block_tell" => {
                let line = format!("{}\r", text_of(command, "text"));
                match self.shells.write(block, line.as_bytes()) {
                    true => json!({"type": "told", "id": id}),
                    false => error("there is no such block"),
                }
            }
            "block_close" => {
                self.close_block(conn, block);
                json!({"type": "closed", "id": id})
            }
            _ => return false,
        };
        self.send(conn, &answer);
        true
    }
}
