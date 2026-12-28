//! Keys in a file, `~/.tivecode/keys.conf`: one line for each, also several in
//! a row, as in tmux. It is read again as soon as it is saved, and what is wrong
//! in it is told with its line. Whatever is in it goes before the settings.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use gpui::{
    AnyElement, App, Context, Global, KeyBinding, KeyBindingContextPredicate, Keystroke, Window, div, prelude::*, px,
};

use crate::glass::{Glass, Material as _};
use crate::keys::{self, SHORTCUTS};
use crate::theme::Theme;
use crate::workspace::Workspace;

/// How often it is looked whether the file changed.
const LOOK: Duration = Duration::from_millis(800);

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    keys: Vec<Keystroke>,
    /// None takes the keys away from whatever had them.
    action: Option<&'static str>,
    /// Only there, such as `Terminal`.
    place: Option<String>,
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

/// How the actions are called that are most like a word.
fn like(word: &str) -> String {
    let close = SHORTCUTS.iter().map(|shortcut| shortcut.id).filter(|id| {
        let part = word.get(..4.min(word.len())).unwrap_or(word);
        id.contains(word) || word.contains(id) || (part.len() > 2 && id.contains(part))
    });
    let close: Vec<_> = close.take(3).collect();
    if close.is_empty() { String::new() } else { format!("; did you mean {}?", close.join(" or ")) }
}

fn read_line(line: &str) -> Result<Option<Line>, String> {
    // A comment, but not `ctrl-#`.
    let line = line.split(" #").next().unwrap_or_default().trim();
    if line.is_empty() || line.starts_with('#') {
        return Ok(None);
    }
    let (keys, action) = line.rsplit_once(" = ").or_else(|| line.rsplit_once('=')).ok_or("it needs keys = action")?;
    let (action, place) = match action.trim().split_once(" in ") {
        Some((action, place)) => (action.trim(), Some(place.trim())),
        None => (action.trim(), None),
    };
    let place = place.map(|place| match &*place.to_lowercase() {
        "terminal" => Ok("Terminal".to_owned()),
        "page" | "browser" => Ok("Page".to_owned()),
        other => Err(format!("there is no place “{other}”; there is terminal and browser")),
    });
    let action = match action {
        "none" => None,
        id => Some(keys::find(id).ok_or_else(|| format!("there is no action “{id}”{}", like(id)))?.id),
    };
    let strokes = keys.split_whitespace().map(|key| {
        let key = if cfg!(mac) { key.to_owned() } else { key.replace("cmd", "ctrl") };
        Keystroke::parse_with_os(&key, keys::HERE).map_err(|_| format!("“{key}” is no key"))
    });
    let keys = strokes.collect::<Result<Vec<_>, _>>()?;
    let Some(first) = keys.first() else { return Err("it needs keys before the =".into()) };
    let held = first.modifiers;
    let is_function_key = first.key.len() > 1 && first.key.starts_with('f') && first.key[1..].parse::<u8>().is_ok();
    if !(held.platform || held.control || held.alt || is_function_key) {
        return Err(format!("“{}” alone could not be typed any more; begin with ctrl-, alt- or cmd-", first.key));
    }
    Ok(Some(Line { keys, action, place: place.transpose()? }))
}

impl KeyFile {
    fn read(text: &str) -> Self {
        let mut file = Self::default();
        for (at, line) in text.lines().enumerate() {
            match read_line(line) {
                Ok(line) => file.lines.extend(line),
                Err(why) => file.problems.push(format!("Line {}: {why}", at + 1)),
            }
        }
        // One that is the start of another would have to wait each time.
        for line in &file.lines {
            let is_start = |other: &Line| other.keys.len() > line.keys.len() && other.keys.starts_with(&line.keys);
            if line.action.is_some() && file.lines.iter().any(is_start) {
                let shown: Vec<_> = line.keys.iter().map(|key| key.unparse(keys::HERE)).collect();
                file.problems
                    .push(format!("{} is also the start of other keys, so it waits for a second", shown.join(" ")));
            }
        }
        file
    }

    fn load() -> Self {
        let changed = std::fs::metadata(path()).and_then(|meta| meta.modified()).ok();
        let text = std::fs::read_to_string(path()).unwrap_or_default();
        Self { changed, ..Self::read(&text) }
    }

    /// What can follow these keys: the next one, and what it does.
    fn after(&self, pressed: &[Keystroke]) -> Vec<(String, String)> {
        let follows = |line: &&Line| line.keys.len() > pressed.len() && line.keys.starts_with(pressed);
        let next = self.lines.iter().filter(follows).filter_map(|line| {
            let label = keys::find(line.action?)?.label;
            let rest: Vec<_> = line.keys[pressed.len()..].iter().map(keys::printed).collect();
            Some((rest.join(" "), label.to_owned()))
        });
        next.collect()
    }
}

/// Binds what is in the file, after all else, as the last one goes first.
pub fn bind(cx: &mut App) {
    let Some(file) = cx.try_global::<KeyFile>().cloned() else { return };
    let bindings = file.lines.iter().filter_map(|line| {
        let keys: Vec<_> = line.keys.iter().map(|key| key.unparse(keys::HERE)).collect();
        let action =
            line.action.map_or_else(|| Box::new(gpui::NoAction) as Box<_>, |id| (keys::find(id).unwrap().action)());
        let place = line.place.as_deref().and_then(|place| KeyBindingContextPredicate::parse(place).ok());
        KeyBinding::load(&keys.join(" "), action, place.map(Into::into), false, None, cx).ok()
    });
    let bindings: Vec<_> = bindings.collect();
    cx.bind_keys(bindings);
}

/// Reads the file now and whenever it changes.
pub fn follow(cx: &mut App) {
    cx.set_global(KeyFile::load());
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(LOOK).await;
            let now = std::fs::metadata(path()).and_then(|meta| meta.modified()).ok();
            cx.update(|cx| {
                if cx.global::<KeyFile>().changed != now {
                    cx.set_global(KeyFile::load());
                    keys::apply(cx);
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
         # For example, as in tmux:\n#\n#   ctrl-b c = project-tab\n#   ctrl-b % = split-right\n#   ctrl-b z = fill\n#\n# All actions:\n#\n",
    );
    for shortcut in SHORTCUTS {
        text.push_str(&format!("#   {:<20} {}\n", shortcut.id, shortcut.label));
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
        let pressed = window.pending_input_keystrokes()?;
        let next = cx.try_global::<KeyFile>()?.after(pressed);
        if next.is_empty() {
            return None;
        }
        let shown: Vec<_> = pressed.iter().map(keys::printed).collect();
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
            .text_size(px(12.5))
            .child(div().pb(px(8.)).text_color(theme.faint).child(format!("{} …", shown.join(" "))))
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
        assert_eq!((file.lines[0].action, file.lines[0].keys.len()), (Some("project-tab"), 2));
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
    fn a_start_of_others_is_told() {
        assert_eq!(KeyFile::read("ctrl-b = new-chat\nctrl-b c = files\n").problems.len(), 1);
    }
}
