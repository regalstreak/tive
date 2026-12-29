//! Keys in a file, `~/.tivecode/keys.conf`: one line for each, also several in
//! a row, as in tmux, and modes, as in vi. It is read again as soon as it is
//! saved, and what is wrong in it is told with its line. Whatever is in it goes
//! before the settings.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use gpui::{
    AnyElement, App, Context, Global, KeyBinding, KeyBindingContextPredicate, Keystroke, Window, div, prelude::*, px,
};

use crate::actions;
use crate::glass::{Glass, Material as _};
use crate::keys::{self, SHORTCUTS};
use crate::theme::Theme;
use crate::workspace::Workspace;

/// How often it is looked whether the file changed.
const LOOK: Duration = Duration::from_millis(800);

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: usize,
    keys: Vec<Keystroke>,
    /// Its name and what it is told. None takes the keys away from whatever had them.
    action: Option<String>,
    /// Only there, such as `Terminal`.
    place: Option<String>,
    /// Only while this is on.
    mode: Option<String>,
}

/// What is in it, and what is wrong with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyFile {
    pub lines: Vec<Line>,
    pub problems: Vec<String>,
    changed: Option<SystemTime>,
}

impl Global for KeyFile {}

pub fn path() -> PathBuf {
    crate::prefs::path().with_file_name("keys.conf")
}

/// The name in `mode NAME`.
fn mode_of(action: &str) -> Option<&str> {
    action.strip_prefix("mode ").map(str::trim)
}

fn read_line(at: usize, line: &str, mode: &Option<String>) -> Result<Option<Line>, String> {
    // A comment, but not `ctrl-#`.
    let line = line.split(" #").next().unwrap_or_default().trim();
    if line.is_empty() || line.starts_with('#') {
        return Ok(None);
    }
    // The first one, as a command may have more of them.
    let (keys, action) = line.split_once(" = ").or_else(|| line.rsplit_once('=')).ok_or("it needs keys = action")?;
    let (action, place) = match action.trim().rsplit_once(" in ") {
        Some((action, place)) if matches!(place.trim(), "terminal" | "page" | "browser") => {
            (action.trim(), Some(if place.trim() == "terminal" { "Terminal" } else { "Page" }.to_owned()))
        }
        // “run” and the like may have an “in” of their own.
        Some((action, place)) if keys::find(action.trim()).is_some() => {
            return Err(format!("there is no place “{}”; there is terminal and browser", place.trim()));
        }
        _ => (action.trim(), None),
    };
    let action = match action {
        "none" => None,
        words if mode_of(words).is_some() => Some(words.to_owned()),
        words => {
            actions::named(words)?;
            Some(words.to_owned())
        }
    };
    let strokes = keys.split_whitespace().map(|key| {
        let key = if cfg!(mac) { key.to_owned() } else { key.replace("cmd", "ctrl") };
        Keystroke::parse_with_os(&key, keys::HERE).map_err(|_| format!("“{key}” is no key"))
    });
    let keys = strokes.collect::<Result<Vec<_>, _>>()?;
    let Some(first) = keys.first() else { return Err("it needs keys before the =".into()) };
    if mode.is_some() {
        if keys.len() > 1 {
            return Err("in a mode, it is one key at a time".into());
        }
        if first.key == "escape" {
            return Err("escape always ends a mode".into());
        }
        return Ok(Some(Line { at, keys, action, place, mode: mode.clone() }));
    }
    let held = first.modifiers;
    let is_function_key = first.key.len() > 1 && first.key.starts_with('f') && first.key[1..].parse::<u8>().is_ok();
    if !(held.platform || held.control || held.alt || is_function_key) {
        return Err(format!("“{}” alone could not be typed any more; begin with ctrl-, alt- or cmd-", first.key));
    }
    Ok(Some(Line { at, keys, action, place, mode: None }))
}

impl Line {
    pub fn action(&self) -> Option<&str> {
        self.action.as_deref()
    }

