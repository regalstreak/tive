//! What programs in terminals have to say to the user: how they stand, and
//! notices. Apps show both. A notice only becomes one of the system once the
//! user has allowed that, as anything that is printed can ask for it.

use serde_json::{Value, json};

use super::{State, text_of};
use crate::says::{Says, Stand, shown};
use crate::shells::Notice;

impl State {
    pub(super) fn tell_notices(&mut self) {
        for Notice { terminal, title, text } in self.shells.take_notices() {
            let Some((name, folder)) = self.shells.name_of(&terminal) else { continue };
            // Without an answer of the user yet, apps show it themselves and ask.
            let allowed = self.settings.programs_tell();
            if allowed != Some(false) {
                self.broadcast(&json!({"type": "terminal_notice", "terminal": terminal, "name": name,
                    "folder": folder, "title": title, "text": text, "allowed": allowed}));
            }
        }
    }

    /// `terminal_says` and `terminal_notice`, from `tive say` and `tive notice`. What went wrong, if anything.
    pub(super) fn program_command(&mut self, conn: u64, command: &Value) -> Result<(), String> {
        let terminal = text_of(command, "terminal");
        if self.shells.name_of(terminal).is_none() {
            return Err("there is no such terminal".into());
        }
        let message = Some(shown(text_of(command, "message"))).filter(|message| !message.is_empty());
        if text_of(command, "type") == "terminal_notice" {
            let text = message.ok_or("say what to tell")?;
            self.shells.push_notice(terminal, shown(text_of(command, "title")), text);
            self.tell_notices();
        } else {
            let says = match text_of(command, "stand") {
                "" | "none" => None,
                word => {
                    let stand = Stand::parse(word).ok_or("it is working, waiting, done, failed or none")?;
                    let progress = command["progress"].as_u64().map(|n| n.min(100) as u8);
                    Some(Says { stand, progress, message })
                }
            };
            self.shells.say(terminal, says);
            self.shells.take_titles();
            self.broadcast(&self.shells.wire());
        }
        self.send(conn, &json!({"type": "said", "id": command["id"], "terminal": terminal}));
        Ok(())
    }
}
