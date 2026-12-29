//! What comes back after a restart of the computer: `returns` says it beforehand,
//! with the reason, `returns_set` changes it, and `terminal_again` is how a program
//! says how it starts again. What decides is in `crate::returns`.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use super::{Msg, State, text_of};
use crate::returns::{Fate, How, Returns};
use crate::shells::Shells;

/// Every so many heartbeats it is looked which agents run in terminals.
const LOOKS: u64 = 6;

impl State {
    pub(super) fn returns_command(&mut self, conn: u64, command: &Value) -> bool {
        let kind = text_of(command, "type");
        let sid = text_of(command, "sid");
        let mut answer = match kind {
            "returns" => self.returns_wire(),
            "returns_set" if !sid.is_empty() => {
                json!({"type": "error", "cmd": kind, "code": "not_allowed", "message": "only the user decides what starts again"})
            }
            "returns_set" => {
                let returns = Returns::read(command, self.settings.returns());
                self.settings.set_returns(returns);
                self.keep_settings();
                self.returns_wire()
            }
            "terminal_again" => {
                let line = text_of(command, "command").trim();
                let line = (!line.is_empty()).then(|| line.chars().filter(|c| !c.is_control()).take(2000).collect());
                match self.shells.comes_back(text_of(command, "terminal"), line) {
                    true => {
                        self.terminals_changed();
                        json!({"type": "terminal_comes_back", "terminal": command["terminal"]})
                    }
                    false => json!({"type": "error", "cmd": kind, "message": "there is no such terminal"}),
                }
            }
            _ => return false,
        };
        answer["id"] = command["id"].clone();
        self.send(conn, &answer);
        true
    }

    /// What would become of everything if the computer restarted now.
    fn returns_wire(&self) -> Value {
        let returns = self.settings.returns();
        let follows = |id: &str| self.sessions.values().any(|s| s.tasks.values().any(|shown| shown == id));
        let fates = self.shells.fates(returns, follows, |folder: &Path| self.is_trusted(folder));
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        let terminals: Vec<_> = fates
            .into_iter()
            .map(|(id, name, folder, fate)| {
                *counts
                    .entry(match fate {
                        Fate::Shell(_) => "shells",
                        Fate::Types(..) | Fate::Runs(_) => "programs",
                        Fate::Text(_) => "texts",
                        Fate::Gone(_) => "gone",
                    })
                    .or_default() += 1;
                let mut one = fate.wire();
                (one["id"], one["name"], one["folder"]) = (id.into(), name.into(), json!(folder));
                one
            })
            .collect();
        // Chats are all there; one that works now stops in the middle, and says so.
        let chats: Vec<_> = self
            .sessions
            .iter()
            .filter(|(_, session)| session.busy)
            .map(|(sid, session)| json!({"id": sid, "name": session.title().unwrap_or("New chat"), "folder": session.cwd}))
            .collect();
        json!({"type": "returns", "how": returns.how, "agents": returns.agents, "programs": returns.programs,
            "terminals": terminals, "working": chats, "counts": counts})
    }

    /// What held the programs of the terminals has crashed, and they with it. A new one
    /// takes its place, and the terminals come back as after a restart of the computer,
    /// also for whoever looks at them now.
    pub(super) fn holder_lost(&mut self) {
        self.shells.save_output(true);
        self.save_terminals();
        let viewers = self.shells.viewers();
        let mut returns = self.settings.returns().clone();
        // Starting empty is meant for the morning, not for this.
        if returns.how == How::None {
            returns.how = How::Still;
        }
        let state = self.config.state_dir.clone();
        let usual = self.settings.terminals();
        self.shells = Shells::restore(self.link.clone(), &state, &[], usual, &returns, super::trusting(&state));
        for (terminal, conn) in viewers {
            // What they show is of before.
            self.send(
                conn,
                &json!({"type": "terminal_output", "terminal": terminal, "data": "", "reset": true, "old": true}),
            );
            let frames = self.shells.view(&terminal, conn);
            self.send_all(frames);
        }
        self.terminals_changed();
    }

    /// Called with every heartbeat: what terminals said is written down, and now and
    /// then it is looked at who runs in them, so that a crash loses seconds.
    pub(super) fn keep_for_return(&mut self) {
        self.shells.save_output(false);
        // Where shells are and what they run changes without anyone being told.
        self.save_terminals();
        self.beats += 1;
        if self.beats % LOOKS == 0 && !self.shells.ids().is_empty() && self.settings.returns().agents {
            let hub = self.hub.clone();
            tokio::task::spawn_blocking(move || hub.send(Msg::AgentsIn(crate::returns::by_terminal())));
        }
    }
}
