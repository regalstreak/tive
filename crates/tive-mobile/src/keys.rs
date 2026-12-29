//! The row of keys above the keyboard of a phone, as its owner arranged it. Both
//! apps draw the same one; what a key does is decided here.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One in the row. `key` and what is held go to the terminal as from a keyboard,
/// `text` as it is, and a `sticky` one is held for the next key.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Key {
    pub id: String,
    /// What it says, and that as a sign, for those who like it shorter.
    pub name: String,
    pub sign: String,
    pub key: String,
    pub text: String,
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    /// `sticky`, `stick`, `paste`, `keyboard` or nothing special.
    pub kind: String,
    /// Held, it goes on.
    pub repeats: bool,
    /// Made by the user.
    pub own: bool,
}

/// What is kept: the order, with those that are not shown, and own ones.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
struct Kept {
    shown: Option<Vec<String>>,
    own: Vec<Key>,
    signs: bool,
    /// How fast held keys and the stick go on: 0 slow, 1, 2 fast.
    speed: Option<u8>,
}

const USUAL: [&str; 17] = [
    "escape", "tab", "control", "alt", "^c", "stick", "left", "up", "down", "right", "/", "-", "|", "~", "enter",
    "paste", "keyboard",
];

fn known() -> Vec<Key> {
    let key = |id: &str, name: &str, sign: &str| Key {
        id: id.into(),
        name: name.into(),
        sign: sign.into(),
        key: id.into(),
        ..Key::default()
    };
    let special = |id: &str, name: &str, sign: &str, kind: &str| Key { kind: kind.into(), ..key(id, name, sign) };
    let again = |key: Key| Key { repeats: true, ..key };
    let control = |letter: &str| Key {
        key: letter.into(),
        control: true,
        ..key(&format!("^{letter}"), &format!("^{}", letter.to_uppercase()), "")
    };
    let mut all = vec![
        key("escape", "esc", "⎋"),
        key("tab", "tab", "⇥"),
        Key { key: "tab".into(), shift: true, ..key("backtab", "⇧tab", "⇤") },
        special("control", "ctrl", "⌃", "sticky"),
        special("alt", "alt", "⌥", "sticky"),
        special("shift", "shift", "⇧", "sticky"),
        special("stick", "Stick", "✛", "stick"),
        again(key("left", "←", "←")),
        again(key("up", "↑", "↑")),
        again(key("down", "↓", "↓")),
        again(key("right", "→", "→")),
        key("enter", "enter", "⏎"),
        again(key("backspace", "del", "⌫")),
        again(key("delete", "fwd del", "⌦")),
        key("home", "home", "↖"),
        key("end", "end", "↘"),
        again(key("pageup", "pgup", "⇞")),
        again(key("pagedown", "pgdn", "⇟")),
        key("insert", "ins", ""),
        special("paste", "Paste", "", "paste"),
        special("keyboard", "Keyboard", "⌨", "keyboard"),
    ];
    all.extend(["c", "d", "z", "r", "l", "a", "e", "w", "u", "k", "o", "b", "x"].map(control));
    let signs = "/-|~_.:;*&$#@!?=+%^<>()[]{}\\`'\"".chars().map(String::from);
    all.extend(signs.map(|sign| Key { text: sign.clone(), ..key(&sign, &sign, "") }));
    all.extend((1..=12).map(|n| key(&format!("f{n}"), &format!("F{n}"), "")));
    all
}

pub struct Bar {
    file: PathBuf,
    kept: Kept,
}

impl Bar {
    pub fn load(folder: &Path) -> Self {
        let file = folder.join("keys.json");
        let kept = std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { file, kept }
    }

    /// Those shown, in order, and all others there are.
    pub fn wire(&self) -> Value {
        let mut rest = known();
        rest.extend(self.kept.own.iter().cloned().map(|key| Key { own: true, ..key }));
        let usual = || USUAL.map(str::to_owned).to_vec();
        let mut shown = Vec::new();
        for id in self.kept.shown.clone().unwrap_or_else(usual) {
            if let Some(at) = rest.iter().position(|key| key.id == id) {
                shown.push(rest.remove(at));
            }
        }
        let speed = self.kept.speed.unwrap_or(1).min(2);
        let (wait, every) = [(560, 110), (420, 60), (280, 32)][usize::from(speed)];
        json!({"shown": shown, "others": rest, "signs": self.kept.signs, "speed": speed, "wait": wait, "every": every,
            "isUsual": self.kept.shown.is_none() && self.kept.own.is_empty()})
    }

