//! Blocks with nothing to look at: a port that is led through, files on their way.
//! The program that does it says so (`quiet_open`), tells how far it is
//! (`quiet_says`), and its block is there for as long as its connection. Closing
//! the block asks the program to end (`quiet_end`).

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::{State, kinds, string, text_of};

struct Quiet {
    conn: u64,
    kind: &'static str,
    title: String,
    project: String,
    by: Option<String>,
    detail: Option<String>,
    /// Of a hundred.
    progress: Option<u64>,
}

#[derive(Default)]
pub(super) struct Quiets(BTreeMap<String, Quiet>);

impl Quiets {
    pub(super) fn has(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }

    pub(super) fn cards(&self) -> impl Iterator<Item = Value> {
        self.0.iter().map(|(id, one)| {
            json!({"id": id, "kind": one.kind, "title": one.title, "state": "working", "by": one.by,
                "folder": one.project, "activity": one.detail, "progress": one.progress})
        })
    }

    pub(super) fn disconnected(&mut self, conn: u64) {
        self.0.retain(|_, one| one.conn != conn);
    }
}

fn line(command: &Value, key: &str) -> Option<String> {
    let text: String = string(command, key)?.chars().filter(|c| !c.is_control()).take(200).collect();
    Some(text).filter(|text| !text.trim().is_empty())
}

impl State {
    pub(super) fn quiet_command(&mut self, conn: u64, command: &Value) -> bool {
        let sid = text_of(command, "sid").to_owned();
        let mut answer = match text_of(command, "type") {
            "quiet_open" => {
                let kind = kinds::kind(text_of(command, "kind")).filter(|kind| kind.is_quiet);
                let project = self.layout_folder(&sid, command);
                match kind.zip(line(command, "title")).zip(project) {
                    Some(((kind, title), project)) => {
                        let id = uuid::Uuid::new_v4().to_string();
                        let by = Some(sid).filter(|sid| !sid.is_empty());
                        let quiet = Quiet { conn, kind: kind.name, title, project, by, detail: None, progress: None };
                        self.quiets.0.insert(id.clone(), quiet);
                        json!({"type": "quiet_opened", "block": id})
                    }
                    None => json!({"type": "error", "message": "say which kind it is, forward or copy, and its title"}),
                }
            }
            "quiet_says" => {
                let block = text_of(command, "block");
                // Only its own program knows how it goes.
                if let Some(one) = self.quiets.0.get_mut(block).filter(|one| one.conn == conn) {
                    one.detail = line(command, "detail").or(one.detail.take());
                    one.progress = command["progress"].as_u64().map(|part| part.min(100)).or(one.progress);
                }
                return true;
            }
            _ => return false,
        };
        answer["id"] = command["id"].clone();
        self.send(conn, &answer);
        true
    }

    /// Asks its program to end. False if there is no such block.
    pub(super) fn end_quiet(&mut self, block: &str) -> bool {
        let Some(one) = self.quiets.0.remove(block) else { return false };
        self.send(one.conn, &json!({"type": "quiet_end", "block": block}));
        true
    }
}
