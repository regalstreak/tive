//! The same task given to several agents, each in a copy of the project of its
//! own. The user keeps the best: that one is merged into the project, and the
//! copies go. What the others did stays, each on its branch.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{Msg, State, string, text_of};
use crate::git::Repo;

/// More than this at once is slow for all of them.
const MOST: usize = 6;

/// What came of keeping one: the branch it went into, and copies that are gone.
pub struct Kept {
    pub conn: u64,
    pub id: Value,
    pub sid: String,
    pub into: Result<String, String>,
    /// Chat, copy, and whether only its branch is left.
    pub gone: Vec<(String, PathBuf)>,
}

/// A name for the commit: the task, on one short line.
fn subject(task: &str) -> String {
    let line = task.lines().find(|line| !line.trim().is_empty()).unwrap_or("What an agent did").trim();
    let short: String = line.chars().take(68).collect();
    if short.len() < line.len() { format!("{}…", short.trim_end()) } else { short }
}

/// Writes down what is not committed yet, so that nothing is lost with the copy.
fn commit_rest(copy: &Path, task: &str) -> Result<(), String> {
    let repo = Repo::find(copy).ok_or("the copy is gone")?;
    if repo.is_clean()? { Ok(()) } else { repo.commit(&subject(task), &[]).map(drop) }
}

impl State {
    /// `compare {sid, text, attachments?, agents: [{agent, model?, wants?, thinking?}]}`
    fn compare(&mut self, conn: u64, sid: &str, command: &Value) -> Result<Vec<String>, String> {
        let agents = command["agents"].as_array().cloned().unwrap_or_default();
        if agents.len() < 2 || agents.len() > MOST {
            return Err(format!("choose from 2 to {MOST} agents"));
        }
        let folder = self.sessions.get(sid).map(|session| session.cwd.clone()).ok_or("no such session")?;
        let repo = Repo::find(&folder).ok_or("this needs a git repository, as each agent works in a copy")?;
        if !repo.has_commits() {
            return Err("commit something first: each agent starts from the last commit".into());
        }
        let group = uuid::Uuid::new_v4().to_string();
        let mut started = Vec::new();
        for agent in &agents {
            let mut one = json!({"text": command["text"], "attachments": command["attachments"], "copy": true});
            for key in ["agent", "model", "wants", "thinking"] {
                one[key] = agent[key].clone();
            }
            match self.start_beside(conn, sid, &one) {
                Ok(child) => {
                    if let Some(known) = self.marks.children.get_mut(&child) {
                        known.group = Some(group.clone());
                    }
                    started.push(child);
                }
                // The others go on without it.
                Err(why) => self.toast(sid, &format!("{}: {why}", text_of(agent, "agent"))),
            }
        }
        self.save_marks();
        if started.is_empty() { Err("none of them could start".into()) } else { Ok(started) }
    }

    /// One of them got no copy to work in, so it does nothing at all.
    pub(super) fn not_compared(&mut self, sid: &str, why: &str) {
        self.kill(sid);
        let parent = self.marks.children.get_mut(sid).map(|child| {
            child.closed = true;
            child.by.clone()
        });
        self.marks.archived.insert(sid.to_owned());
        self.save_marks();
        let name = self.sessions.get(sid).map_or("An agent", |session| session.kind.name);
        crate::log!("{name} got no copy to work in: {why}");
        if let Some(parent) = parent {
            self.toast(&parent, &format!("{name} did not start, as it got no copy of the project: {why}"));
        }
    }