    pub fn shown(&self) -> String {
        self.keys.iter().map(keys::printed).collect::<Vec<_>>().join(" ")
    }
}

impl KeyFile {
    pub fn read(text: &str) -> Self {
        let mut file = Self::default();
        let mut mode = None;
        for (at, line) in text.lines().enumerate() {
            if let Some(name) = line.trim().strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
                let name = name.trim();
                mode = (!matches!(name, "" | "keys")).then(|| name.strip_prefix("mode ").unwrap_or(name).to_owned());
                continue;
            }
            match read_line(at + 1, line, &mode) {
                Ok(line) => file.lines.extend(line),
                Err(why) => file.problems.push(format!("Line {}: {why}", at + 1)),
            }
        }
        // One that is the start of another would have to wait each time.
        for line in file.lines.iter().filter(|line| line.mode.is_none()) {
            let is_start = |other: &Line| other.keys.len() > line.keys.len() && other.keys.starts_with(&line.keys);
            if line.action.is_some() && file.lines.iter().any(is_start) {
                let shown: Vec<_> = line.keys.iter().map(|key| key.unparse(keys::HERE)).collect();
                file.problems
                    .push(format!("{} is also the start of other keys, so it waits for a second", shown.join(" ")));
            }
            if let Some(mode) = line.action.as_deref().and_then(mode_of).filter(|mode| !file.has_mode(mode)) {
                file.problems.push(format!("Line {}: there is no mode “{mode}”; begin it with [{mode}]", line.at));
            }
        }
        file
    }

    fn load() -> Self {
        let changed = std::fs::metadata(path()).and_then(|meta| meta.modified()).ok();
        let text = std::fs::read_to_string(path()).unwrap_or_default();
        Self { changed, ..Self::read(&text) }
    }

    pub fn has_mode(&self, mode: &str) -> bool {
        self.lines.iter().any(|line| line.mode.as_deref() == Some(mode))
    }

    /// What a key does in a mode.
    pub fn in_mode(&self, mode: &str, key: &Keystroke) -> Option<&str> {
        let of_mode = self.lines.iter().rev().filter(|line| line.mode.as_deref() == Some(mode));
        let same = |line: &&Line| line.keys[0].key == key.key && line.keys[0].modifiers == key.modifiers;
        of_mode.into_iter().find(same)?.action.as_deref()
    }

    /// Whether these keys, as they are written, are for something else here, or for nobody.
    pub fn takes(&self, keys: &str) -> bool {
        let one = |line: &Line| line.keys.iter().map(|key| key.unparse(keys::HERE)).collect::<Vec<_>>().join(" ");
        self.lines.iter().any(|line| line.mode.is_none() && line.place.is_none() && one(line) == keys)
    }

    /// The keys that an action has here, and in which line.
    pub fn keys_of(&self, id: &str) -> impl Iterator<Item = (String, usize)> {
        let is_it = move |line: &&Line| line.action.as_deref().is_some_and(|words| words.split(' ').next() == Some(id));
        self.lines.iter().filter(is_it).map(|line| {
            let mode = line.mode.as_ref().map(|mode| format!(" in {mode}")).unwrap_or_default();
            (format!("{}{mode}", line.shown()), line.at)
        })
    }

    /// Whether what was pressed, one after the other, is the start of something here or all of it.
    #[cfg_attr(not(mac), allow(dead_code))]
    pub fn begins(&self, pressed: &[Keystroke]) -> bool {
        self.lines.iter().any(|line| line.mode.is_none() && line.keys.starts_with(pressed))
    }

    /// What can follow these keys: the next one, and what it does.
    fn after(&self, pressed: &[Keystroke]) -> Vec<(String, String)> {
        let follows =
            |line: &&Line| line.mode.is_none() && line.keys.len() > pressed.len() && line.keys.starts_with(pressed);
        let next = self.lines.iter().filter(follows).filter_map(|line| {
            let rest: Vec<_> = line.keys[pressed.len()..].iter().map(keys::printed).collect();
            Some((rest.join(" "), actions::label(line.action.as_deref()?)))
        });
        next.collect()
    }

    fn of_mode(&self, mode: &str) -> Vec<(String, String)> {
        let of_mode = self.lines.iter().filter(|line| line.mode.as_deref() == Some(mode));
        let end = ("escape".to_owned(), "Ends it".to_owned());
        of_mode.filter_map(|line| Some((line.shown(), actions::label(line.action.as_deref()?)))).chain([end]).collect()
    }
}

