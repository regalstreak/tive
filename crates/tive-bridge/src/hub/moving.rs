//! A chat that goes on on another computer, with its files. `tive move` carries it:
//! `chat_give` packs it here, `chat_take` unpacks it there. An agent is bound to where
//! it began, so it begins anew there and is told what was said, as when a chat
//! changes its agent; the messages come along as they are.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tive_proto::ChatMessage;

use super::{Msg, Place, Session, State, brief, retell, string, text_of};
use crate::git::{About, Repo};
use crate::worktrees::{self, Worktree};

/// What came of the files, on the way back to the hub.
pub struct Taken {
    conn: u64,
    command: Value,
    folder: Result<(PathBuf, Option<Worktree>), String>,
}

/// Unpacks the files. What is there already is not touched.
fn settle(
    folder: &Path,
    inside: &Path,
    bundle: &Path,
    about: &About,
    copies: &Path,
) -> Result<(PathBuf, Option<Worktree>), String> {
    let is_empty = std::fs::read_dir(folder).map_or(true, |mut files| files.next().is_none());
    if is_empty {
        Repo::from_bundle(bundle, folder, about)?;
        let folder = crate::config::real(folder).map_err(|error| error.to_string())?;
        let inner = folder.join(inside);
        return Ok((if inner.is_dir() { inner } else { folder }, None));
    }
    let repo = Repo::find(folder).filter(|repo| crate::config::real(folder).is_ok_and(|folder| repo.root() == folder));
    let repo = repo.ok_or_else(|| format!("{} is there, and is no git project", folder.display()))?;
    repo.takes(bundle)?;
    let (copy, worktree) = worktrees::create(copies, folder)?;
    Repo::find(&copy).ok_or("the copy is gone")?.settle()?;
    let inner = copy.join(inside);
    Ok((if inner.is_dir() { inner } else { copy }, Some(worktree)))
}

impl State {
    pub(super) fn moving_command(&mut self, conn: u64, command: &Value) -> bool {
        let done = match text_of(command, "type") {
            "chat_give" => self.chat_give(conn, command),
            "chat_take" => self.chat_take(conn, command),
            _ => return false,
        };
        if let Err(why) = done {
            let kind = &command["type"];
            self.send(conn, &json!({"type": "error", "cmd": kind, "id": command["id"], "message": why}));
        }
        true
    }

    /// Where files wait on their way in or out.
    fn on_the_way(&self) -> Result<PathBuf, String> {
        let folder = self.config.state_dir.join("moving");
        crate::config::private_folder(&folder).map_err(|error| error.to_string())?;
        Ok(folder.join(format!("{}.bundle", uuid::Uuid::new_v4().simple())))
    }

    /// `chat_give {chat}`: the chat, and where its files are packed, if git knows them.
    fn chat_give(&mut self, conn: u64, command: &Value) -> Result<(), String> {
        // It arrived, or never will.
        if let Some(done) = string(command, "done").map(Path::new) {
            if done.parent() == Some(&*self.config.state_dir.join("moving")) {
                std::fs::remove_file(done).ok();
            }
            self.send(conn, &json!({"type": "chat_given", "id": command["id"]}));
            return Ok(());
        }
        let sid = text_of(command, "chat").to_owned();
        let bundle = self.on_the_way()?;
        let session = self.sessions.get(&sid).filter(|session| session.loaded).ok_or("open the chat first")?;
        if session.busy {
            return Err("wait for the agent to finish, or stop it first".into());
        }
        if session.terminal.is_some() {
            return Err("this chat runs in a terminal; end it there first".into());
        }
        // Rather none of its files than some that nobody expects.
        let is_scratch = self.is_scratch(&session.cwd);
        let mut frame = json!({"type": "chat_given", "id": command["id"], "room": bundle, "chat": {
            "agent": session.kind.id, "name": session.title().map(brief), "model": session.model,
            "thinking": session.thinking, "access": session.access(&sid, &self.marks).name(),
            "messages": session.messages.all(),
        }});
        let (hub, cwd) = (self.hub.clone(), session.cwd.clone());
        tokio::task::spawn_blocking(move || {
            let packed = match Repo::find(&cwd) {
                Some(repo) if !is_scratch => repo.bundle(&bundle).map(|about| {
                    let inside = crate::config::real(&cwd).ok();
                    let inside = inside.and_then(|cwd| Some(cwd.strip_prefix(repo.root()).ok()?.to_owned()));
                    frame["files"] = json!({"root": repo.root(), "inside": inside, "branch": about.branch,
                        "origin": about.origin});
                }),
                _ => {
                    frame["cwd"] = json!(cwd);
                    Ok(())
                }
            };
            if let Err(why) = packed {
                frame = json!({"type": "error", "cmd": "chat_give", "id": frame["id"], "message": why});
            }
            hub.send(Msg::Reply { conn, frame });
        });
        Ok(())
    }

