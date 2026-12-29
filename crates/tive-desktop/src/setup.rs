//! How the app is set up, as text: settings in a file, `~/.tivecode/settings.conf`,
//! that go before those in the app, and all of it, keys included, to take along
//! or give to someone. Also takes over what one had in Ghostty or tmux.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use gpui::{App, Context, Global, PathPromptOptions, PromptLevel, Window};
use serde_json::{Map, Value, json};

use crate::key_file::{self, KeyFile};
use crate::keys;
use crate::prefs::Prefs;
use crate::theme::ACCENTS;
use crate::workspace::Workspace;

const LOOK: Duration = Duration::from_millis(800);

enum Kind {
    Switch,
    Number(f64, f64),
    /// What one writes, and what is kept.
    One(&'static [(&'static str, &'static str)]),
    Colour,
    Text,
}

struct Setting {
    name: &'static str,
    /// In `Prefs`.
    key: &'static str,
    about: &'static str,
    kind: Kind,
}

const fn setting(name: &'static str, key: &'static str, about: &'static str, kind: Kind) -> Setting {
    Setting { name, key, about, kind }
}

/// What makes sense on another computer as well. Chats, folders and windows do not.
const SETTINGS: &[Setting] = &[
    setting(
        "appearance",
        "appearance",
        "the light or the dark",
        Kind::One(&[("system", "system"), ("dark", "dark"), ("light", "light")]),
    ),
    setting("colour", "accent", "what is chosen or can be pressed", Kind::Colour),
    setting("text-size", "textSize", "of all but terminals, in points", Kind::Number(10., 28.)),
    setting("sidebar-hidden", "sidebarHidden", "the list of chats is out of sight", Kind::Switch),
    setting("sidebar-width", "sidebarWidth", "in points", Kind::Number(180., 600.)),
    setting("send-with-command", "sendWithCommand", "Return starts a new line, and with cmd it sends", Kind::Switch),
    setting("focus-follows", "focusFollows", "typing goes to where the mouse is", Kind::Switch),
    setting("language", "language", "such as Deutsch; empty for English", Kind::Text),
    setting(
        "tabs-at",
        "tabsAt",
        "where the tabs of a project are",
        Kind::One(&[("top", "top"), ("bottom", "bottom"), ("left", "left"), ("right", "right")]),
    ),
    setting("tabs-hide", "tabsHide", "they show only while the mouse is at that edge", Kind::Switch),
    setting("sidebar-right", "sidebarRight", "the list of chats is at the right", Kind::Switch),
    setting("sidebar-peeks", "sidebarPeeks", "hidden, it comes while the mouse is at its edge", Kind::Switch),
    setting("asks-to-close", "asksToClose", "before a terminal ends in which something works", Kind::Switch),
    setting("terminal-font", "terminalFont", "its name", Kind::Text),
    setting("terminal-larger", "terminalLarger", "so many points more than usual", Kind::Number(-8., 28.)),
    setting("terminal-line", "terminalLine", "how tall a line is, as a share of the text", Kind::Number(1., 2.5)),
    setting(
        "terminal-cursor",
        "terminalCursor",
        "its shape",
        Kind::One(&[("automatic", ""), ("block", "block"), ("line", "beam"), ("underline", "underline")]),
    ),
    setting("terminal-blinks", "terminalBlinks", "the cursor blinks", Kind::Switch),
    setting("terminal-selects", "terminalSelects", "what is selected is copied at once", Kind::Switch),
    setting("terminal-cursor-width", "terminalCursorWidth", "of a line, in points", Kind::Number(1., 6.)),
    setting("terminal-smooth", "terminalSmooth", "the cursor glides", Kind::Switch),
    setting("terminal-weight", "terminalWeight", "of its letters; 400 is usual, 700 bold", Kind::Number(100., 900.)),
    setting("terminal-spacing", "terminalSpacing", "between letters, in points", Kind::Number(-2., 6.)),
    setting("terminal-ligatures", "terminalLigatures", "signs such as -> as one", Kind::Switch),
    setting("terminal-fallback", "terminalFallback", "fonts for what the first one lacks, with commas", Kind::Text),
    setting(
        "terminal-contrast",
        "terminalContrast",
        "the least there is for colours of programs; 1 leaves them alone",
        Kind::Number(1., 21.),
    ),
    setting("looks-everywhere", "looksEverywhere", "all of Tive has the colours of the terminals", Kind::Switch),
    setting("see-through", "seeThrough", "how much shows through the frame, from 0 to 1", Kind::Number(0., 1.)),
    setting("page-see-through", "pageSeeThrough", "the same for the page", Kind::Number(0., 0.9)),
    setting(
        "blur",
        "blur",
        "of what shows through",
        Kind::One(&[("none", "none"), ("little", "little"), ("usual", "usual"), ("strong", "strong")]),
    ),
    setting("high-contrast", "highContrast", "text and lines stand out more", Kind::Switch),
    setting(
        "motion",
        "motion",
        "how things move",
        Kind::One(&[("natural", "natural"), ("quick", "quick"), ("off", "off")]),
    ),
    setting("block-gap", "blockGap", "between blocks, in points", Kind::Number(0., 24.)),
    setting("block-dim", "blockDim", "how much darker those not in use are, from 0 to 0.8", Kind::Number(0., 0.8)),
    setting("block-heads-hide", "blockHeadsHide", "the top of a block shows only under the mouse", Kind::Switch),
    setting(
        "app-icon",
        "appIcon",
        "in the Dock",
        Kind::One(&[("usual", "usual"), ("light", "light"), ("colour", "colour")]),
    ),
    setting("terminals-copy", "terminalsCopy", "programs may change the clipboard", Kind::Switch),
    setting("agents-browse", "agentsBrowse", "agents may use the browser beside the chat", Kind::Switch),
    setting("menu-bar", "menuBar", "Tive is in the menu bar, with what waits", Kind::Switch),
    setting("notices", "notifications", "on this computer", Kind::Switch),
    setting("count-on-icon", "countsOnIcon", "how many chats wait", Kind::Switch),
    setting("editor", "editor", "the app that opens files; empty for the first there is", Kind::Text),
];

/// Those that let others do more than before.
const OPENS_UP: &[&str] = &["terminals-copy", "agents-browse"];

/// The setting and its value, out of `text-size 15`.
pub fn read_setting(words: &str) -> Result<(&'static str, Value), String> {
    let (name, said) = words.trim().split_once([' ', '=']).unwrap_or((words.trim(), ""));
    let said = said.trim().trim_start_matches('=').trim().trim_matches('"');
    let one = SETTINGS.iter().find(|one| one.name == name).ok_or_else(|| {
        let part = name.split('-').next().unwrap_or(name);
        let close: Vec<_> = SETTINGS.iter().map(|one| one.name).filter(|one| one.contains(part)).take(3).collect();
        let close = if close.is_empty() || part.is_empty() {
            String::new()
        } else {
            format!("; did you mean {}?", close.join(" or "))
        };
        format!("there is no setting “{name}”{close}")
    })?;
    let value = match &one.kind {
        Kind::Switch => match said {
            "on" | "yes" | "true" => json!(true),
            "off" | "no" | "false" => json!(false),
            // Whatever it is not, for a key.
            "toggle" => Value::Null,
            _ => return Err(format!("“{name}” is on or off, not “{said}”")),
        },
        Kind::Number(least, most) => {
            let number = said.parse::<f64>().ok().filter(|number| (*least..=*most).contains(number));
            json!(number.ok_or_else(|| format!("“{name}” is a number from {least} to {most}, not “{said}”"))?)
        }
        Kind::One(all) => {
            let names = || all.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ");
            let one = all.iter().find(|(name, _)| *name == said);
            json!(one.ok_or_else(|| format!("“{name}” is one of {}, not “{said}”", names()))?.1)
        }
        Kind::Colour => {
            let at = ACCENTS.iter().position(|(name, ..)| name.eq_ignore_ascii_case(said));
            let names = || ACCENTS.iter().map(|(name, ..)| name.to_lowercase()).collect::<Vec<_>>().join(", ");
            json!(at.ok_or_else(|| format!("“{name}” is one of {}, not “{said}”", names()))?)
        }
        Kind::Text => json!(said),
    };
    Ok((one.key, value))
}

/// How one is written.
fn written(one: &Setting, value: &Value) -> String {
    match &one.kind {
        Kind::Switch => if value == true { "on" } else { "off" }.into(),
        Kind::One(all) => all.iter().find(|(_, kept)| value == kept).map_or("", |(name, _)| name).into(),
        Kind::Colour => ACCENTS[value.as_u64().unwrap_or(0) as usize % ACCENTS.len()].0.to_lowercase(),
        // Not 14.199999809.
        Kind::Number(..) => format!("{}", (value.as_f64().unwrap_or(0.) * 100.).round() / 100.),
        Kind::Text => value.as_str().unwrap_or_default().to_owned(),
    }
}

/// What the file says, what is wrong in it, and what it stands in for.
#[derive(Clone, Default)]
pub struct Overrides {
    set: Map<String, Value>,
    pub problems: Vec<String>,
    /// As it was chosen in the app.
    chosen: Map<String, Value>,
    changed: Option<SystemTime>,
}

impl Global for Overrides {}

pub fn path() -> PathBuf {
    crate::prefs::path().with_file_name("settings.conf")
}

fn read(text: &str) -> (Map<String, Value>, Vec<String>) {
    let (mut set, mut problems) = (Map::new(), Vec::new());
    for (at, line) in text.lines().enumerate() {
        let line = line.split(" #").next().unwrap_or_default().trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match read_setting(line) {
            Ok((_, Value::Null)) => problems.push(format!("Line {}: it is on or off here", at + 1)),
            Ok((key, value)) => drop(set.insert(key.to_owned(), value)),
            Err(why) => problems.push(format!("Line {}: {why}", at + 1)),
        }
    }
    (set, problems)
}

impl Overrides {
    pub fn count(&self) -> usize {
        self.set.len()
    }