/// Binds what is in the file, after all else, as the last one goes first.
pub fn bind(cx: &mut App) {
    let Some(file) = cx.try_global::<KeyFile>().cloned() else { return };
    let bindings = file.lines.iter().filter(|line| line.mode.is_none()).filter_map(|line| {
        let keys: Vec<_> = line.keys.iter().map(|key| key.unparse(keys::HERE)).collect();
        let action = match line.action.as_deref() {
            None => actions::nothing(),
            Some(words) => match mode_of(words) {
                Some(mode) => Box::new(actions::Told { id: "mode".into(), said: mode.into() }),
                None => actions::named(words).ok()?,
            },
        };
        let place = line.place.as_deref().and_then(|place| KeyBindingContextPredicate::parse(place).ok());
        KeyBinding::load(&keys.join(" "), action, place.map(Into::into), false, None, cx).ok()
    });
    let bindings: Vec<_> = bindings.collect();
    cx.bind_keys(bindings);
}

/// Reads the file now and whenever it changes.
pub fn follow(cx: &mut App) {
    cx.set_global(KeyFile::load());
    crate::mac::keys_first(cx.global::<KeyFile>().clone());
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(LOOK).await;
            let now = std::fs::metadata(path()).and_then(|meta| meta.modified()).ok();
            cx.update(|cx| {
                if cx.global::<KeyFile>().changed != now {
                    cx.set_global(KeyFile::load());
                    keys::apply(cx);
                    crate::mac::keys_first(cx.global::<KeyFile>().clone());
                    cx.refresh_windows();
                }
            });
        }
    })
    .detach();
}

/// What a new file says: how it works, and all actions there are.
fn template() -> String {
    let mut text = String::from(
        "# Keys of Tive. Saved is used: no restart. What is wrong here is told in Settings, Shortcuts.\n#\n\
         #   keys = action               several keys in a row are written with spaces between them\n\
         #   keys = action in terminal   only there\n\
         #   keys = none                 nobody has these keys any more\n#\n\
         # For example, as in tmux:\n#\n#   ctrl-b c = project-tab\n#   ctrl-b % = split-right\n#   ctrl-b z = fill\n\
         #   ctrl-b t = run npm test\n#\n\
         # A mode is on until escape, and has keys of its own:\n#\n#   ctrl-b r = mode resize\n#   [resize]\n\
         #   h = resize -5\n#   l = resize 5\n#   [keys]\n#\n# All actions:\n#\n",
    );
    for shortcut in SHORTCUTS {
        text.push_str(&format!("#   {:<20} {}\n", shortcut.id, shortcut.label));
    }
    text.push_str("#\n# And those that want to be told something:\n#\n");
    for telling in actions::TELLINGS {
        text.push_str(&format!("#   {:<20} {}: {}\n", telling.id, telling.label, telling.takes));
    }
    text
}

impl Workspace {
    pub fn edit_key_file(&mut self, cx: &mut Context<Self>) {
        let path = path();
        if !path.exists()
            && let Err(error) = std::fs::write(&path, template())
        {
            return self.show_toast(format!("Could not make the file: {error}"), cx);
        }
        crate::changes::open_file(&path, None, cx);
    }

