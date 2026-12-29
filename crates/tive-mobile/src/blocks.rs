//! What is open in the project of the open chat, tab by tab as on a computer.
//! A phone shows one of them at a time, or two where there is room.

use serde_json::{Value, json};
use tive_core::layout::{Layout, Tab};
use tive_core::replica::{Block, BlockState, Replica, Shell};

/// What every project has, and a computer shows as one block each.
const TOOLS: [(&str, &str, &str); 5] = [
    ("changes", "Changes", "changes"),
    ("files", "Files", "folder"),
    ("browser", "Browser", "globe"),
    ("terminal", "Terminals", "terminal"),
    ("plugins", "Plugins", "puzzle"),
];

/// Whether this frame for the app is a reason to look again.
pub fn may_change(update: &Value) -> bool {
    matches!(update["t"].as_str(), Some("terminals" | "views" | "pages" | "sessions" | "meta" | "reset"))
}

fn state(block: &Block) -> &'static str {
    match block.state {
        BlockState::Working => "working",
        BlockState::Waiting => "waiting",
        BlockState::Done => "done",
        BlockState::Failed => "failed",
        BlockState::Open => "open",
    }
}

fn shell(shell: &Shell) -> Value {
    // A shell of the user has nothing to wait for.
    let state = if shell.job.is_some() { state(&Block::of_shell(shell)) } else { "open" };
    json!({"id": format!("terminal:{}", shell.id), "kind": "terminal", "title": shell.label(), "icon": "terminal",
        "state": state, "rang": shell.rang})
}

/// One of a layout, by what a layout calls it. None if it is gone.
fn known(replica: &Replica, folder: &str, id: &str) -> Option<Value> {
    if let Some((id, title, icon)) = TOOLS.iter().find(|(tool, ..)| *tool == id) {
        return Some(json!({"id": id, "kind": "tool", "title": title, "icon": icon, "state": "open"}));
    }
    let (kind, key) = id.split_once(':')?;
    match kind {
        "chat" => {
            let title = replica.sessions.iter().find(|row| Some(&row.sid) == replica.open.as_ref());
            let title = title.map_or_else(|| "Chat".to_owned(), |row| row.title().to_owned());
            Some(json!({"id": id, "kind": "chat", "title": title, "icon": "chat", "state": "open"}))
        }
        "terminal" => replica.terminals.iter().find(|shell| shell.id == key).map(shell),
        "view" => {
            let view = replica.views.iter().find(|view| view.id == key)?;
            Some(json!({"id": id, "kind": "view", "title": view.title, "icon": "puzzle",
                "state": if view.state.is_empty() { "open" } else { &*view.state }}))
        }
        // Only the computer that has it knows what it shows.
        "page" => {
            let title = replica.pages.iter().find(|page| page.id == key && page.folder == folder);
            let title = title.map_or("Web page on your computer", |page| &*page.title);
            Some(json!({"id": id, "kind": "page", "title": title, "icon": "globe", "state": "open"}))
        }
        _ => None,
    }
}

fn tab(replica: &Replica, folder: &str, tab: &Tab) -> Value {
    let blocks = tab.blocks().into_iter().filter_map(|id| {
        let mut block = known(replica, folder, &id)?;
        block["floats"] = tab.floats(&id).into();
        block["fills"] = (tab.zoomed() == Some(&id)).into();
        Some(block)
    });
    json!({"name": tab.name, "blocks": blocks.collect::<Vec<_>>()})
}