    /// The settings as they are used: those of the file go first.
    fn over(&self, prefs: &Prefs) -> Prefs {
        let mut all = json!(prefs);
        for (key, value) in &self.set {
            all[key] = value.clone();
        }
        serde_json::from_value(all).unwrap_or_else(|_| prefs.clone())
    }

    /// What was chosen in the app, whatever the file says.
    fn under(&self, prefs: &Prefs) -> Value {
        let mut all = json!(prefs);
        for (key, value) in &self.chosen {
            all[key] = value.clone();
        }
        all
    }
}

/// After a change in the app: what is to be saved, and what is used.
pub fn parted(before: &Prefs, after: Prefs, cx: &mut App) -> (Value, Prefs) {
    let Some(mut file) = cx.try_global::<Overrides>().cloned().filter(|file| !file.set.is_empty()) else {
        return (json!(after), after);
    };
    let (before, now) = (json!(before), json!(after));
    for (key, chosen) in &mut file.chosen {
        if before[key] != now[key] {
            chosen.clone_from(&now[key]);
        }
    }
    let (saved, used) = (file.under(&after), file.over(&after));
    cx.set_global(file);
    (saved, used)
}

fn load(cx: &mut App) {
    let old = cx.try_global::<Overrides>().cloned().unwrap_or_default();
    let chosen: Prefs = serde_json::from_value(old.under(cx.global::<Prefs>())).unwrap_or_default();
    let changed = std::fs::metadata(path()).and_then(|meta| meta.modified()).ok();
    let (set, problems) = read(&std::fs::read_to_string(path()).unwrap_or_default());
    let all = json!(chosen);
    let under = set.keys().map(|key| (key.clone(), all[key].clone())).collect();
    let file = Overrides { set, problems, chosen: under, changed };
    let used = file.over(&chosen);
    cx.set_global(file);
    used.take_effect();
    crate::looks::follow(&used, cx);
    cx.set_global(used);
    cx.refresh_windows();
}

/// Reads the file now and whenever it changes.
pub fn follow(cx: &mut App) {
    load(cx);
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(LOOK).await;
            let now = std::fs::metadata(path()).and_then(|meta| meta.modified()).ok();
            cx.update(|cx| {
                if cx.global::<Overrides>().changed != now {
                    load(cx);
                }
            });
        }
    })
    .detach();
}