    /// After the first of several keys: what can come next.
    pub fn render_key_hints(&self, theme: Theme, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let file = cx.try_global::<KeyFile>()?;
        let (title, next) = match (window.pending_input_keystrokes(), &self.mode) {
            (Some(pressed), _) => {
                let shown: Vec<_> = pressed.iter().map(keys::printed).collect();
                (format!("{} …", shown.join(" ")), file.after(pressed))
            }
            (None, Some(mode)) => (mode.clone(), file.of_mode(mode)),
            (None, None) => return None,
        };
        if next.is_empty() {
            return None;
        }
        let rows = next.into_iter().take(24).map(|(keys, label)| {
            div()
                .w(px(230.))
                .flex()
                .gap(px(10.))
                .child(div().w(px(44.)).flex_none().text_right().text_color(theme.text).child(keys))
                .child(div().min_w_0().truncate().text_color(theme.muted).child(label))
        });
        let list = div().flex().flex_wrap().gap_x(px(14.)).gap_y(px(5.)).children(rows);
        let card = div()
            .max_w(px(780.))
            .px(px(16.))
            .py(px(12.))
            .glass(Glass::Menu, 13., &theme)
            .text_size(crate::ui::words(12.5))
            .child(div().pb(px(8.)).text_color(theme.faint).child(title))
            .child(list);
        Some(div().absolute().left_0().right_0().bottom(px(24.)).flex().justify_center().child(card).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_read_and_mistakes_have_their_line() {
        let text = "# mine\nctrl-b c = project-tab\nctrl-b % = split-right in terminal # as in tmux\n\nctrl-k = none\n\
            x = new-chat\nctrl-j = projcet-tab\nctrl-u\nctrl-y = new-chat in nowhere\n";
        let file = KeyFile::read(text);
        assert_eq!(file.lines.len(), 3);
        assert_eq!((file.lines[0].action.as_deref(), file.lines[0].keys.len()), (Some("project-tab"), 2));
        assert_eq!(file.lines[1].place.as_deref(), Some("Terminal"));
        assert_eq!(file.lines[2].action, None);
        let starts: Vec<_> = file.problems.iter().map(|problem| &problem[..6]).collect();
        assert_eq!(starts, ["Line 6", "Line 7", "Line 8", "Line 9"]);
        assert!(
            file.problems[1].contains("did you mean") && file.problems[1].contains("project"),
            "{}",
            file.problems[1]
        );
        let next = file.after(&file.lines[0].keys[..1]);
        assert_eq!(next.len(), 2);
        assert!(next[0].1.to_lowercase().contains("tab"), "{next:?}");
    }

    #[test]
    fn the_first_file_is_all_comments_and_right() {
        let file = KeyFile::read(&template());
        assert!(file.lines.is_empty() && file.problems.is_empty(), "{:?}", file.problems);
    }

    #[test]
    fn a_mode_has_keys_of_its_own() {
        let text = "ctrl-b r = mode resize\nctrl-b x = mode nothing\n[resize]\nh = resize -5\nl = resize 5\n\
            escape = fill\n[keys]\nctrl-b c = run echo a = b in here\n";
        let file = KeyFile::read(text);
        assert_eq!(file.problems.len(), 2, "{:?}", file.problems);
        assert!(file.problems[0].starts_with("Line 6") && file.problems[1].contains("no mode “nothing”"));
        let key = Keystroke::parse("h").unwrap();
        assert_eq!(file.in_mode("resize", &key), Some("resize -5"));
        assert_eq!(file.in_mode("other", &key), None);
        assert_eq!(file.lines.last().unwrap().action.as_deref(), Some("run echo a = b in here"));
        assert!(file.begins(&[Keystroke::parse("ctrl-b").unwrap()]) && !file.begins(&[key]));
        assert_eq!(file.of_mode("resize").len(), 3);
    }

    #[test]
    fn a_start_of_others_is_told() {
        assert_eq!(KeyFile::read("ctrl-b = new-chat\nctrl-b c = files\n").problems.len(), 1);
    }
}
