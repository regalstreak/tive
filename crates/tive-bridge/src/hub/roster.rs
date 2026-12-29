//! `agents`: every agent that needs the user, works, or is done and was not read, for
//! `tive agents`. An agent sees those of its own project, a person all of them.

use serde_json::{Value, json};
use tive_core::replica::{SessionRow, roster};

use super::{State, text_of};

impl State {
    pub(super) fn roster_command(&mut self, conn: u64, command: &Value) -> bool {
        if text_of(command, "type") != "agents" {
            return false;
        }
        let sid = text_of(command, "sid").to_owned();
        let only = if sid.is_empty() { None } else { self.project_of(&sid, command) };
        let list = self.session_list();
        let rows: Vec<SessionRow> = serde_json::from_value(list["sessions"].clone()).unwrap_or_default();
        // A copy of a project belongs to it.
        let home = |folder: &std::path::Path| {
            self.worktrees.get(folder).map_or_else(|| folder.to_owned(), |tree| tree.project.clone())
        };
        let only = only.map(|folder| home(&folder));
        let rows: Vec<_> = rows
            .into_iter()
            .filter(|row| {
                let folder = row.cwd.as_ref().map(|cwd| home(cwd.as_ref()));
                only.is_none() || folder == only
            })
            .collect();
        let states = ["waiting", "working", "done", "later"];
        let agents = roster(&rows).into_iter().zip(states).flat_map(|(rows, state)| {
            rows.into_iter().map(move |row| {
                let says = if row.busy || row.blocked { &row.activity } else { &row.outcome };
                json!({"id": row.sid, "state": if row.failed && state == "waiting" { "failed" } else { state },
                    "agent": row.agent, "title": row.title(), "folder": row.project.as_ref().or(row.cwd.as_ref()),
                    "says": says, "by": row.by, "since": if row.busy { json!(row.since) } else { json!(row.mtime) }})
            })
        });
        let frame = json!({"type": "agents", "id": command["id"], "agents": agents.collect::<Vec<_>>()});
        self.send(conn, &frame);
        true
    }
}