    /// `chat_take {chat, folder, room, files?}`: a chat that came, and its files if git packed
    /// them. Without `chat`, only says where the files may be put.
    fn chat_take(&mut self, conn: u64, command: &Value) -> Result<(), String> {
        if command["chat"].is_null() {
            let room = self.on_the_way()?;
            self.send(conn, &json!({"type": "chat_room", "id": command["id"], "room": room}));
            return Ok(());
        }
        self.known_kind(&command["chat"])?;
        let folder = PathBuf::from(text_of(command, "folder"));
        if !folder.is_absolute() {
            return Err("the folder has to be a whole path".into());
        }
        let (hub, command, copies) = (self.hub.clone(), command.clone(), self.worktrees.folder().to_owned());
        let ours = self.config.state_dir.join("moving");
        tokio::task::spawn_blocking(move || {
            let files = &command["files"];
            let folder = if files.is_object() {
                // Only what was put there for this.
                let bundle = PathBuf::from(text_of(&command, "room"));
                let about = About {
                    branch: string(files, "branch").map(str::to_owned),
                    origin: string(files, "origin").map(str::to_owned),
                };
                let inside = Path::new(text_of(files, "inside"));
                let is_plain = inside.components().all(|part| matches!(part, std::path::Component::Normal(_)));
                match bundle.parent() == Some(&*ours) && is_plain {
                    true => {
                        let settled = settle(&folder, inside, &bundle, &about, &copies);
                        std::fs::remove_file(&bundle).ok();
                        settled
                    }
                    false => Err("those are not the files that came".into()),
                }
            } else {
                let made = std::fs::create_dir_all(&folder).and_then(|()| crate::config::real(&folder));
                made.map(|folder| (folder, None)).map_err(|error| error.to_string())
            };
            hub.send(Msg::MovedHere(Box::new(Taken { conn, command, folder })));
        });
        Ok(())
    }

    fn known_kind(&self, chat: &Value) -> Result<&'static super::Kind, String> {
        let agent = text_of(chat, "agent");
        let kind = super::kinds().into_iter().find(|kind| kind.id == agent);
        let kind = kind.filter(|kind| self.programs.contains_key(kind.id));
        kind.ok_or_else(|| format!("{agent} is not installed there; install it, or go on with another agent first"))
    }

    pub(super) fn moved_here(&mut self, taken: Taken) {
        let Taken { conn, command, folder } = taken;
        let made = folder.and_then(|(folder, worktree)| self.settle_chat(&command, folder, worktree));
        let frame = match made {
            Ok((sid, folder, branch)) => {
                json!({"type": "chat_taken", "id": command["id"], "sid": sid, "folder": folder, "branch": branch})
            }
            Err(why) => json!({"type": "error", "cmd": "chat_take", "id": command["id"], "message": why}),
        };
        self.send(conn, &frame);
        self.schedule_scan();
    }

    fn settle_chat(
        &mut self,
        command: &Value,
        folder: PathBuf,
        worktree: Option<Worktree>,
    ) -> Result<(String, PathBuf, Option<String>), String> {
        let chat = &command["chat"];
        let kind = self.known_kind(chat)?;
        let messages: Vec<ChatMessage> =
            serde_json::from_value(chat["messages"].clone()).map_err(|error| error.to_string())?;
        let branch = worktree.as_ref().map(|worktree| worktree.branch.clone());
        if let Some(worktree) = worktree {
            self.worktrees.add(folder.clone(), worktree)?;
        }
        let sid = uuid::Uuid::new_v4().to_string();
        let mut session = Session::new(folder.clone());
        (session.kind, session.moved, session.loaded) = (kind, true, true);
        (session.model, session.thinking) = (chat["model"].clone(), string(chat, "thinking").map(str::to_owned));
        session.name = string(chat, "name").map(str::to_owned);
        session.access = super::Access::parse(text_of(chat, "access")).unwrap_or_default();
        let told = retell(kind, &messages, Place::Taken);
        session.carried = Some(format!(
            "{told}\n\nIt was moved here from another computer. The project is now in {}; paths that were said before \
             are of the other one, and what git ignores, such as builds and .env files, did not come along.",
            folder.display()
        ));
        session.messages.replace(messages);
        let limit = Some(session.access).filter(|access| session.speaks_pi() && *access != super::Access::Full);
        self.sessions.insert(sid.clone(), session);
        if let Some(limit) = limit {
            self.limit(&sid, limit);
        }
        self.save_chat(&sid);
        Ok((sid, folder, branch))
    }
}
