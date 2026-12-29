//! Everything one can do in the app, by its name: for the list of commands, the
//! keys in a file, `tive action`, and agents. Those of `keys.rs` need nothing
//! more; those here want to be told something, such as which tab.

use gpui::{Action, Context, NoAction, Window};
use serde_json::{Value, json};
use tive_core::layout::Side;

use crate::blocks::Block;
use crate::key_file::KeyFile;
use crate::keys::{self, SHORTCUTS};
use crate::panel::Tool;
use crate::prefs::Prefs;
use crate::setup;
use crate::workspace::Workspace;

/// One of these, with what was said after its name.
#[derive(Clone, PartialEq, Debug, serde::Deserialize, Action)]
#[action(namespace = tive, no_json)]
pub struct Told {
    pub id: String,
    pub said: String,
}

pub struct Telling {
    pub id: &'static str,
    pub label: &'static str,
    /// What has to follow the name.
    pub takes: &'static str,
}

pub const TELLINGS: &[Telling] = &[
    Telling { id: "chat", label: "Go to a chat of the list", takes: "its number, from 1" },
    Telling { id: "tab", label: "Go to a tab of the project", takes: "its number, from 1" },
    Telling { id: "run", label: "Run a command in a new terminal", takes: "the command" },
    Telling { id: "type", label: "Type into the terminal in use", takes: "the text; \\n is Return" },
    Telling { id: "say", label: "Put text into the message box", takes: "the text" },
    Telling { id: "page", label: "Open a page", takes: "its address" },
    Telling { id: "file", label: "Open a file", takes: "its path" },
    Telling { id: "plugin", label: "Do something of a plugin", takes: "the plugin and its method" },
    Telling { id: "layout", label: "Open a saved layout", takes: "its name" },
    Telling { id: "mode", label: "Turn on a mode of the keys in the file", takes: "its name" },
    Telling { id: "set", label: "Change a setting", takes: "its name and value, such as text-size 15" },
    Telling {
        id: "resize",
        label: "Make this block larger or smaller",
        takes: "by how many percent, such as 10 or -10",
    },
];

/// What agents may do in the window, once the user has allowed it: it shows and
/// moves things. What speaks for the user, listens, changes what an agent may
/// do or ends something is theirs alone.
const FOR_AGENTS: &[&str] = &[
    "chat-right",
    "chat-left",
    "anywhere",
    "commands",
    "changes",
    "panel",
    "files",
    "browser",
    "plugins",
    "terminal-panel",
    "terminal",
    "go-up",
    "go-down",
    "back",
    "forward",
    "undo-close",
    "project-tab",
    "next-tab",
    "previous-tab",
    "to-new-tab",
    "to-window",
    "fill",
    "float",
    "send-back",
    "even",
    "larger",
    "smaller",
    "swap-left",
    "swap-right",
    "swap-up",
    "swap-down",
    "sidebar",
    "schedules",
    "settings",
    "next",
    "previous",
    "waiting",
    "chat",
    "tab",
    "page",
    "file",
    "resize",
    "overview",
    "list-block",
    "pull-block",
    "chat-menu",
    "tab-menu",
];

#[cfg(test)]
pub fn is_for_agents(id: &str) -> bool {
    FOR_AGENTS.contains(&id)
}

/// The action that some words name, such as `new-chat` or `tab 2`.
pub fn named(words: &str) -> Result<Box<dyn Action>, String> {
    let (id, said) = words.trim().split_once(char::is_whitespace).unwrap_or((words.trim(), ""));
    let said = said.trim();
    if let Some(telling) = TELLINGS.iter().find(|telling| telling.id == id) {
        let is_number = |least: i32| said.trim_end_matches('%').parse::<i32>().is_ok_and(|number| number >= least);
        let fits = match id {
            "chat" | "tab" => is_number(1),
            "resize" => is_number(-90),
            "plugin" => said.split_whitespace().count() == 2,
            "set" => {
                setup::read_setting(said)?;
                true
            }
            _ => !said.is_empty(),
        };
        if !fits {
            return Err(format!("“{id}” needs {}", telling.takes));
        }
        return Ok(Box::new(Told { id: id.to_owned(), said: said.to_owned() }));
    }
    let shortcut = keys::find(id).ok_or_else(|| format!("there is no action “{id}”{}", like(id)))?;
    if !said.is_empty() {
        return Err(format!("“{id}” takes nothing after it"));
    }
    Ok((shortcut.action)())
}

