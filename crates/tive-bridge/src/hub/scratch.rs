//! Chats without a project. Each works in an empty folder of its own under
//! `~/.tivecode/scratch`, and can be moved into a project later, with what was said.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{Access, Place, Session, State, brief, retell, string, text_of};

/// What an app sends as the folder of a chat that has no project.
pub(super) const NONE: &str = "scratch:";

impl State {
    fn scratch(&self) -> PathBuf {
        self.config.state_dir.with_file_name("scratch")
    }

    /// Whether a folder is of a chat without a project. Tive made it, so it can be trusted.
    pub(super) fn is_scratch(&self, folder: &Path) -> bool {
        let scratch = self.scratch();
        folder.starts_with(&scratch) || crate::config::real(&scratch).is_ok_and(|scratch| folder.starts_with(scratch))
    }

    /// The folder that an app means: that one, or a new empty one.
    pub(super) fn folder_for(&self, wanted: &str) -> Result<PathBuf, String> {
        if wanted != NONE {
            return Ok(PathBuf::from(wanted));
        }
        let day = chrono::Local::now().format("%Y-%m-%d");
        let id = uuid::Uuid::new_v4().simple().to_string();
        let folder = self.scratch().join(format!("{day}-{}", &id[..6]));
        crate::config::private_folder(&self.scratch()).map_err(|error| error.to_string())?;
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        // Agents say where they are by the real path.
        Ok(crate::config::real(&folder).unwrap_or(folder))
    }

    /// `move_chat {sid, cwd}`: goes on in another folder. An agent is bound to the one it began in,
    /// so it begins anew there and is told what happened; the old chat is put away.
    fn move_chat(&mut self, conn: u64, command: &Value) -> Result<(), String> {
        let sid = text_of(command, "sid").to_owned();
        let folder = PathBuf::from(text_of(command, "cwd"));
        if !folder.is_absolute() || !folder.is_dir() {
            return Err(format!("not a directory: {}", folder.display()));
        }
        let old = self.sessions.get(&sid).ok_or("no such session")?;
        if old.busy {
            return Err("wait for the agent to finish, or stop it first".into());
        }
        if !self.is_scratch(&old.cwd) {
            return Err("only a chat without a project can move into one".into());
        }
        let mut session = Session::new(folder);
        session.kind = old.kind;
        (session.model, session.thinking) = (old.model.clone(), old.thinking.clone());
        let mut told = retell(old.kind, old.messages.all(), Place::Other);
        let has_files = std::fs::read_dir(&old.cwd).is_ok_and(|mut files| files.next().is_some());
        if has_files {
            told = format!("{told}\n\nThat was in {}, where the files made then still are.", old.cwd.display());
        }
        session.carried = Some(told);
        session.carried_from = Some(old.title().map_or_else(|| "another chat".into(), brief));
        session.name = old.title().map(brief);
        session.access = old.access(&sid, &self.marks);
        let limit = Some(session.access).filter(|access| session.speaks_pi() && *access != Access::Full);
        session.loaded = true;
        session.viewers.insert(conn);
        self.kill(&sid);
        let new = uuid::Uuid::new_v4().to_string();
        self.sessions.insert(new.clone(), session);
        if let Some(limit) = limit {
            self.limit(&new, limit);
        }
        self.marks.archived.insert(sid);
        self.save_marks();
        self.set_viewing(conn, Some(&new));
        let created = json!({"type": "created", "id": command["id"], "localId": command["localId"], "sid": new});
        self.send(conn, &created);
        let snapshot = self.snapshot(&new, None);
        self.send(conn, &snapshot);
        self.schedule_scan();
        Ok(())
    }

    pub(super) fn scratch_command(&mut self, conn: u64, command: &Value) -> bool {
        if text_of(command, "type") != "move_chat" {
            return false;
        }
        if let Err(why) = self.move_chat(conn, command) {
            self.send(
                conn,
                &json!({"type": "error", "cmd": "move_chat", "id": command["id"], "sid": command["sid"],
                "localId": string(command, "localId"), "message": why}),
            );
        }
        true
    }
}
