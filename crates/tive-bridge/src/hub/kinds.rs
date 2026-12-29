//! What each kind of block can do. One table, which says it to people, agents,
//! apps and plugins alike. A method is a name for a frame that exists anyway, so
//! whoever calls it may do as much as with that frame, and is asked the same.

use serde_json::{Value, json};

use super::text_of;

/// Something a block does when it is asked to.
pub(super) struct Method {
    pub name: &'static str,
    pub about: &'static str,
    /// What it takes, and what that is.
    pub params: &'static [(&'static str, &'static str)],
    /// The frame that does it, and what the block is called in it.
    frame: (&'static str, &'static str),
    /// What the frame says besides.
    fixed: &'static [(&'static str, &'static str)],
}

pub(super) struct Kind {
    pub name: &'static str,
    pub about: &'static str,
    pub icon: &'static str,
    /// There is one in every project, which is called like its kind.
    pub is_tool: bool,
    /// There is nothing of it to see. It goes on, and can be ended.
    pub is_quiet: bool,
    pub methods: &'static [Method],
    /// What `events_follow` tells of it.
    pub events: &'static [&'static str],
}

const fn method(
    name: &'static str,
    about: &'static str,
    params: &'static [(&'static str, &'static str)],
    frame: (&'static str, &'static str),
) -> Method {
    Method { name, about, params, frame, fixed: &[] }
}

const ALWAYS: &[&str] = &["opened", "state", "renamed", "closed"];
const CLOSE: Method = method("close", "stops what works, or puts it away", &[], ("block_close", "block"));
const RENAME: Method = method("rename", "gives it another name", &[("name", "the name")], ("rename", "block"));

const KINDS: &[Kind] = &[
    Kind {
        name: "chat",
        about: "a chat with an agent",
        icon: "chat",
        is_tool: false,
        is_quiet: false,
        methods: &[
            method("read", "what it said last", &[], ("block_text", "block")),
            method("tell", "says something to it", &[("text", "what to say")], ("block_tell", "block")),
            RENAME,
            CLOSE,
        ],
        events: ALWAYS,
    },
    Kind {
        name: "terminal",
        about: "a terminal, or a command that runs in one",
        icon: "terminal",
        is_tool: false,
        is_quiet: false,
        methods: &[
            method(
                "read",
                "what it shows and showed",
                &[("lines", "how many from the end; 0 for all"), ("format", "text, ansi or html")],
                ("terminal_text", "terminal"),
            ),
            method("tell", "types a line and presses return", &[("text", "the line")], ("block_tell", "block")),
            method(
                "type",
                "types, and nothing else",
                &[("text", "what to type; \\r is return")],
                ("terminal_type", "terminal"),
            ),
            RENAME,
            Method {
                fixed: &[("undo", "true")],
                ..method("close", "puts it away, to be brought back for a while", &[], ("terminal_close", "terminal"))
            },
            method("end", "ends what runs in it, for good", &[], ("terminal_close", "terminal")),
            method("reopen", "brings it back", &[], ("terminal_reopen", "terminal")),
        ],
        events: ALWAYS,
    },
    Kind {
        name: "page",
        about: "a web page",
        icon: "globe",
        is_tool: false,
        is_quiet: false,
        methods: &[
            Method {
                fixed: &[("lead", "true")],
                ..method("go", "goes to an address", &[("address", "where to")], ("page_keep", "page"))
            },
            RENAME,
            CLOSE,
        ],
        events: ALWAYS,
    },
    Kind {
        name: "view",
        about: "a block of a kind of one's own; it has the methods of that as well",
        icon: "puzzle",
        is_tool: false,
        is_quiet: false,
        methods: &[
            method("read", "what it shows, in words", &[], ("view_text", "view")),
            method("close", "closes it", &[], ("view_close", "view")),
            method("reopen", "brings it back", &[], ("view_reopen", "view")),
        ],
        events: ALWAYS,
    },
    Kind {
        name: "forward",
        about: "a port that leads to another computer",
        icon: "globe",
        is_tool: false,
        is_quiet: true,
        methods: &[CLOSE],
        events: ALWAYS,
    },
    Kind {
        name: "copy",
        about: "files on their way",
        icon: "files",
        is_tool: false,
        is_quiet: true,
        methods: &[CLOSE],
        events: ALWAYS,
    },
    Kind {
        name: "files",
        about: "the files of the project",
        icon: "folder",
        is_tool: true,
        is_quiet: false,
        methods: &[
            method("list", "what is in a folder", &[("path", "from the project")], ("list_files", "")),
            method("read", "a file as text", &[("path", "from the project")], ("read_file", "")),
            method("find", "files by a part of their name", &[("query", "the part")], ("files", "")),
        ],
        events: &[],
    },
    Kind {
        name: "chats",
        about: "the list of all chats",
        icon: "chat",
        is_tool: true,
        is_quiet: false,
        methods: &[
            method("list", "all of them, the latest first", &[], ("list_sessions", "")),
            method("find", "where something was said", &[("query", "what")], ("search", "")),
        ],
        events: &[],
    },
    Kind {
        name: "changes",
        about: "what is not committed, the pull request and its checks",
        icon: "changes",
        is_tool: true,
        is_quiet: false,
        methods: &[
            method("read", "which files changed", &[("scope", "turn for the last turn only")], ("changes", "")),
            method("diff", "what changed in a file", &[("path", "the file")], ("diff", "")),
            method("issues", "the open issues", &[], ("issues", "")),
        ],
        events: &[],
    },
    Kind {
        name: "pull",
        about: "the pull request of the branch, with its checks and what others say",
        icon: "branch",
        is_tool: true,
        is_quiet: false,
        methods: &[
            method("read", "how it stands", &[("number", "another one than that of the branch")], ("pull", "")),
            method("list", "all that are open", &[], ("pulls", "")),
        ],
        events: &[],
    },
    Kind {
        name: "browser",
        about: "web pages behind tabs",
        icon: "globe",
        is_tool: true,
        is_quiet: false,
        methods: &[],
        events: &[],
    },
    Kind {
        name: "plugins",
        about: "the kinds of blocks of one's own",
        icon: "puzzle",
        is_tool: true,
        is_quiet: false,
        methods: &[method("list", "which there are, and what each can do", &[], ("plugins", ""))],
        events: &[],
    },
];