/// What it is called, for people.
pub fn label(words: &str) -> String {
    let (id, said) = words.trim().split_once(char::is_whitespace).unwrap_or((words.trim(), ""));
    match TELLINGS.iter().find(|telling| telling.id == id) {
        // The command, page or name says more than what kind of thing that is.
        Some(_) => {
            let mut words = format!("{id} {said}");
            words[..1].make_ascii_uppercase();
            words
        }
        None => keys::find(id).map_or_else(|| id.to_owned(), |shortcut| shortcut.label.to_owned()),
    }
}

pub fn ids() -> impl Iterator<Item = &'static str> {
    SHORTCUTS.iter().map(|shortcut| shortcut.id).chain(TELLINGS.iter().map(|telling| telling.id))
}

/// How the actions are called that are most like a word.
pub fn like(word: &str) -> String {
    let close = ids().filter(|id| {
        let part = word.get(..4.min(word.len())).unwrap_or(word);
        !word.is_empty() && (id.contains(word) || word.contains(id) || (part.len() > 2 && id.contains(part)))
    });
    let close: Vec<_> = close.take(3).collect();
    if close.is_empty() { String::new() } else { format!("; did you mean {}?", close.join(" or ")) }
}

/// Where the keys of an action are from.
pub fn keys_of(id: &str, prefs: &Prefs, file: &KeyFile) -> Vec<(String, String)> {
    let mut all = Vec::new();
    if let Some(shortcut) = keys::find(id) {
        let keys = shortcut.keys(prefs);
        if !keys.is_empty() && !file.takes(&keys) {
            let from = if prefs.keys.contains_key(id) { "changed in Settings" } else { "usual" };
            all.push((shortcut.display(prefs), from.to_owned()));
        }
    }
    all.extend(file.keys_of(id).map(|(keys, line)| (keys, format!("keys.conf, line {line}"))));
    all
}

/// All of them for `tive action list`.
fn listed(prefs: &Prefs, file: &KeyFile) -> Value {
    let one = |id: &'static str, label: &str, takes: &str| {
        let keys = keys_of(id, prefs, file);
        let keys: Vec<_> = keys.into_iter().map(|(keys, from)| json!({"keys": keys, "from": from})).collect();
        json!({"id": id, "label": label, "takes": takes, "keys": keys, "agents": FOR_AGENTS.contains(&id)})
    };
    let plain = SHORTCUTS.iter().map(|shortcut| one(shortcut.id, shortcut.label, ""));
    plain.chain(TELLINGS.iter().map(|telling| one(telling.id, telling.label, telling.takes))).collect()
}

impl Workspace {
    /// `tive action`, by way of the bridge, which has asked the user if an agent wants it.
    pub fn action_asked(&mut self, ask: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let words = ask["action"].as_str().unwrap_or_default();
        let id = words.split_whitespace().next().unwrap_or_default();
        let done = match () {
            () if words.is_empty() => {
                let file = cx.try_global::<KeyFile>().cloned().unwrap_or_default();
                Ok(json!({"actions": listed(cx.global::<Prefs>(), &file)}))
            }
            () if ask["byAgent"] == true && !FOR_AGENTS.contains(&id) => match named(words) {
                Ok(_) => Err(format!("“{id}” is for the user alone")),
                Err(why) => Err(why),
            },
            () => named(words).map(|action| {
                // After this, as the window is busy with us now.
                window.dispatch_action(action, cx);
                json!({"done": label(words)})
            }),
        };
        let mut frame = json!({"type": "app_answer", "from": ask["from"], "id": ask["id"]});
        match done {
            Ok(answer) => frame["answer"] = answer,
            Err(why) => frame["error"] = why.into(),
        }
        self.request_home(frame);
    }

