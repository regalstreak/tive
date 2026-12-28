//! Tabs that were saved to be used again, such as a server, its logs and its
//! tests: where the blocks are, and what their terminals run. They are for all
//! projects. Using one opens it as a new tab and starts its commands there.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tive_core::layout::Tab;

use super::{State, string, text_of};

/// A terminal of a saved tab. Without a command it is a shell.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Run {
    command: Option<String>,
    name: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Saved {
    /// Its terminals are called `terminal:1` and so on.
    tab: Tab,
    runs: BTreeMap<String, Run>,
}

#[derive(Default)]
pub(super) struct SavedTabs {
    file: PathBuf,
    all: BTreeMap<String, Saved>,
}

impl SavedTabs {
    pub(super) fn load(file: PathBuf) -> Self {
        let all = std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { file, all }
    }

    fn save(&self) {
        let body = serde_json::to_vec(&self.all).unwrap_or_default();
        if let Err(error) = crate::config::write_private(&self.file, &body) {
            crate::log!("could not save the layouts to use again: {error}");
        }
    }

    pub(super) fn wire(&self) -> Value {
        let all = self.all.iter().map(|(name, saved)| {
            let runs: Vec<_> = saved.runs.values().filter_map(|run| run.command.clone()).collect();
            json!({"name": name, "blocks": saved.tab.blocks().len(), "runs": runs})
        });
        json!({"type": "saved_tabs", "tabs": all.collect::<Vec<_>>()})
    }

    /// The programs that using this one starts, a line each.
    pub(super) fn starts(&self, name: &str) -> String {
        let runs = self.all.get(name.trim()).into_iter().flat_map(|saved| saved.runs.values());
        runs.filter_map(|run| run.command.clone()).collect::<Vec<_>>().join("\n")
    }
}

impl State {
    /// `saved_tabs`, `tab_save {name}` (the tab in front), `tab_use {name}` and `tab_forget {name}`.
    pub(super) fn saved_command(&mut self, conn: u64, command: &Value) -> bool {
        let kind = text_of(command, "type").to_owned();
        if !matches!(&*kind, "saved_tabs" | "tab_save" | "tab_use" | "tab_forget") {
            return false;
        }
        let name = text_of(command, "name").trim().chars().take(60).collect::<String>();
        let sid = text_of(command, "sid").to_owned();
        let done = match &*kind {
            "tab_save" => self.save_tab(&sid, command, &name),
            "tab_use" => self.use_tab(&sid, command, &name),
            "tab_forget" => {
                self.saved_tabs.all.remove(&name).map(drop).ok_or_else(|| "nothing is saved by that name".into())
            }
            _ => Ok(()),
        };
        if let Err(why) = done {
            let error: String = why;
            self.send(conn, &json!({"type": "error", "cmd": kind, "id": command["id"], "message": error}));
            return true;
        }
        if matches!(&*kind, "tab_save" | "tab_forget") {
            self.saved_tabs.save();
            self.broadcast(&self.saved_tabs.wire());
        }
        let mut frame = self.saved_tabs.wire();
        frame["id"] = command["id"].clone();
        self.send(conn, &frame);
        true
    }

    fn save_tab(&mut self, sid: &str, command: &Value, name: &str) -> Result<(), String> {
        if name.is_empty() {
            return Err("say what it is to be called".into());
        }
        let folder = self.layout_folder(sid, command).ok_or("no such project")?;
        let kept = self.layouts.get(&folder);
        let mut tab = kept.layout.tab().clone();
        let shells = self.shells.wire()["terminals"].take();
        let mut runs = BTreeMap::new();
        for block in tab.blocks() {
            if let Some(id) = block.strip_prefix("terminal:") {
                let shell = shells.as_array().into_iter().flatten().find(|shell| shell["id"] == *id);
                let slot = format!("terminal:{}", runs.len() + 1);
                let run = Run {
                    command: shell.and_then(|shell| string(&shell["job"], "command")).map(str::to_owned),
                    name: shell.and_then(|shell| string(shell, "name")).map(str::to_owned),
                };
                tab.rename_block(&block, &slot);
                runs.insert(slot, run);
            } else if block.contains(':') && block != "chat:0" {
                // Pages and views of plugins are of the project they were opened in.
                tab.remove_block(&block);
            }
        }
        if tab.is_empty() {
            return Err("there is nothing in this tab that could be used elsewhere".into());
        }
        tab.name = name.to_owned();
        self.saved_tabs.all.insert(name.to_owned(), Saved { tab, runs });
        Ok(())
    }

    fn use_tab(&mut self, sid: &str, command: &Value, name: &str) -> Result<(), String> {
        let saved = self.saved_tabs.all.get(name).cloned().ok_or("nothing is saved by that name")?;
        let folder = PathBuf::from(self.layout_folder(sid, command).ok_or("no such project")?);
        let mut tab = saved.tab;
        let mut problem = None;
        for (slot, run) in &saved.runs {
            let mut start = json!({"run": run.command});
            if let Some(name) = &run.name {
                start["name"] = name.as_str().into();
            }
            match self.shells.start(&folder, &start, "") {
                Ok(id) => tab.rename_block(slot, &format!("terminal:{id}")),
                Err(why) => {
                    problem = Some(why.to_string());
                    tab.remove_block(slot);
                }
            }
        }
        self.terminals_changed();
        let folder = folder.to_string_lossy().into_owned();
        let kept = self.layouts.get(&folder);
        let mut layout = kept.layout;
        layout.add_whole_tab(tab);
        let kept = self.layouts.set(&folder, kept.rev, layout);
        self.broadcast(&super::layouts::Layouts::frame(&folder, &kept));
        problem.map_or(Ok(()), |why| Err(format!("not all of it could start: {why}")))
    }
}
