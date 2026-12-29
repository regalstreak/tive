//! What is open in the project of the open chat, tab by tab as on a computer.
//! A phone shows one of them at a time, or two where there is room.

use serde_json::{Value, json};
use tive_core::board::Card;
use tive_core::layout::{Layout, Tab};
use tive_core::replica::{Block, BlockState, Replica, Shell};

/// What every project has, and a computer shows as one block each.
const TOOLS: [(&str, &str, &str); 6] = [
    ("changes", "Changes", "changes"),
    ("pull", "Pull request", "branch"),
    ("files", "Files", "folder"),
    ("browser", "Browser", "globe"),
    ("terminal", "Terminals", "terminal"),
    ("plugins", "Blocks", "puzzle"),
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
        // The bridge knows where it is. An older one does not, only the computer that has it.
        "page" => {
            let card = replica.board.by_id(key);
            let title = replica.pages.iter().find(|page| page.id == key && page.folder == folder);
            let title = card.map(name_of).or_else(|| title.map(|page| page.title.clone()));
            let title = title.filter(|title| !title.is_empty());
            Some(json!({"id": id, "kind": "page", "title": title.unwrap_or_else(|| "Web page on your computer".into()),
                "icon": "globe", "state": "open", "address": card.and_then(|card| card.address.as_ref())}))
        }
        _ => None,
    }
}

fn name_of(card: &Card) -> String {
    let address = card.address.clone().unwrap_or_default();
    if card.title.is_empty() { address } else { card.title.clone() }
}

/// What runs with nothing to see: ports that lead elsewhere, and files on their way.
fn quiet(card: &Card) -> Value {
    let far = card.progress.map(|far| format!(" · {far} %")).unwrap_or_default();
    let icon = if card.kind == "copy" { "folder" } else { "globe" };
    json!({"id": format!("quiet:{}", card.id), "kind": "quiet", "title": format!("{}{far}", card.title), "icon": icon,
        "state": card.state})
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
    let cards = || replica.board.of(folder);
    // Pages that were closed only in the layout, or that an agent keeps, go on there.
    let unseen = cards().filter(|card| card.kind == "page" && !layout.has(&card.place));
    let unseen = unseen.filter(|card| !replica.pages.iter().any(|page| page.id == card.id));
    loose.extend(unseen.filter_map(|card| known(replica, folder, &card.place)));
    loose.extend(cards().filter(|card| matches!(&*card.kind, "forward" | "copy")).map(quiet));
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

    #[test]
    fn what_the_bridge_keeps_is_named_and_can_be_reached() {
        let mut replica = Replica::default();
        let layout = json!({"tabs": [{"name": "", "tiled": {"stack": {"blocks": ["page:a", "page:old", "pull"], "chosen": 0}}}],
            "active": 0});
        for frame in [
            json!({"type": "sessions", "sessions": [{"sid": "s", "name": "Fix it", "cwd": "/w"}]}),
            json!({"type": "layouts", "layouts": [{"folder": "/w", "rev": 1, "layout": layout}]}),
            json!({"type": "board", "blocks": [
                {"id": "a", "place": "page:a", "kind": "page", "title": "Shop", "address": "http://localhost:3000/", "project": "/w"},
                {"id": "b", "place": "page:b", "kind": "page", "address": "https://b.dev/", "project": "/w"},
                {"id": "c", "place": "copy:c", "kind": "copy", "title": "film.mov", "progress": 40, "state": "working", "project": "/w"},
                {"id": "d", "place": "copy:d", "kind": "copy", "title": "other", "project": "/else"}]}),
        ] {
            replica.apply(frame);
        }
        replica.open("s");
        let open = open(&replica);
        let page = &open["tabs"][0]["blocks"][0];
        assert_eq!((&page["title"], &page["address"]), (&json!("Shop"), &json!("http://localhost:3000/")));
        assert_eq!(open["tabs"][0]["blocks"][1]["title"], "Web page on your computer");
        assert_eq!(open["tabs"][0]["blocks"][2]["title"], "Pull request");
        let loose: Vec<_> = open["loose"].as_array().unwrap().iter().map(|one| (&one["id"], &one["title"])).collect();
        assert_eq!(
            loose,
            [(&json!("page:b"), &json!("https://b.dev/")), (&json!("quiet:c"), &json!("film.mov · 40 %"))]
        );
    }
}