    pub fn do_told(&mut self, Told { id, said }: &Told, window: &mut Window, cx: &mut Context<Self>) {
        let number = said.trim_end_matches('%').parse::<i32>().unwrap_or(0);
        match &**id {
            "chat" => match self.listed_chats(cx).get(number as usize - 1).cloned() {
                Some(sid) => self.open(&sid, window, cx),
                None => self.show_toast(format!("There is no chat {number}"), cx),
            },
            "tab" if number as usize <= self.blocks.layout.tabs().len() => {
                self.show_tab(number as usize - 1, window, cx)
            }
            "tab" => self.show_toast(format!("There is no tab {number}"), cx),
            "run" => self.run_beside(said, cx),
            "type" => match self.typed_shell(window, cx) {
                Some(shell) => {
                    let text = said.replace("\\n", "\r").replace("\\e", "\u{1b}").replace("\\t", "\t");
                    self.request_home(json!({"type": "terminal_input", "terminal": shell, "data": text}));
                }
                None => self.show_toast("Open a terminal first".into(), cx),
            },
            "plugin" => {
                if let Some((plugin, method)) = said.split_once(char::is_whitespace) {
                    self.call_plugin(plugin, method.trim(), cx);
                }
            }
            "say" => self.compose(said, window, cx),
            "page" => {
                // As typed into the field, where nobody writes the start of it.
                let Some(address) = crate::browser::address(said) else {
                    return self.show_toast(format!("“{said}” is no address"), cx);
                };
                if !self.shows_tool(Tool::Browser) {
                    self.show_tool(Tool::Browser, window, cx);
                }
                self.visit(&address, window, cx);
            }
            "file" => self.open_path(said, window, cx),
            "mode" => {
                let is_there = cx.try_global::<KeyFile>().is_some_and(|file| file.has_mode(said));
                if !is_there {
                    return self.show_toast(format!("There is no mode “{said}” in keys.conf"), cx);
                }
                self.mode = Some(said.clone());
                self.composer.iter().for_each(|composer| composer.blur());
                cx.notify();
            }
            "set" => match setup::set(said, cx) {
                Ok(()) => cx.refresh_windows(),
                Err(why) => self.show_toast(why, cx),
            },
            "layout" => self.about_saved("tab_use", said, cx),
            "resize" => self.resize_block(number as f32 / 100., window, cx),
            _ => {}
        }
    }

    /// The terminal that is typed in, or else the one in sight.
    fn typed_shell(&self, window: &Window, cx: &Context<Self>) -> Option<String> {
        self.shell_in_use(window, cx).or_else(|| self.shown_in_tool(cx)).or_else(|| {
            let shown = self.blocks.layout.places(self.blocks.room()).0;
            shown.iter().find_map(|stack| match Block::parse(stack.shown()) {
                Some(Block::Shell(shell)) => Some(shell),
                _ => None,
            })
        })
    }

    pub fn run_beside(&mut self, command: &str, cx: &mut Context<Self>) {
        self.place_next_shell(None, Some(Side::Right));
        self.command("terminal_new", json!({"run": command}), cx);
    }
}

/// Nobody has these keys any more.
pub fn nothing() -> Box<dyn Action> {
    Box::new(NoAction)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lead_to_actions_and_mistakes_are_told() {
        assert!(named("new-chat").is_ok() && named("tab 2").is_ok() && named("run npm test -- --watch").is_ok());
        assert!(named("resize -10").is_ok() && named("resize 10%").is_ok());
        for (words, why) in [
            ("tab", "its number"),
            ("tab zero", "its number"),
            ("chat 0", "its number"),
            ("run", "the command"),
            ("plugin board", "its method"),
            ("new-chat now", "nothing after"),
            ("new-cat", "did you mean new-chat"),
        ] {
            let said = named(words).err().unwrap();
            assert!(said.contains(why), "{words}: {said}");
        }
    }

    #[test]
    fn every_name_is_there_once_and_agents_get_none_that_speaks_for_the_user() {
        let mut all: Vec<_> = ids().collect();
        assert!(FOR_AGENTS.iter().all(|id| all.contains(id)));
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count);
        let own = [
            "access", "voice", "talk", "type", "run", "say", "stop", "compact", "parallel", "layout", "computer",
            "compare",
        ];
        assert!(own.iter().all(|id| !FOR_AGENTS.contains(id)));
    }

    #[test]
    fn it_is_told_where_keys_are_from() {
        let mut prefs = Prefs::default();
        prefs.keys.insert("rename".into(), "ctrl-cmd-r".into());
        let file = KeyFile::read("ctrl-b c = new-chat\nctrl-b 2 = tab 2\nctrl-cmd-r = none\n");
        let from = |id: &str| keys_of(id, &prefs, &file).into_iter().map(|(_, from)| from).collect::<Vec<_>>();
        assert_eq!(from("new-chat"), ["usual", "keys.conf, line 1"]);
        assert_eq!(from("tab"), ["keys.conf, line 2"]);
        assert!(from("rename").is_empty());
    }
}