    /// `compare_keep {sid, block}`: the work of that one goes into the project.
    fn keep(&mut self, conn: u64, sid: &str, command: &Value) -> Result<(), String> {
        let block = text_of(command, "block").to_owned();
        let child = self.marks.children.get(&block).filter(|child| child.by == sid);
        let group = child.ok_or("this chat did not start that one")?.group.clone();
        let in_group = |one: &super::blocks::Child| group.is_some() && one.group == group && one.by == sid;
        let mut others: Vec<_> = self.marks.children.iter().filter(|(_, one)| in_group(one)).collect();
        others.retain(|(id, _)| **id != block);
        let others: Vec<String> = others.into_iter().map(|(id, _)| id.clone()).collect();
        let copy = |id: &String| {
            let session = self.sessions.get(id)?;
            let tree = self.worktrees.get(&session.cwd)?.clone();
            Some((id.clone(), session.cwd.clone(), tree, session.title().unwrap_or_default().to_owned()))
        };
        let kept = copy(&block).ok_or("it does not work in a copy")?;
        if self.sessions.get(&block).is_some_and(|session| session.busy) {
            return Err("it is still at work".into());
        }
        let others: Vec<_> = others.iter().filter_map(copy).collect();
        for id in others.iter().map(|(id, ..)| id).chain([&block]) {
            self.kill(id);
        }
        let (hub, id, sid) = (self.hub.clone(), command["id"].clone(), sid.to_owned());
        tokio::task::spawn_blocking(move || {
            let (chat, folder, tree, title) = kept;
            let merged = commit_rest(&folder, &title).and_then(|()| {
                let project = Repo::find(&tree.project).ok_or("the project is gone")?;
                project.merge(&tree.branch)
            });
            let mut gone = Vec::new();
            if merged.is_ok() {
                gone.push((chat, folder));
                // Their folders go, their branches stay.
                let shelved = others.into_iter().filter(|(_, folder, _, title)| commit_rest(folder, title).is_ok());
                gone.extend(shelved.map(|(chat, folder, ..)| (chat, folder)));
            }
            hub.send(Msg::Kept(Box::new(Kept { conn, id, sid, into: merged, gone })));
        });
        Ok(())
    }

    pub(super) fn kept(&mut self, kept: Kept) {
        let Kept { conn, id, sid, into, gone } = kept;
        let into = match into {
            Ok(into) => into,
            Err(why) => {
                let frame = json!({"type": "error", "cmd": "compare_keep", "id": id, "sid": sid,
                    "message": format!("Could not merge it: {why}")});
                return self.send(conn, &frame);
            }
        };
        let mut branches = Vec::new();
        for (at, (chat, folder)) in gone.iter().enumerate() {
            let branch = self.worktrees.get(folder).map(|tree| tree.branch.clone());
            let removed = if at == 0 { self.worktrees.remove(folder) } else { self.worktrees.shelve(folder) };
            if let Err(why) = removed {
                crate::log!("kept the copy {}: {why}", folder.display());
                continue;
            }
            if at > 0 {
                branches.extend(branch);
            }
            self.marks.archived.insert(chat.clone());
            if let Some(child) = self.marks.children.get_mut(chat) {
                child.closed = true;
            }
        }
        self.save_marks();
        self.count_changes(&sid);
        let rest =
            if branches.is_empty() { String::new() } else { format!(". The others are on {}", branches.join(", ")) };
        self.toast(&sid, &format!("Merged into {into}{rest}"));
        self.send(conn, &json!({"type": "compare_kept", "id": id, "sid": sid, "into": into, "branches": branches}));
    }

    pub(super) fn compare_command(&mut self, conn: u64, command: &Value) -> bool {
        let (kind, sid) = (text_of(command, "type"), text_of(command, "sid").to_owned());
        let answer = match kind {
            "compare" => self
                .compare(conn, &sid, command)
                .map(|blocks| Some(json!({"type": "compared", "id": command["id"], "sid": sid, "blocks": blocks}))),
            "compare_keep" => self.keep(conn, &sid, command).map(|()| None),
            _ => return false,
        };
        match answer {
            Ok(frame) => frame.iter().for_each(|frame| self.send(conn, frame)),
            Err(why) => {
                let local = string(command, "localId");
                self.send(
                    conn,
                    &json!({"type": "error", "cmd": kind, "id": command["id"], "sid": sid,
                    "localId": local, "message": why}),
                );
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::subject;

    #[test]
    fn a_commit_is_named_after_the_task() {
        assert_eq!(subject("\n  Fix the login \nand more"), "Fix the login");
        assert!(subject(&"long ".repeat(40)).chars().count() < 72);
    }
}
