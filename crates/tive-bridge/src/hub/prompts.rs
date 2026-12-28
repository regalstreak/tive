//! Prompts that are used again and again, kept for all devices. One may have
//! blanks, `{{like this}}`, which an app asks for when it is used.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{State, text_of};

const MOST: usize = 200;
const LONGEST: usize = 20_000;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
struct Prompt {
    id: String,
    name: String,
    text: String,
}

pub(super) struct Prompts {
    file: PathBuf,
    all: Vec<Prompt>,
}

impl Prompts {
    pub(super) fn load(file: PathBuf) -> Self {
        let all = std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { file, all }
    }

    pub(super) fn wire(&self) -> Value {
        json!({"type": "prompts", "prompts": self.all})
    }

    /// A new one, or another text for one there is. Without a name, it is called by its first words.
    fn set(&mut self, given: &Value) -> Result<(), &'static str> {
        let text = text_of(given, "text").trim();
        if text.is_empty() || text.len() > LONGEST {
            return Err(if text.is_empty() { "a prompt needs some text" } else { "that is too long for a prompt" });
        }
        let first = text.lines().next().unwrap_or_default();
        let name = Some(text_of(given, "name").trim()).filter(|name| !name.is_empty()).unwrap_or(first);
        let name = name.chars().take(60).collect();
        let is_full = self.all.len() >= MOST;
        match self.all.iter_mut().find(|one| one.id == text_of(given, "id")) {
            Some(one) => (one.name, one.text) = (name, text.to_owned()),
            None if is_full => return Err("there are too many saved prompts; remove some first"),
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                self.all.insert(0, Prompt { id, name, text: text.to_owned() });
            }
        }
        Ok(())
    }

    fn save(&self) {
        let body = serde_json::to_vec(&self.all).unwrap_or_default();
        if let Err(error) = crate::config::write_private(&self.file, &body) {
            crate::log!("could not save the prompts: {error}");
        }
    }
}

impl State {
    /// `prompt_save {prompt}` and `prompt_remove {prompt: id}`; all devices are told what there is then.
    pub(super) fn prompt_command(&mut self, conn: u64, command: &Value) -> bool {
        match text_of(command, "type") {
            "prompts" => {
                self.send(conn, &self.prompts.wire());
                return true;
            }
            "prompt_save" => {
                if let Err(why) = self.prompts.set(&command["prompt"]) {
                    let failed = json!({"type": "error", "cmd": "prompt_save", "id": command["id"], "message": why});
                    self.send(conn, &failed);
                    return true;
                }
            }
            "prompt_remove" => self.prompts.all.retain(|one| one.id != text_of(command, "prompt")),
            _ => return false,
        }
        self.prompts.save();
        self.broadcast(&self.prompts.wire());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompts_are_kept_changed_and_named_by_their_first_words() {
        let file = std::env::temp_dir().join(format!("tive-prompts-{}.json", uuid::Uuid::new_v4()));
        let mut prompts = Prompts::load(file.clone());
        prompts.set(&json!({"text": "Review {{what}}\nin detail"})).unwrap();
        assert_eq!(prompts.all[0].name, "Review {{what}}");
        let id = prompts.all[0].id.clone();
        prompts.set(&json!({"id": id, "name": "Review", "text": "Look at {{what}}"})).unwrap();
        prompts.save();
        let back = Prompts::load(file.clone());
        assert_eq!(back.all, [Prompt { id, name: "Review".into(), text: "Look at {{what}}".into() }]);
        assert!(prompts.set(&json!({"text": " "})).is_err());
        std::fs::remove_file(file).unwrap();
    }
}
