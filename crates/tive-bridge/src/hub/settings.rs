//! What the user chose for all devices at once: `settings` tells it, `settings_set` changes it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{State, text_of};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
struct Chosen {
    /// What is said while an agent works reaches it at once, rather than when it is done.
    steers: bool,
}

impl Default for Chosen {
    fn default() -> Self {
        Self { steers: true }
    }
}

pub(super) struct Settings {
    file: PathBuf,
    chosen: Chosen,
}

impl Settings {
    pub(super) fn load(file: PathBuf) -> Self {
        let chosen = std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { file, chosen }
    }

    pub(super) fn wire(&self) -> Value {
        json!({"type": "settings", "steers": self.chosen.steers})
    }
}

impl State {
    pub(super) fn settings_command(&mut self, conn: u64, command: &Value) -> bool {
        match text_of(command, "type") {
            "settings" => self.send(conn, &self.settings.wire()),
            "settings_set" => {
                if let Some(steers) = command["steers"].as_bool() {
                    self.settings.chosen.steers = steers;
                }
                let body = serde_json::to_vec(&self.settings.chosen).unwrap_or_default();
                if let Err(error) = crate::config::write_private(&self.settings.file, &body) {
                    crate::log!("could not save the settings: {error}");
                }
                self.broadcast(&self.settings.wire());
            }
            _ => return false,
        }
        true
    }
}
