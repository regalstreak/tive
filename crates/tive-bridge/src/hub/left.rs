//! What agents left running in the background gets a terminal, where the user can see that it
//! is there, read what it writes to a file, and end it. See `crate::left`.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{Msg, State};
use crate::left::{self, Left};

/// After a turn, for what is on its way out.
const SETTLE: Duration = Duration::from_millis(1500);
const EVERY: Duration = Duration::from_secs(5);

#[derive(Clone, Serialize, Deserialize)]
struct Shown {
    left: Left,
    terminal: String,
}

#[derive(Default)]
pub(super) struct LeftRunning {
    file: PathBuf,
    /// Kept, as they go on while the bridge does not.
    all: Vec<Shown>,
    is_watching: bool,
}

impl LeftRunning {
    pub(super) fn load(file: PathBuf) -> Self {
        let all = std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { file, all, is_watching: false }
    }

    fn save(&self) {
        let body = serde_json::to_vec(&self.all).unwrap_or_default();
        crate::config::write_private(&self.file, &body).ok();
    }

    pub(super) fn shows(&self, terminal: &str) -> bool {
        self.all.iter().any(|one| one.terminal == terminal)
    }
}

impl State {
    /// A turn is over: looks at what it left behind.
    pub(super) fn look_for_left(&mut self, sid: &str) {
        let Some(session) = self.sessions.get(sid) else { return };
        // One process for many chats has the mark of none.
        if session.kind.is_shared() {
            return;
        }
        let (hub, sid, agent) = (self.hub.clone(), sid.to_owned(), session.kind.program);
        tokio::spawn(async move {
            tokio::time::sleep(SETTLE).await;
            let asked = sid.clone();
            let found = tokio::task::spawn_blocking(move || left::by(&asked, agent)).await.unwrap_or_default();
            if !found.is_empty() {
                hub.send(Msg::LeftRunning { sid, found });
            }
        });
    }

    pub(super) fn left_running(&mut self, sid: &str, found: Vec<Left>) {
        let Some(cwd) = self.sessions.get(sid).map(|session| session.cwd.clone()) else { return };
        for left in found {
            if self.left.all.iter().any(|one| one.left.pid == left.pid) {
                continue;
            }
            let file = left.output.clone().unwrap_or_else(|| {
                let note = self.config.state_dir.join("tasks").join(format!("left-{}.log", left.pid));
                crate::config::private_folder(note.parent().unwrap_or(&note)).ok();
                let says = format!("{}\n\nIt runs in the background, and what it prints goes nowhere.\n", left.command);
                crate::config::write_private(&note, says.as_bytes()).ok();
                note
            });
            let name = left.name();
            match self.shells.follow(&cwd, &file.to_string_lossy(), &name, sid) {
                Ok(terminal) => self.left.all.push(Shown { left, terminal }),
                Err(why) => crate::log!("cannot show what an agent left running: {why}"),
            }
        }
        self.left.save();
        self.terminals_changed();
        self.watch_left();
    }

    pub(super) fn watch_left(&mut self) {
        if !self.left.all.is_empty() && !std::mem::replace(&mut self.left.is_watching, true) {
            self.hub.after(EVERY, Msg::LookAtLeft);
        }
    }

    pub(super) fn look_at_left(&mut self) {
        let (hub, all) = (self.hub.clone(), self.left.all.clone());
        tokio::task::spawn_blocking(move || {
            let gone = all.into_iter().filter(|one| !left::is_there(&one.left)).map(|one| one.terminal);
            hub.send(Msg::LeftEnded(gone.collect()));
        });
    }

    pub(super) fn left_ended(&mut self, gone: &[String]) {
        self.left.is_watching = false;
        self.left.all.retain(|one| !gone.contains(&one.terminal));
        for terminal in gone {
            self.hub.send(Msg::FollowedEnded(terminal.clone(), "completed".into()));
        }
        if !gone.is_empty() {
            self.left.save();
        }
        self.watch_left();
    }

    /// Its terminal is closed, which is how the user ends it.
    pub(super) fn end_left(&mut self, terminal: &str) {
        let Some(at) = self.left.all.iter().position(|one| one.terminal == terminal) else { return };
        let left = self.left.all.remove(at).left;
        self.left.save();
        tokio::task::spawn_blocking(move || left::end(&left));
    }
}