/// Changes one, as in the settings.
pub fn set(words: &str, cx: &mut App) -> Result<(), String> {
    let (key, value) = read_setting(words)?;
    if cx.try_global::<Overrides>().is_some_and(|file| file.set.contains_key(key)) {
        return Err("settings.conf says otherwise, and goes first".into());
    }
    let mut all = json!(cx.global::<Prefs>());
    all[key] = if value.is_null() { json!(all[key] != true) } else { value };
    let changed: Prefs = serde_json::from_value(all).map_err(|error| error.to_string())?;
    Prefs::change(cx, |prefs| *prefs = changed);
    Ok(())
}

fn template(prefs: &Prefs) -> String {
    let mut text = String::from(
        "# Settings of Tive. What is here goes before what is chosen in the app, and is used as soon as it is saved.\n\
         # What is wrong here is told in Settings, Shortcuts. These are all there are, with what they are now:\n#\n",
    );
    let all = json!(prefs);
    for one in SETTINGS {
        text.push_str(&format!("# {} = {:<12} # {}\n", one.name, written(one, &all[one.key]), one.about));
    }
    text
}

/// `docs/REFERENCE.md`: every action, key and setting, out of the tables that the app goes by.
#[cfg(test)]
fn reference() -> String {
    let prefs = Prefs::default();
    let mut said = String::from(
        "# Actions, keys and settings\n\nMade from the tables in the code; a test keeps it so. `GUIDE.md` shows how to use them.\n\n\
         ## Actions\n\nA name is what `keys.conf`, `tive action NAME` and agents use. Keys are those of a Mac; elsewhere Ctrl stands for cmd.\n\
         Agents ask first, and can only do those marked so.\n",
    );
    for (title, ids) in crate::settings::GROUPS {
        said += &format!("\n### {title}\n\n| Name | What it does | Keys | Agents |\n|---|---|---|---|\n");
        for one in ids.iter().filter_map(|id| keys::find(id)) {
            let keys = if one.usual().is_empty() { String::new() } else { format!("`{}`", one.usual()) };
            let agents = if crate::actions::is_for_agents(one.id) { "yes" } else { "" };
            said += &format!("| `{}` | {} | {keys} | {agents} |\n", one.id, one.label);
        }
    }
    said += "\n### Told something\n\n| Name | What it does | What follows it | Agents |\n|---|---|---|---|\n";
    for one in crate::actions::TELLINGS {
        let agents = if crate::actions::is_for_agents(one.id) { "yes" } else { "" };
        said += &format!("| `{}` | {} | {} | {agents} |\n", one.id, one.label, one.takes);
    }
    said += "\n## Settings\n\nFor `settings.conf` as `name = value`, and `tive action set NAME VALUE`. A switch also takes `toggle` there.\n\n\
             | Name | What it is | Values | Usual |\n|---|---|---|---|\n";
    let all = json!(prefs);
    for one in SETTINGS {
        let values = match &one.kind {
            Kind::Switch => "on, off".to_owned(),
            Kind::Number(least, most) => format!("{least} to {most}"),
            Kind::One(all) => all.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", "),
            Kind::Colour => ACCENTS.iter().map(|(name, ..)| name.to_lowercase()).collect::<Vec<_>>().join(", "),
            Kind::Text => "text".to_owned(),
        };
        let usual = written(one, &all[one.key]);
        said += &format!("| `{}` | {} | {values} | {usual} |\n", one.name, one.about);
    }
    said
}