    /// Takes a change: `shown` with ids, `own` with a new key or one to replace,
    /// `drop` with an id, `signs`, `speed`, or `usual` to start over.
    pub fn change(&mut self, change: &Value) -> Value {
        if let Ok(shown) = Vec::deserialize(&change["shown"]) {
            self.kept.shown = Some(shown);
        }
        if let Ok(key) = Key::deserialize(&change["own"]) {
            self.keep_own(key);
        }
        if let Some(id) = change["drop"].as_str() {
            self.kept.own.retain(|key| key.id != id);
        }
        if let Some(signs) = change["signs"].as_bool() {
            self.kept.signs = signs;
        }
        if let Some(speed) = change["speed"].as_u64() {
            self.kept.speed = Some(speed.min(2) as u8);
        }
        if change["usual"] == true {
            (self.kept.shown, self.kept.own) = (None, Vec::new());
        }
        let partial = self.file.with_extension("json.tmp");
        let body = serde_json::to_vec(&self.kept).unwrap_or_default();
        std::fs::write(&partial, body).and_then(|()| std::fs::rename(&partial, &self.file)).ok();
        self.wire()
    }

    fn keep_own(&mut self, mut key: Key) {
        let presses = !key.key.trim().is_empty();
        if !presses && key.text.is_empty() {
            return;
        }
        key.key = key.key.trim().to_lowercase();
        if key.name.trim().is_empty() {
            let held = [(key.control, "^"), (key.alt, "⌥"), (key.shift, "⇧")];
            let held: String = held.into_iter().filter(|(on, _)| *on).map(|(_, sign)| sign).collect();
            let what = if presses { key.key.to_uppercase() } else { key.text.trim().chars().take(12).collect() };
            key.name = held + &what;
        }
        key.name = key.name.trim().chars().take(16).collect();
        (key.kind, key.sign) = (String::new(), String::new());
        if let Some(known) = self.kept.own.iter_mut().find(|known| known.id == key.id) {
            *known = key;
            return;
        }
        let next = self.kept.own.iter().filter_map(|key| key.id.strip_prefix("own:")?.parse::<u32>().ok()).max();
        key.id = format!("own:{}", next.unwrap_or(0) + 1);
        // At the front, where one looks for what was just made.
        self.kept.shown.get_or_insert_with(|| USUAL.map(str::to_owned).to_vec()).insert(0, key.id.clone());
        self.kept.own.push(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(wire: &Value, which: &str) -> Vec<String> {
        wire[which].as_array().unwrap().iter().map(|key| key["name"].as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn keys_are_arranged_made_and_kept() {
        let folder = std::env::temp_dir().join(format!("tive-keys-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut bar = Bar::load(&folder);
        let usual = bar.wire();
        assert_eq!(names(&usual, "shown").len(), USUAL.len(), "every usual key is known");
        let ids: Vec<_> = known().into_iter().map(|key| key.id).collect();
        assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), ids.len(), "no id twice");

        bar.change(&json!({"shown": ["tab", "nonsense", "f1"]}));
        let wire = bar.change(&json!({"own": {"text": "git status\n"}}));
        assert_eq!(names(&wire, "shown"), ["git status", "tab", "F1"]);
        assert!(names(&wire, "others").contains(&"esc".to_owned()));
        let wire = bar.change(&json!({"own": {"key": "R", "control": true}}));
        assert_eq!((names(&wire, "shown")[0].as_str(), &wire["shown"][0]["id"]), ("^R", &json!("own:2")));
        // The same again changes it.
        let wire = bar.change(&json!({"own": {"id": "own:2", "name": "Search", "key": "r", "control": true}}));
        assert_eq!(names(&wire, "shown"), ["Search", "git status", "tab", "F1"]);
        assert_eq!(names(&Bar::load(&folder).wire(), "shown"), names(&wire, "shown"));
        let wire = bar.change(&json!({"drop": "own:1"}));
        assert_eq!(names(&wire, "shown"), ["Search", "tab", "F1"]);
        assert_eq!(bar.change(&json!({"usual": true})), usual);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
