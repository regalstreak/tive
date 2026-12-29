//! `kit` tells which MCP servers and skills the agents have, `kit_set {name, at?, agents[]}`
//! gives a server to exactly these, and `skill_set {name, agents[]}` a skill. `setup {agents[]?, on?}`
//! tells agents of `tive` that were not started here. The files are looked after in `crate::kit`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Msg, State, string, text_of};

impl State {
    pub(super) fn kit_command(&mut self, conn: u64, command: &Value) -> bool {
        let kind = text_of(command, "type").to_owned();
        if !matches!(&*kind, "kit" | "kit_set" | "skill_set" | "setup") {
            return false;
        }
        let Some(home) = std::env::var_os("TIVE_KIT_HOME").map(PathBuf::from).or_else(std::env::home_dir) else {
            return true;
        };
        let programs: BTreeMap<_, _> =
            self.programs.iter().map(|(id, path)| ((*id).to_owned(), path.clone())).collect();
        // Agents run `tive` without being asked, and this is about what the user has them do.
        if kind == "setup" && command["on"].is_boolean() && !text_of(command, "sid").is_empty() {
            let why = "only the user does this, in a terminal of their own";
            self.send(
                conn,
                &json!({"type": "error", "cmd": kind, "id": command["id"], "code": "not_allowed", "message": why}),
            );
            return true;
        }
        let state = self.config.state_dir.clone();
        let (hub, command) = (self.hub.clone(), command.clone());
        tokio::task::spawn_blocking(move || {
            let mut failed = None;
            let named = command["agents"].as_array().into_iter().flatten().filter_map(Value::as_str);
            let named: Vec<_> = named.map(str::to_owned).collect();
            let installed: Vec<_> = programs.keys().cloned().collect();
            let refuse = |why: String| {
                let frame = json!({"type": "error", "cmd": kind, "id": command["id"], "message": why});
                hub.send(Msg::Reply { conn, frame });
            };
            if kind == "setup" {
                let text = crate::cli::skill(&state);
                let agents = if named.is_empty() {
                    let all = crate::kit::setup(&home, &installed, &state, &text);
                    all.iter().map(|one| text_of(one, "agent").to_owned()).collect()
                } else {
                    named
                };
                if let Some(on) = command["on"].as_bool()
                    && let Err(why) = crate::kit::set_up(&home, &state, &text, &agents, on)
                {
                    return refuse(why);
                }
                let program = crate::cli::folder(&state).join("tive");
                // Those are for shells as on a Mac and on Linux.
                let hooks = command["on"].as_bool().filter(|on| (!on || command["hooks"] == true) && !cfg!(windows));
                for agent in agents.iter().filter(|agent| crate::kit::can_have_hooks(agent)) {
                    if let Some(on) = hooks
                        && let Err(why) = crate::kit::set_hooks(&home, agent, &program, on)
                    {
                        return refuse(format!("{agent}: {why}"));
                    }
                }
                let mut agents = crate::kit::setup(&home, &installed, &state, &text);
                for one in &mut agents {
                    one["hooks"] =
                        one["agent"].as_str().is_some_and(|agent| crate::kit::has_hooks(&home, agent)).into();
                }
                let frame = json!({"type": "setup", "id": command["id"], "agents": agents});
                return hub.send(Msg::Reply { conn, frame });
            }
            if kind == "skill_set"
                && let Err(why) = crate::kit::set_skill(&home, &installed, text_of(&command, "name"), &named)
            {
                return refuse(why);
            }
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