// --- to take along ---

const SETTINGS_PART: &str = "[settings]";
const KEYS_PART: &str = "[keys of tive]";
const FILE_PART: &str = "[keys.conf]";

/// All that differs from a new Tive.
fn whole(prefs: &Prefs, key_file: &str) -> String {
    let (now, usual) = (json!(prefs), json!(Prefs::default()));
    let mut text = format!("# The setup of a Tive. Bring it over in Settings, Shortcuts.\n\n{SETTINGS_PART}\n");
    for one in SETTINGS.iter().filter(|one| now[one.key] != usual[one.key]) {
        text.push_str(&format!("{} = {}\n", one.name, written(one, &now[one.key])));
    }
    text.push_str(&format!("\n{KEYS_PART}\n"));
    for (id, keys) in &prefs.keys {
        text.push_str(&format!("{id} = {}\n", if keys.is_empty() { "none" } else { keys }));
    }
    text.push_str(&format!("\n{FILE_PART}\n{key_file}"));
    text
}

/// What would change, before anything does.
#[derive(Default, Debug, PartialEq)]
pub struct Coming {
    pub settings: Vec<String>,
    keys: Vec<(&'static str, String)>,
    pub file: String,
    /// Colors: what to call them, and a theme of Ghostty.
    pub look: Option<(String, String)>,
    /// Those that are known by a name, for the dark (true), the light, or whichever they are.
    pub themes: Vec<(Option<bool>, String)>,
    /// Lines that mean nothing here.
    pub skipped: usize,
}

impl Coming {
    /// How much it is, in words.
    pub fn sum(&self) -> String {
        let keys = self.keys.len() + KeyFile::read(&self.file).lines.len();
        let count = |count: usize, one: &str, many: &str| match count {
            0 => None,
            1 => Some(format!("1 {one}")),
            count => Some(format!("{count} {many}")),
        };
        let colors = (self.look.is_some() || !self.themes.is_empty()).then(|| "colours".to_owned());
        let parts = [count(self.settings.len(), "setting", "settings"), count(keys, "key", "keys"), colors];
        parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }

    /// What someone should see before they take it.
    pub fn careful(&self) -> Vec<String> {
        let file = KeyFile::read(&self.file);
        let acts = |line: &&key_file::Line| {
            line.action().is_some_and(|action| {
                ["run ", "type ", "page ", "set ", "plugin "].iter().any(|word| action.starts_with(word))
            })
        };
        let of_keys = file
            .lines
            .iter()
            .filter(acts)
            .map(|line| format!("{} → {}", line.shown(), line.action().unwrap_or_default()));
        let of_settings = self
            .settings
            .iter()
            .filter(|line| OPENS_UP.iter().any(|name| line.starts_with(name) && line.ends_with("on")));
        of_keys.chain(of_settings.cloned()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.look.is_none()
            && self.themes.is_empty()
            && self.settings.is_empty()
            && self.keys.is_empty()
            && KeyFile::read(&self.file).lines.is_empty()
    }
}

pub fn coming(text: &str) -> Coming {
    match () {
        () if text.contains(SETTINGS_PART) => of_tive(text),
        () if text.lines().any(|line| {
            line.trim_start().starts_with("set -g ")
                || line.trim_start().starts_with("bind ")
                || line.trim_start().starts_with("bind-key ")
        }) =>
        {
            of_tmux(text)
        }
        () => of_ghostty(text),
    }
}

fn of_tive(text: &str) -> Coming {
    let mut coming = Coming::default();
    let (head, file) = text.split_once(&format!("{FILE_PART}\n")).unwrap_or((text, ""));
    file.clone_into(&mut coming.file);
    let mut in_keys = false;
    for line in head.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        if line.starts_with('[') {
            in_keys = line == KEYS_PART;
            continue;
        }
        if !in_keys {
            match read_setting(line) {
                Ok(_) => coming.settings.push(line.to_owned()),
                Err(_) => coming.skipped += 1,
            }
            continue;
        }
        let one = line.split_once(" = ").and_then(|(id, keys)| {
            let keys = if keys == "none" { "" } else { keys };
            let fits = keys.is_empty() || gpui::Keystroke::parse_with_os(keys, keys::HERE).is_ok();
            Some((keys::find(id).filter(|_| fits)?.id, keys.to_owned()))
        });
        match one {
            Some(one) => coming.keys.push(one),
            None => coming.skipped += 1,
        }
    }
    coming
}

fn of_ghostty(text: &str) -> Coming {
    let look =
        tive_core::look::Look::read("Ghostty", text).ok().map(|look| ("From Ghostty".to_owned(), look.written()));
    let mut coming = Coming { look, ..Coming::default() };
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        let Some((key, value)) = line.split_once('=').map(|(key, value)| (key.trim(), value.trim().trim_matches('"')))
        else {
            coming.skipped += 1;
            continue;
        };
        let on = if value == "true" { "on" } else { "off" };
        let taken = match key {
            // `dark:One,light:Two`, or one for both.
            "theme" => {
                let themes = value.split(',').map(str::trim).filter(|one| !one.is_empty());
                coming.themes.extend(themes.map(|one| match one.split_once(':') {
                    Some(("dark", name)) => (Some(true), name.to_owned()),
                    Some(("light", name)) => (Some(false), name.to_owned()),
                    _ => (None, one.to_owned()),
                }));
                continue;
            }
            // Read above, all of them together.
            "palette" | "background" | "foreground" | "cursor-color" | "selection-background" => continue,
            "font-family" if !value.is_empty() => Some(format!("terminal-font = {value}")),
            // Ours are told as what they are more than usual.
            "font-size" => value.parse::<f64>().ok().map(|size| format!("terminal-larger = {}", size - 12.)),
            "cursor-style" => match value {
                "bar" => Some("terminal-cursor = line".into()),
                "block" | "underline" => Some(format!("terminal-cursor = {value}")),
                _ => None,
            },
            "cursor-style-blink" => Some(format!("terminal-blinks = {on}")),
            "copy-on-select" => Some(format!("terminal-selects = {}", if value == "false" { "off" } else { "on" })),
            "focus-follows-mouse" => Some(format!("focus-follows = {on}")),
            "keybind" => {
                let line = value.rsplit_once('=').and_then(|(keys, action)| {
                    let action = match action {
                        "new_tab" => "project-tab",
                        "new_window" => "new-window",
                        "new_split:right" => "split-right",
                        "new_split:down" => "split-down",
                        "goto_split:left" => "chat-left",
                        "goto_split:right" => "chat-right",
                        "goto_split:up" | "goto_split:top" => "go-up",
                        "goto_split:down" | "goto_split:bottom" => "go-down",
                        "toggle_split_zoom" => "fill",
                        "equalize_splits" => "even",
                        "next_tab" => "next-tab",
                        "previous_tab" => "previous-tab",
                        "close_tab" => "close-project-tab",
                        "undo" => "undo-close",
                        "toggle_command_palette" => "commands",
                        "unbind" | "ignore" => "none",
                        _ => return None,
                    };
                    let keys = keys.rsplit(':').next()?.replace('>', " ").replace('+', "-");
                    let keys = keys
                        .replace("super-", "cmd-")
                        .replace("command-", "cmd-")
                        .replace("opt-", "alt-")
                        .replace("option-", "alt-");
                    Some(format!("{keys} = {action}"))
                });
                match line.filter(|line| KeyFile::read(line).problems.is_empty()) {
                    Some(line) => coming.file.push_str(&(line + "\n")),
                    None => coming.skipped += 1,
                }
                continue;
            }
            _ => None,
        };
        match taken.filter(|line| read_setting(line).is_ok()) {
            Some(line) => coming.settings.push(line),
            None => coming.skipped += 1,
        }
    }
    coming
}

