//! `costs`: how much memory each block takes with all it started, and a word to the
//! user when one takes more than they want. Nothing is ever ended for it.

use std::collections::{BTreeMap, HashSet};

use serde_json::{Value, json};

use super::{Msg, State, text_of};
use crate::costs::{Cost, said};

#[derive(Default)]
pub(super) struct Costs {
    /// Those the user was told of, until they need less again.
    told: HashSet<String>,
    /// Who asked and waits: connection, id, and the project if not all of them.
    asked: Vec<(u64, Value, Option<String>)>,
    looks: bool,
}

impl State {
    /// `costs {}` and `costs_set {most}`, in gigabytes, or 0 for no limit.
    pub(super) fn costs_command(&mut self, conn: u64, command: &Value) -> bool {
        match text_of(command, "type") {
            "costs" => {
                let sid = text_of(command, "sid").to_owned();
                let project =
                    if command["all"] == true && sid.is_empty() { None } else { self.layout_folder(&sid, command) };
                self.costs.asked.push((conn, command["id"].clone(), project));
                self.look_at_costs();
            }
            "costs_set" => {
                let most = command["most"].as_f64().filter(|most| (0. ..=4096.).contains(most));
                let refused = !text_of(command, "sid").is_empty() || most.is_none();
                let answer = match most.filter(|_| !refused) {
                    Some(most) => {
                        self.settings.set_most_memory(most);
                        self.keep_settings();
                        self.costs.told.clear();
                        json!({"type": "costs_set", "id": command["id"], "most": most})
                    }
                    None => json!({"type": "error", "cmd": "costs_set", "id": command["id"],
                        "message": "only the user sets that, in gigabytes, or 0 for no limit"}),
                };
                self.send(conn, &answer);
            }
            _ => return false,
        }
        true
    }

    /// Now and then, and when someone asks. It takes a while, so not here.
    pub(super) fn look_at_costs(&mut self) {
        if std::mem::replace(&mut self.costs.looks, true) {
            return;
        }
        let (hub, home) = (self.hub.clone(), self.config.state_dir.clone());
        tokio::task::spawn_blocking(move || hub.send(Msg::Costs(crate::costs::all(&home))));
    }

    pub(super) fn costs_known(&mut self, all: BTreeMap<String, Cost>) {
        self.costs.looks = false;
        let most = self.settings.most_memory();
        let limit = (most * 1024. * 1024. * 1024.) as u64;
        let blocks = self.every_block();
        let mut rows = Vec::new();
        for (id, cost) in &all {
            let Some(block) = blocks.iter().find(|block| text_of(block, "id") == id) else { continue };
            let title = text_of(block, "title");
            if limit > 0 && cost.memory > limit {
                if self.costs.told.insert(id.clone()) {
                    let text = format!("“{title}” uses {} of memory", said(cost.memory));
                    self.broadcast(&json!({"type": "block_heavy", "block": id, "title": title, "memory": cost.memory, "text": text}));
                }
            } else if cost.memory < limit / 10 * 9 {
                self.costs.told.remove(id);
            }
            rows.push(json!({"block": id, "kind": block["kind"], "title": title, "folder": block["folder"],
                "memory": cost.memory, "programs": cost.programs}));
        }
        rows.sort_by_key(|row| std::cmp::Reverse(row["memory"].as_u64()));
        for (conn, id, project) in std::mem::take(&mut self.costs.asked) {
            let ours = |row: &&Value| project.as_ref().is_none_or(|project| row["folder"] == **project);
            let rows: Vec<_> = rows.iter().filter(ours).collect();
            self.send(conn, &json!({"type": "costs", "id": id, "blocks": rows, "most": most}));
        }
    }
}
