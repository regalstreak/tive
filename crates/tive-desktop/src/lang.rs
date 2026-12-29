//! The app in other languages. What is said is written in English where it is said, and
//! that is also what a translation is found by, so nothing breaks where one is missing.
//! `{name}` in it stands for whatever is there. One's own go into
//! `~/.tivecode/languages/NAME.json`, and add to what is built in.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use gpui::SharedString;

const GERMAN: &str = include_str!("../assets/languages/de.json");
/// So many that are not there are remembered as such.
const MOST_MISSED: usize = 4000;

static IS_ON: AtomicBool = AtomicBool::new(false);
static CHOSEN: RwLock<String> = RwLock::new(String::new());
static WORDS: RwLock<Option<Arc<Words>>> = RwLock::new(None);

/// What is between the parts that differ, and which names those have.
struct Pattern {
    parts: Vec<String>,
    names: Vec<String>,
    said: String,
}

struct Words {
    whole: HashMap<String, SharedString>,
    patterns: Vec<Pattern>,
    /// Known already: what was found, or that there is nothing.
    seen: RwLock<HashMap<String, Option<SharedString>>>,
}

/// `Closed {name}` into “Closed ”, “” and `name`.
fn split(text: &str) -> (Vec<String>, Vec<String>) {
    let (mut parts, mut names, mut rest) = (Vec::new(), Vec::new(), text);
    while let Some((before, after)) = rest.split_once('{') {
        let Some((name, after)) = after.split_once('}') else { break };
        parts.push(before.to_owned());
        names.push(name.to_owned());
        rest = after;
    }
    parts.push(rest.to_owned());
    (parts, names)
}

impl Pattern {
    /// None if there is nothing in it that could tell it from other things.
    fn new(text: &str, said: &str) -> Option<Self> {
        let (parts, names) = split(text);
        let letters: usize = parts.iter().map(|part| part.chars().filter(|c| c.is_alphabetic()).count()).sum();
        (!names.is_empty() && letters > 3).then(|| Self { parts, names, said: said.to_owned() })
    }

    fn apply(&self, text: &str) -> Option<String> {
        let mut rest = text.strip_prefix(self.parts.first()?.as_str())?;
        let mut found = Vec::new();
        for (at, part) in self.parts.iter().enumerate().skip(1) {
            let is_last = at + 1 == self.parts.len();
            let (value, after) = match (part.is_empty(), is_last) {
                (true, true) => (rest, ""),
                (_, true) => (rest.strip_suffix(part.as_str())?, ""),
                _ => rest.split_once(part.as_str())?,
            };
            found.push(value);
            rest = after;
        }
        let (parts, names) = split(&self.said);
        let mut said = parts.first()?.clone();
        for (at, name) in names.iter().enumerate() {
            // By its name, or in the order they come without one.
            let which = if name.is_empty() { Some(at) } else { self.names.iter().position(|one| one == name) };
            said.push_str(found.get(which?)?);
            said.push_str(&parts[at + 1]);
        }
        Some(said)
    }
}

impl Words {
    fn new(all: &BTreeMap<String, String>) -> Self {
        let done = all.iter().filter(|(_, said)| !said.trim().is_empty());
        let (patterns, whole): (Vec<_>, Vec<_>) = done.partition(|(text, _)| text.contains('{'));
        let mut patterns: Vec<_> = patterns.into_iter().filter_map(|(text, said)| Pattern::new(text, said)).collect();
        // What says most fits best.
        patterns.sort_by_key(|one| std::cmp::Reverse(one.parts.iter().map(String::len).sum::<usize>()));
        let whole = whole.into_iter().map(|(text, said)| (text.clone(), said.clone().into())).collect();
        Self { whole, patterns, seen: RwLock::default() }
    }

    fn say(&self, text: &str) -> Option<SharedString> {
        if let Some(said) = self.whole.get(text) {
            return Some(said.clone());
        }
        if let Some(known) = self.seen.read().ok()?.get(text) {
            return known.clone();
        }
        let said = self.patterns.iter().find_map(|pattern| pattern.apply(text)).map(SharedString::from);
        let mut seen = self.seen.write().ok()?;
        if seen.len() >= MOST_MISSED {
            seen.clear();
        }
        seen.insert(text.to_owned(), said.clone());
        said
    }
}

/// In the language of the user, or as it is. Not for what is the user's own, such as the title of a chat.
pub fn tr(text: impl Into<SharedString>) -> SharedString {
    let text = text.into();
    if !IS_ON.load(Ordering::Relaxed) {
        return text;
    }
    let words = WORDS.read().ok().and_then(|words| words.clone());
    words.and_then(|words| words.say(&text)).unwrap_or(text)
}

pub fn folder() -> PathBuf {
    crate::prefs::path().with_file_name("languages")
}

