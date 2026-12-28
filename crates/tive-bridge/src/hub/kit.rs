//! `kit` tells which MCP servers and skills the agents have, `kit_set {name, at?, agents[]}`
//! gives a server to exactly these. The files are looked after in `crate::kit`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Msg, State, string, text_of};

impl State {
    pub(super) fn kit_command(&mut self, conn: u64, command: &Value) -> bool {
        let kind = text_of(command, "type").to_owned();
        if !matches!(&*kind, "kit" | "kit_set") {
            return false;
        }
        let Some(home) = std::env::var_os("TIVE_KIT_HOME").map(PathBuf::from).or_else(std::env::home_dir) else {
            return true;
        };
        let programs: BTreeMap<_, _> =
            self.programs.iter().map(|(id, path)| ((*id).to_owned(), path.clone())).collect();
        let (hub, command) = (self.hub.clone(), command.clone());
        tokio::task::spawn_blocking(move || {
            let mut failed = None;
            if kind == "kit_set" {
                let agents = command["agents"].as_array().into_iter().flatten().filter_map(Value::as_str);
                let agents: Vec<_> = agents.map(str::to_owned).collect();
                match crate::kit::set(&home, &programs, text_of(&command, "name"), string(&command, "at"), &agents) {
                    Ok(some) => failed = Some(some).filter(|some| !some.is_empty()),
                    Err(why) => {
                        let frame = json!({"type": "error", "cmd": kind, "id": command["id"], "message": why});
                        return hub.send(Msg::Reply { conn, frame });
                    }
                }
            }
            let agents: Vec<_> = programs.keys().map(String::as_str).collect();
            let mut frame = crate::kit::wire(&home, &agents);
            frame["id"] = command["id"].clone();
            frame["failed"] = json!(failed);
            hub.send(Msg::Reply { conn, frame });
        });
        true
    }
}