/// `C-b` as we write it.
fn of_tmux_key(key: &str) -> String {
    let key = key.trim_matches(['"', '\'']);
    let (held, key) = match key.split_at_checked(2) {
        Some(("C-", key)) => ("ctrl-", key),
        Some(("M-", key)) => ("alt-", key),
        _ => ("", key),
    };
    format!("{held}{}", key.to_lowercase())
}

fn of_tmux(text: &str) -> Coming {
    let mut coming = Coming::default();
    let mut prefix = "ctrl-b".to_owned();
    let mut lines = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        let words: Vec<_> = line.split_whitespace().collect();
        match &words[..] {
            ["set" | "set-option", .., "prefix", key] => prefix = of_tmux_key(key),
            ["set" | "set-option", .., "mouse", _] => {}
            ["bind" | "bind-key", rest @ ..] => {
                // Without the prefix, or again without pressing it.
                let bare = rest.contains(&"-n");
                let rest: Vec<_> =
                    rest.iter().copied().skip_while(|word| word.starts_with('-') && word.len() == 2).collect();
                let action = match rest.get(1..).unwrap_or_default() {
                    ["new-window", ..] => Some("project-tab"),
                    ["split-window", rest @ ..] if rest.contains(&"-h") => Some("split-right"),
                    ["split-window", ..] => Some("split-down"),
                    ["select-pane", "-L"] => Some("chat-left"),
                    ["select-pane", "-R"] => Some("chat-right"),
                    ["select-pane", "-U"] => Some("go-up"),
                    ["select-pane", "-D"] => Some("go-down"),
                    ["resize-pane", "-Z"] => Some("fill"),
                    ["resize-pane", "-L" | "-U", ..] => Some("smaller"),
                    ["resize-pane", "-R" | "-D", ..] => Some("larger"),
                    ["next-window"] => Some("next-tab"),
                    ["previous-window"] => Some("previous-tab"),
                    ["kill-window"] => Some("close-project-tab"),
                    ["copy-mode"] => Some("copy-mode"),
                    ["break-pane"] => Some("to-new-tab"),
                    _ => None,
                };
                match action {
                    Some(action) => lines.push((bare, of_tmux_key(rest[0]), action)),
                    None => coming.skipped += 1,
                }
            }
            _ => coming.skipped += 1,
        }
    }
    for (bare, key, action) in lines {
        let line = if bare { format!("{key} = {action}\n") } else { format!("{prefix} {key} = {action}\n") };
        match KeyFile::read(&line).problems.is_empty() {
            true => coming.file.push_str(&line),
            false => coming.skipped += 1,
        }
    }
    coming
}