fn own(name: &str) -> BTreeMap<String, String> {
    let file = folder().join(format!("{name}.json"));
    std::fs::read(file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
}

fn german() -> BTreeMap<String, String> {
    serde_json::from_str(GERMAN).unwrap_or_default()
}

/// Those there are, English first: that is what is in the program.
pub fn all() -> Vec<String> {
    let files = std::fs::read_dir(folder()).into_iter().flatten().flatten();
    let own = files.filter_map(|file| Some(file.file_name().to_str()?.strip_suffix(".json")?.to_owned()));
    let mut all: Vec<_> = own.filter(|name| name != "Deutsch" && name != "English").collect();
    all.sort();
    ["English", "Deutsch"].map(str::to_owned).into_iter().chain(all).collect()
}

/// The one that is chosen, unless it is spoken already.
pub fn follow(name: &str) {
    if CHOSEN.read().is_ok_and(|chosen| *chosen != name) {
        choose(name);
    }
}

/// Speaks this one from now on. Empty is English.
pub fn choose(name: &str) {
    if let Ok(mut chosen) = CHOSEN.write() {
        name.clone_into(&mut chosen);
    }
    let mut words = if name == "Deutsch" { german() } else { BTreeMap::new() };
    if !name.is_empty() && !name.contains(['/', '\\']) {
        words.extend(own(name).into_iter().filter(|(_, said)| !said.trim().is_empty()));
    }
    IS_ON.store(!words.is_empty(), Ordering::Relaxed);
    if let Ok(mut now) = WORDS.write() {
        *now = (!words.is_empty()).then(|| Arc::new(Words::new(&words)));
    }
}

/// A file with all there is to say and nothing said yet, to be filled in.
pub fn begin() -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder())?;
    let path = folder().join("My language.json");
    if !path.exists() {
        let empty: BTreeMap<_, _> = german().into_keys().map(|text| (text, String::new())).collect();
        std::fs::write(&path, serde_json::to_vec_pretty(&empty)?)?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_differs_is_put_where_it_belongs() {
        let all = [
            ("Close", "Schließen"),
            ("Closed {name}", "{name} geschlossen"),
            ("Closed the tab {name}", "Tab {name} geschlossen"),
            ("{} into {}", "{} nach {}"),
            ("Ask {a} for {b}", "{b} von {a} holen"),
            ("Later", ""),
        ];
        let words = Words::new(&all.map(|(text, said)| (text.to_owned(), said.to_owned())).into());
        let say = |text: &str| words.say(text).map(|said| said.to_string());
        assert_eq!(say("Close").as_deref(), Some("Schließen"));
        assert_eq!(say("Closed the tab dev").as_deref(), Some("Tab dev geschlossen"));
        assert_eq!(say("Closed dev").as_deref(), Some("dev geschlossen"));
        assert_eq!(say("one into two").as_deref(), Some("one nach two"));
        assert_eq!(say("Ask Pi for tea").as_deref(), Some("tea von Pi holen"));
        // Again, from what is remembered.
        assert_eq!(
            (say("Closed dev").as_deref(), say("Later"), say("Nothing of ours")),
            (Some("dev geschlossen"), None, None)
        );
    }

    /// A word that was changed where it is said would silently be English again.
    #[test]
    fn everything_translated_is_still_said_and_every_action_is_translated() {
        fn read(folder: &std::path::Path, into: &mut String) {
            for file in std::fs::read_dir(folder).unwrap().flatten() {
                match file.path() {
                    path if path.is_dir() => read(&path, into),
                    path if path.ends_with("lang.rs") => {}
                    path => into.push_str(&std::fs::read_to_string(path).unwrap_or_default()),
                }
            }
        }
        let mut source = String::new();
        read(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut source);
        read(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tive-bridge/src/hub"), &mut source);
        source.push_str(
            &std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tive-bridge/src/hub.rs"),
            )
            .unwrap(),
        );
        let words = german();
        let is_there = |text: &str| {
            let (parts, _) = split(&text.replace('"', "\\\""));
            parts.iter().all(|part| source.contains(part.trim()))
        };
        let gone: Vec<_> = words.keys().filter(|text| !is_there(text)).collect();
        assert!(gone.is_empty(), "nobody says these any more: {gone:#?}");
        let missing: Vec<_> =
            crate::keys::SHORTCUTS.iter().map(|one| one.label).filter(|label| !words.contains_key(*label)).collect();
        assert!(missing.is_empty(), "German lacks: {missing:#?}");
        for (text, said) in &words {
            let names = |text: &str| {
                let (_, mut names) = split(text);
                names.sort();
                names
            };
            assert!(names(said).iter().all(|name| names(text).contains(name)), "{text} → {said}");
        }
    }
}
