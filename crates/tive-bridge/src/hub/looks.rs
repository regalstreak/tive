//! The colors that terminals can have: well-known ones, those that Ghostty has on
//! this computer, and those the user brought. Which are used is in `settings`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tive_core::look::{Look, known};

use super::{Msg, State, text_of};

/// A theme is a few kilobytes.
const LARGEST: usize = 512 * 1024;

fn folders(own: &Path) -> Vec<PathBuf> {
    let home = std::env::home_dir().unwrap_or_default();
    let config = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    vec![
        "/Applications/Ghostty.app/Contents/Resources/ghostty/themes".into(),
        "/usr/share/ghostty/themes".into(),
        "/usr/local/share/ghostty/themes".into(),
        config.join("ghostty/themes"),
        own.to_owned(),
    ]
}

/// By name; what the user has goes before what is built in.
fn all(own: &Path) -> BTreeMap<String, Look> {
    let mut all: BTreeMap<_, _> = known().into_iter().map(|look| (look.name.clone(), look)).collect();
    for file in folders(own).iter().filter_map(|folder| std::fs::read_dir(folder).ok()).flatten().flatten() {
        let small = file.metadata().is_ok_and(|meta| meta.is_file() && meta.len() < LARGEST as u64);
        let Some(text) = small.then(|| std::fs::read_to_string(file.path()).ok()).flatten() else { continue };
        let name = file.file_name().to_string_lossy().into_owned();
        // Ours are kept as they are, not in the words of another program.
        let look = serde_json::from_str::<Look>(&text).ok().filter(|look| look.ansi.len() == 16);
        if let Some(look) = look.or_else(|| Look::read(&name, &text).ok()) {
            all.insert(look.name.clone(), look);
        }
    }
    all
}

fn import(own: &Path, name: &str, text: &str) -> Result<Look, String> {
    if text.len() > LARGEST {
        return Err("that is too large for a theme".into());
    }
    let name = Path::new(name).file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let look = Look::read(&name, text)?;
    let file: String =
        look.name.chars().map(|c| if c.is_alphanumeric() || "-_ ".contains(c) { c } else { '-' }).collect();
    crate::config::private_folder(own).map_err(|error| error.to_string())?;
    let body = serde_json::to_vec(&look).map_err(|error| error.to_string())?;
    crate::config::write_private(&own.join(format!("{file}.json")), &body).map_err(|error| error.to_string())?;
    Ok(look)
}

impl State {
    /// `looks` lists all, `look_import {name, text}` adds one from a file, and `look_use {name | null, dark}`
    /// takes one for the dark or for the light.
    pub(super) fn look_command(&mut self, conn: u64, command: &Value) -> bool {
        let kind = text_of(command, "type").to_owned();
        if !matches!(&*kind, "looks" | "look_import" | "look_use") {
            return false;
        }
        let (own, hub, command) = (self.config.state_dir.join("looks"), self.hub.clone(), command.clone());
        tokio::task::spawn_blocking(move || {
            let id = command["id"].clone();
            let error = |why: &str| json!({"type": "error", "cmd": kind, "id": id, "message": why});
            let mut frame = match &*kind {
                "look_use" => {
                    let name = text_of(&command, "name");
                    let look = if name.is_empty() { None } else { all(&own).remove(name) };
                    if look.is_none() && !name.is_empty() {
                        error("there is no such theme")
                    } else {
                        // For whichever it is made, unless someone says for which.
                        let dark = command["dark"].as_bool().or_else(|| Some(look.as_ref()?.is_dark()));
                        return hub.send(Msg::Look { dark: dark == Some(true), look: look.map(Box::new) });
                    }
                }
                "look_import" => match import(&own, text_of(&command, "name"), text_of(&command, "text")) {
                    Ok(look) => {
                        let dark = look.is_dark();
                        let frame = json!({"type": "look_imported", "name": look.name, "dark": dark});
                        hub.send(Msg::Look { dark, look: Some(Box::new(look)) });
                        frame
                    }
                    Err(why) => error(&why),
                },
                _ => json!({"type": "looks", "looks": all(&own).into_values().collect::<Vec<_>>()}),
            };
            frame["id"] = id.clone();
            hub.send(Msg::Reply { conn, frame });
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_was_brought_is_kept_and_listed() {
        let own = std::env::temp_dir().join(format!("tive-looks-{}", uuid::Uuid::new_v4().simple()));
        let colors: String = (0..8).map(|ix| format!("palette = {ix}=#12345{ix}\n")).collect();
        let look = import(&own, "../Mine.conf", &format!("{colors}background = #000000\n")).unwrap();
        assert_eq!(look.name, "Mine");
        assert_eq!(all(&own).get("Mine"), Some(&look));
        assert!(all(&own).contains_key("Dracula") && import(&own, "x", "nothing").is_err());
        std::fs::remove_dir_all(own).unwrap();
    }
}