/// Adds it to what is there: nothing that was there before is lost.
fn take(coming: &Coming, cx: &mut App) -> std::io::Result<()> {
    let fonts = cx.text_system().all_font_names();
    if !KeyFile::read(&coming.file).lines.is_empty() {
        let path = key_file::path();
        let before = std::fs::read_to_string(&path).unwrap_or_default();
        if !before.is_empty() {
            std::fs::write(path.with_extension("conf.before"), &before)?;
        }
        let end = if before.is_empty() || before.ends_with('\n') { "" } else { "\n" };
        // The mode at the end of what was there is not to go on.
        std::fs::write(&path, format!("{before}{end}\n[keys]\n# Brought over\n{}", coming.file))?;
    }
    for line in &coming.settings {
        // One that is not on this computer would leave the terminal with whatever stands in.
        match line.strip_prefix("terminal-font = ") {
            Some(font) => {
                if let Some(font) = crate::bringing::known_font(font, &fonts) {
                    set(&format!("terminal-font {font}"), cx).ok();
                }
            }
            None => drop(set(line, cx)),
        }
    }
    Prefs::change(cx, |prefs| prefs.keys.extend(coming.keys.iter().map(|(id, keys)| ((*id).to_owned(), keys.clone()))));
    keys::apply(cx);
    Ok(())
}

impl Workspace {
    pub fn edit_settings_file(&mut self, cx: &mut Context<Self>) {
        let path = path();
        if !path.exists()
            && let Err(error) = std::fs::write(&path, template(cx.global::<Prefs>()))
        {
            return self.show_toast(format!("Could not make the file: {error}"), cx);
        }
        crate::changes::open_file(&path, None, cx);
    }

