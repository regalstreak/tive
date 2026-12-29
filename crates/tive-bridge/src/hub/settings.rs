//! What the user chose for all devices at once: `settings` tells it, `settings_set` changes it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tive_core::look::Look;

use super::{State, text_of};

/// Which devices tell the user of something.
#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Where {
    #[default]
    All,
    Computers,
    Phones,
    None,
}

impl Where {
    /// Earlier it was only yes or no.
    fn read(value: &Value) -> Option<Self> {
        match (value.as_bool(), value.as_str()) {
            (Some(true), _) | (_, Some("all")) => Some(Self::All),
            (Some(false), _) | (_, Some("none")) => Some(Self::None),
            (_, Some("computers")) => Some(Self::Computers),
            (_, Some("phones")) => Some(Self::Phones),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for Where {
    fn deserialize<D: serde::Deserializer<'de>>(given: D) -> Result<Self, D::Error> {
        Ok(Self::read(&Value::deserialize(given)?).unwrap_or_default())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
struct Chosen {
    /// What is said while an agent works reaches it at once, rather than when it is done.
    steers: bool,
    /// The colors of terminals in the dark and in the light. Without, those of the apps.
    look_dark: Option<Look>,
    look_light: Option<Look>,
    /// Whether devices are told that an agent is done, and that one needs the user.
    tells_done: Where,
    tells_needs: Where,
    /// Nothing is told from the first to the second, in minutes after midnight.
    quiet: Option<[u16; 2]>,
    /// Whether programs in terminals may send notices. Without, the apps ask.
    programs_tell: Option<bool>,
    /// How new terminals start.
    terminals: crate::shells::Usual,
    /// How long what was closed can be brought back, in seconds.
    undo_for: u64,
    /// The user is told of a block that uses more memory, in gigabytes. 0 for never.
    most_memory: f64,
    /// What comes back after a restart of the computer.
    returns: crate::returns::Returns,
    /// Only the device that the user is at makes a noise, and the phones later if that did not help.
    one_device: bool,
}

impl Default for Chosen {
    fn default() -> Self {
        Self {
            steers: true,
            look_dark: None,
            look_light: None,
            tells_done: Where::All,
            tells_needs: Where::All,
            quiet: None,
            programs_tell: None,
            terminals: Default::default(),
            undo_for: 60,
            most_memory: 8.,
            returns: Default::default(),
            one_device: true,
        }
    }
}

pub(super) struct Settings {
    file: PathBuf,
    chosen: Chosen,
}

impl Settings {
    pub(super) fn load(file: PathBuf) -> Self {
        let chosen: Chosen =
            std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        crate::shells::set_undo_time(chosen.undo_for);
        Self { file, chosen }
    }

    pub(super) fn one_device(&self) -> bool {
        self.chosen.one_device
    }

    pub(super) fn wire(&self) -> Value {
        json!({"type": "settings", "steers": self.chosen.steers, "lookDark": self.chosen.look_dark,
            "lookLight": self.chosen.look_light, "tellsDone": self.chosen.tells_done != Where::None,
            "tellsNeeds": self.chosen.tells_needs != Where::None, "doneOn": self.chosen.tells_done,
            "needsOn": self.chosen.tells_needs, "quiet": self.chosen.quiet,
            "programsTell": self.chosen.programs_tell, "terminals": self.chosen.terminals,
            "undoFor": self.chosen.undo_for, "oneDevice": self.chosen.one_device})
    }

    pub(super) fn most_memory(&self) -> f64 {
        self.chosen.most_memory
    }

    pub(super) fn set_most_memory(&mut self, most: f64) {
        self.chosen.most_memory = most;
    }

    pub(super) fn returns(&self) -> &crate::returns::Returns {
        &self.chosen.returns
    }

    pub(super) fn set_returns(&mut self, returns: crate::returns::Returns) {
        self.chosen.returns = returns;
    }

    pub(super) fn terminals(&self) -> crate::shells::Usual {
        self.chosen.terminals.clone()
    }

    pub(super) fn programs_tell(&self) -> Option<bool> {
        self.chosen.programs_tell
    }
}

impl State {
    pub(super) fn keep_settings(&self) {
        let body = serde_json::to_vec(&self.settings.chosen).unwrap_or_default();
        if let Err(error) = crate::config::write_private(&self.settings.file, &body) {
            crate::log!("could not save the settings: {error}");
        }
        self.broadcast(&self.settings.wire());
    }

    /// Wakes the phones, unless the user wants to hear nothing of that now.
    /// Or not yet, if they are told of it where they are.
    pub(super) fn tell_phones(&mut self, needs: bool, notice: &Value) {
        if !self.holds_for_computer(needs, notice) {
            self.wake_phones(needs, notice);
        }
    }

    pub(super) fn wake_phones(&self, needs: bool, notice: &Value) {
        let chosen = &self.settings.chosen;
        let now = chrono::Timelike::num_seconds_from_midnight(&chrono::Local::now()) / 60;
        let on = if needs { chosen.tells_needs } else { chosen.tells_done };
        if matches!(on, Where::All | Where::Phones) && !tive_core::replica::is_quiet(chosen.quiet, now as u16) {
            self.remote.notify(notice);
        }
    }

    pub(super) fn use_look(&mut self, dark: bool, look: Option<Look>) {
        let chosen = &mut self.settings.chosen;
        *(if dark { &mut chosen.look_dark } else { &mut chosen.look_light }) = look;
        self.keep_settings();
    }

    pub(super) fn settings_command(&mut self, conn: u64, command: &Value) -> bool {
        match text_of(command, "type") {
            "settings" => self.send(conn, &self.settings.wire()),
            "settings_set" => {
                if command["terminals"].is_object() {
                    match crate::shells::Usual::read(&command["terminals"], &self.settings.chosen.terminals) {
                        Ok(usual) => {
                            self.shells.set_usual(usual.clone());
                            self.settings.chosen.terminals = usual;
                        }
                        Err(why) => {
                            let why = format!("Not changed: {why}");
                            self.send(conn, &json!({"type": "error", "id": command["id"], "message": why}));
                            return true;
                        }
                    }
                }
                if let Some(steers) = command["steers"].as_bool() {
                    self.settings.chosen.steers = steers;
                }
                let chosen = &mut self.settings.chosen;
                // Older apps only know yes and no, by the first name.
                for (keys, on) in [
                    (["tellsDone", "doneOn"], &mut chosen.tells_done),
                    (["tellsNeeds", "needsOn"], &mut chosen.tells_needs),
                ] {
                    *on = keys.iter().find_map(|key| Where::read(&command[*key])).unwrap_or(*on);
                }
                chosen.one_device = command["oneDevice"].as_bool().unwrap_or(chosen.one_device);
                if let Some(seconds) = command["undoFor"].as_u64() {
                    chosen.undo_for = seconds.clamp(5, 60 * 60);
                    crate::shells::set_undo_time(chosen.undo_for);
                }
                if let Some(quiet) = command.get("quiet") {
                    let times: Option<[u16; 2]> = serde_json::from_value(quiet.clone()).ok().flatten();
                    chosen.quiet = times.filter(|times| times.iter().all(|time| *time < 24 * 60));
                }
                if let Some(tell) = command.get("programsTell") {
                    chosen.programs_tell = tell.as_bool();
                }
                self.keep_settings();
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_yes_or_no_is_read_as_a_place() {
        let read = |raw: &str| serde_json::from_str::<Chosen>(raw).unwrap();
        let old = read(r#"{"tells_done": false, "tells_needs": true, "steers": false}"#);
        assert_eq!((old.tells_done, old.tells_needs, old.steers), (Where::None, Where::All, false));
        let new = read(r#"{"tells_done": "phones", "tells_needs": "later"}"#);
        assert_eq!((new.tells_done, new.tells_needs), (Where::Phones, Where::All));
        assert_eq!(read(&serde_json::to_string(&new).unwrap()), new);
    }
}