pub(super) fn kind(name: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.name == name)
}

pub(super) fn tools() -> impl Iterator<Item = &'static Kind> {
    KINDS.iter().filter(|kind| kind.is_tool)
}

/// The id of a block without what a layout puts before it.
pub(super) fn bare(id: &str) -> &str {
    match id.split_once(':') {
        Some((name, rest)) if !rest.is_empty() && kind(name).is_some_and(|kind| !kind.is_tool) => rest,
        _ => id,
    }
}

/// What a layout calls a block.
pub(super) fn place(name: &str, id: &str) -> String {
    if kind(name).is_none_or(|kind| kind.is_tool) { id.to_owned() } else { format!("{name}:{id}") }
}

pub(super) fn names() -> impl Iterator<Item = &'static str> {
    KINDS.iter().map(|kind| kind.name)
}

fn say(method: &Method) -> Value {
    let params: serde_json::Map<_, _> =
        method.params.iter().map(|(name, about)| ((*name).to_owned(), (*about).into())).collect();
    json!({"name": method.name, "about": method.about, "params": params})
}

/// All kinds, for whoever wants to offer or describe them.
pub(super) fn wire() -> Value {
    let all = KINDS.iter().map(|kind| {
        json!({"kind": kind.name, "about": kind.about, "icon": kind.icon, "tool": kind.is_tool, "quiet": kind.is_quiet,
            "methods": methods(kind), "events": kind.events})
    });
    all.collect()
}

pub(super) fn methods(kind: &Kind) -> Vec<Value> {
    kind.methods.iter().map(say).collect()
}

/// The frame that does what is asked of a block, or why there is none.
pub(super) fn frame(kind: &Kind, id: &str, name: &str, params: &Value) -> Result<Value, String> {
    let Some(method) = kind.methods.iter().find(|method| method.name == name) else {
        let known: Vec<_> = kind.methods.iter().map(|method| method.name).collect();
        let known = if known.is_empty() { "nothing".into() } else { known.join(", ") };
        return Err(format!("there is no “{name}” for a block of the kind {}; it can {known}", kind.name));
    };
    if let Some(odd) = params
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, _)| key)
        .find(|key| !method.params.iter().any(|(known, _)| known == key))
    {
        let known: Vec<_> = method.params.iter().map(|(name, _)| *name).collect();
        let known = if known.is_empty() { "nothing".into() } else { known.join(", ") };
        return Err(format!("“{name}” does not take “{odd}”; it takes {known}"));
    }
    let mut frame = params.as_object().cloned().map_or_else(|| json!({}), Value::Object);
    frame["type"] = method.frame.0.into();
    if !method.frame.1.is_empty() {
        frame[method.frame.1] = id.into();
    }
    for (key, value) in method.fixed {
        frame[*key] = serde_json::from_str(value).unwrap_or(Value::Null);
    }
    debug_assert!(!text_of(&frame, "type").is_empty());
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_method_is_a_frame_that_exists() {
        let terminal = kind("terminal").unwrap();
        let typed = frame(terminal, "t", "type", &json!({"text": "ls\r"})).unwrap();
        assert_eq!(typed, json!({"type": "terminal_type", "terminal": "t", "text": "ls\r"}));
        assert_eq!(frame(terminal, "t", "close", &Value::Null).unwrap()["undo"], true);
        assert!(frame(terminal, "t", "fly", &json!({})).unwrap_err().contains("it can read, tell"));
        // Nothing gets into the frame that the method does not take.
        assert!(frame(terminal, "t", "read", &json!({"terminal": "other"})).unwrap_err().contains("does not take"));
    }

    #[test]
    fn an_id_is_the_same_with_and_without_its_kind() {
        assert_eq!([bare("terminal:a"), bare("a"), bare("files"), bare("page:")], ["a", "a", "files", "page:"]);
        assert_eq!([place("page", "a"), place("files", "files")], ["page:a", "files"]);
    }
}