    pub fn save_setup(&mut self, cx: &mut Context<Self>) {
        let file = std::fs::read_to_string(key_file::path()).unwrap_or_default();
        let text = whole(cx.global::<Prefs>(), &file);
        let home = std::env::home_dir().unwrap_or_default();
        let place = [home.join("Desktop"), home].into_iter().find(|place| place.is_dir()).unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&place, Some("setup.tive.conf"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else { return };
            let said = match std::fs::write(&path, text) {
                Ok(()) => "Saved. Whoever you give it to can bring it over in Settings, Shortcuts".to_owned(),
                Err(error) => format!("Could not save it: {error}"),
            };
            this.update(cx, |this, cx| this.show_toast(said, cx)).ok();
        })
        .detach();
    }

    pub fn take_setup(&mut self, coming: &Coming, cx: &mut Context<Self>) {
        // The bridge has the colors, for all devices.
        if let Some((name, text)) = &coming.look {
            self.request(json!({"type": "look_import", "name": format!("{name}.conf"), "text": text}), cx);
        }
        for (dark, name) in &coming.themes {
            self.request(json!({"type": "look_use", "name": name, "dark": dark}), cx);
        }
        let said = match take(coming, cx) {
            Ok(()) => "Brought over".to_owned(),
            Err(error) => format!("Could not bring it over: {error}"),
        };
        self.show_toast(said, cx);
    }

    pub fn choose_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Bring over".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            this.update_in(cx, |this, window, cx| this.bring_setup(&path, window, cx)).ok();
        })
        .detach();
    }

    pub fn bring_setup(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let coming = crate::bringing::read(path);
        if coming.is_empty() {
            return self.show_toast("There is nothing in it that Tive could use".into(), cx);
        }
        let mut detail = format!("{}.", coming.sum());
        if coming.skipped > 0 {
            detail += &format!(" {} more mean nothing here.", coming.skipped);
        }
        let careful = coming.careful();
        if !careful.is_empty() {
            detail += &format!("\n\nLook at these first, if it is from someone else:\n{}", careful.join("\n"));
        }
        let asked =
            window.prompt(PromptLevel::Info, "Bring this setup over?", Some(&detail), &["Bring over", "Cancel"], cx);
        cx.spawn(async move |this, cx| {
            if asked.await != Ok(0) {
                return;
            }
            this.update(cx, |this, cx| {
                this.take_setup(&coming, cx);
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reference_is_what_the_tables_say() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/REFERENCE.md");
        if std::env::var_os("TIVE_WRITE_DOCS").is_some() {
            std::fs::write(&path, reference()).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
        assert!(
            have == reference(),
            "docs/REFERENCE.md is old: TIVE_WRITE_DOCS=1 cargo test -p tive-desktop reference"
        );
    }

    /// What the guide shows has to work.
    #[test]
    fn the_examples_of_the_guide_are_right() {
        let guide = include_str!("../../../docs/GUIDE.md").replace("\r\n", "\n");
        let examples: Vec<_> = guide.split("```conf\n").skip(1).filter_map(|rest| rest.split("```").next()).collect();
        let [keys, settings] = examples[..] else { panic!("one of keys and one of settings") };
        let file = KeyFile::read(keys);
        assert!(file.problems.is_empty() && file.lines.len() > 8, "{:?}", file.problems);
        let (set, problems) = read(settings);
        assert!(problems.is_empty() && set.len() > 3, "{problems:?}");
        for action in guide.lines().filter_map(|line| line.strip_prefix("tive action ")) {
            let action = action.split('#').next().unwrap_or_default();
            assert!(crate::actions::named(action).is_ok(), "{action}");
        }
    }

    #[test]
    fn settings_are_read_and_mistakes_have_their_line() {
        let (set, problems) = read(
            "# mine\ntext-size = 15 # larger\ncolour = teal\nterminal-cursor = line\n\ntext-sise = 3\ntext-size = 200\nfocus-follows = maybe\n",
        );
        assert_eq!(
            (&set["textSize"], &set["accent"], &set["terminalCursor"]),
            (&json!(15.0), &json!(6), &json!("beam"))
        );
        let starts: Vec<_> = problems.iter().map(|problem| &problem[..6]).collect();
        assert_eq!(starts, ["Line 6", "Line 7", "Line 8"]);
        assert!(problems[0].contains("did you mean text-size"), "{}", problems[0]);
    }

    #[test]
    fn every_setting_is_one_of_the_app_and_comes_back_as_written() {
        let all = json!(Prefs::default());
        for one in SETTINGS {
            assert!(!all[one.key].is_null(), "{}", one.name);
            let line = format!("{} = {}", one.name, written(one, &all[one.key]));
            let (key, value) = read_setting(&line).unwrap();
            let mut changed = all.clone();
            changed[key] = value;
            assert_eq!(json!(serde_json::from_value::<Prefs>(changed).unwrap()), all, "{line}");
        }
        assert!(read(&template(&Prefs::default())).0.is_empty());
    }

    #[test]
    fn the_file_goes_first_and_what_was_chosen_is_kept() {
        let (set, _) = read("text-size = 20\n");
        let chosen = [("textSize".to_owned(), json!(13.0))].into_iter().collect();
        let file = Overrides { set, chosen, ..Overrides::default() };
        let used = file.over(&Prefs { text_size: 13., ..Prefs::default() });
        assert_eq!(used.text_size, 20.);
        assert_eq!(file.under(&used)["textSize"], 13.0);
    }

    #[test]
    fn a_setup_goes_out_and_comes_in_as_it_was() {
        let mut prefs = Prefs { text_size: 16., terminals_copy: true, ..Prefs::default() };
        prefs.keys.insert("rename".into(), String::new());
        let text = whole(&prefs, "ctrl-b t = run make\n");
        let coming = coming(&text);
        assert_eq!(coming.settings, ["text-size = 16", "terminals-copy = on"]);
        assert_eq!(coming.keys, [("rename", String::new())]);
        assert_eq!((coming.file.as_str(), coming.skipped), ("ctrl-b t = run make\n", 0));
        // Someone else may have written it.
        assert_eq!(coming.careful().len(), 2);
    }

    #[test]
    fn ghostty_and_tmux_are_understood() {
        let ghostty = coming(
            "font-family = JetBrains Mono\nfont-size = 14\ncursor-style = bar\nkeybind = ctrl+a>c=new_tab\nkeybind = super+shift+e=equalize_splits\nwindow-padding-x = 4\n",
        );
        assert_eq!(
            ghostty.settings,
            ["terminal-font = JetBrains Mono", "terminal-larger = 2", "terminal-cursor = line"]
        );
        assert_eq!((ghostty.file.as_str(), ghostty.skipped), ("ctrl-a c = project-tab\ncmd-shift-e = even\n", 1));
        let tmux = coming(
            "set -g prefix C-a\nunbind C-b\nbind | split-window -h\nbind -r h select-pane -L\nbind -n M-z resize-pane -Z\n",
        );
        assert_eq!(tmux.file, "ctrl-a | = split-right\nctrl-a h = chat-left\nalt-z = fill\n");
        assert_eq!(tmux.skipped, 1);
    }
}