/// Everything open in the project of the open chat: `tabs` as on a computer, and
/// `loose`, which is in none of them.
pub fn open(replica: &Replica) -> Value {
    let Some(folder) = replica.meta.cwd.as_deref() else { return json!({"t": "layout", "tabs": [], "loose": []}) };
    let kept = replica.layouts.iter().find(|one| one["folder"] == folder);
    let layout: Option<Layout> = kept.and_then(|kept| serde_json::from_value(kept["layout"].clone()).ok());
    let layout = layout.unwrap_or_default();
    let tabs: Vec<_> = layout.tabs().iter().map(|one| tab(replica, folder, one)).collect();
    let mut loose: Vec<_> =
        replica.shells().filter(|one| !layout.has(&format!("terminal:{}", one.id))).map(shell).collect();
    let views =
        replica.views.iter().filter(|view| view.folder == folder || (view.by.is_some() && view.by == replica.open));
    let views = views.map(|view| format!("view:{}", view.id)).filter(|id| !layout.has(id));
    loose.extend(views.filter_map(|id| known(replica, folder, &id)));
    let pages = replica.pages.iter().filter(|page| page.folder == folder);
    loose.extend(pages.map(|page| {
        let title = if page.title.is_empty() { &page.address } else { &page.title };
        json!({"id": format!("live:{}", page.id), "kind": "live", "title": title, "icon": "globe", "state": "open"})
    }));
    // Chats of the same project that have something to say.
    let others = replica.sessions.iter().filter(|row| {
        let is_here = row.cwd.as_deref() == Some(folder) || row.project.as_deref() == Some(folder);
        is_here && Some(&row.sid) != replica.open.as_ref() && !row.archived && (row.busy || row.blocked || row.unread)
    });
    loose.extend(others.take(12).map(|row| {
        let state = if row.blocked {
            "waiting"
        } else if row.busy {
            "working"
        } else {
            "done"
        };
        json!({"id": format!("sid:{}", row.sid), "kind": "sid", "title": row.title(),
            "icon": format!("agent-{}", if row.agent.is_empty() { "pi" } else { &row.agent }), "state": state})
    }));
    json!({"t": "layout", "folder": folder, "active": layout.active(), "tabs": tabs, "loose": loose,
        "arranges": replica.layouts_known})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_open_comes_tab_by_tab_and_the_rest_after() {
        let mut replica = Replica::default();
        let layout = json!({"tabs": [
            {"name": "Work", "tiled": {"split": {"across": true, "ratio": 0.5,
                "first": {"stack": {"blocks": ["chat:0"], "chosen": 0}},
                "second": {"stack": {"blocks": ["terminal:t1", "changes", "terminal:gone"], "chosen": 0}}}}},
            {"name": "", "layers": [{"id": 1, "bounds": {"x": 0.1, "y": 0.1, "w": 0.5, "h": 0.5},
                "node": {"stack": {"blocks": ["view:v"], "chosen": 0}}}], "made": 1}], "active": 1});
        for frame in [
            json!({"type": "sessions", "sessions": [{"sid": "s", "name": "Fix it", "cwd": "/w"},
                {"sid": "o", "name": "Other", "cwd": "/w", "blocked": true}, {"sid": "q", "name": "Quiet", "cwd": "/w"}]}),
            json!({"type": "layouts", "layouts": [{"folder": "/w", "rev": 1, "layout": layout}]}),
            json!({"type": "terminals", "terminals": [{"id": "t1", "folder": "/w", "number": 1, "name": "Server"},
                {"id": "t2", "folder": "/w", "number": 2}, {"id": "t3", "folder": "/else", "number": 1}]}),
            json!({"type": "views", "views": [{"id": "v", "plugin": "p", "title": "Board", "folder": "/w"}]}),
        ] {
            replica.apply(frame);
        }
        replica.open("s");
        let open = open(&replica);
        let titles = |blocks: &Value| -> Vec<String> {
            blocks.as_array().unwrap().iter().map(|one| one["title"].as_str().unwrap().to_owned()).collect()
        };
        assert_eq!((open["active"].as_u64(), open["arranges"].as_bool()), (Some(1), Some(true)));
        assert_eq!(titles(&open["tabs"][0]["blocks"]), ["Fix it", "Server", "Changes"], "what is gone is left out");
        assert_eq!(
            (&open["tabs"][1]["blocks"][0]["floats"], &open["tabs"][0]["blocks"][1]["floats"]),
            (&json!(true), &json!(false))
        );
        assert_eq!(titles(&open["loose"]), ["Terminal 2", "Other"]);
        assert_eq!(open["loose"][1]["state"], "waiting");
    }
}
