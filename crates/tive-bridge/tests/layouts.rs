//! The layout of a project belongs to the bridge: it has a number that goes up
//! with every change, it is written down at once, and every device is told.

use serde_json::{Value, json};
use support::{Bridge, Client};

mod support;

fn folder(bridge: &Bridge) -> String {
    std::fs::canonicalize(bridge.project("a")).unwrap().to_string_lossy().into_owned()
}

fn is_layout(folder: &str, rev: u64) -> impl Fn(&Value) -> bool + '_ {
    move |frame: &Value| frame["type"] == "layout" && frame["folder"] == folder && frame["rev"] == json!(rev)
}

#[test]
fn a_change_goes_up_in_number_and_every_device_hears_it() {
    let bridge = Bridge::start();
    let folder = folder(&bridge);
    let mut mac = bridge.connect();
    let mut phone = bridge.connect();

    let start = mac.mark();
    let seen = phone.mark();
    let round = json!({"type": "layout_set", "folder": folder, "rev": 0,
        "layout": {"tabs": [{"tiled": {"stack": {"blocks": ["chat:0", "files"], "chosen": 0}}}]}});
    mac.send(round);
    let kept = mac.wait(start, "the new layout", is_layout(&folder, 1));
    assert_eq!(kept["layout"]["tabs"][0]["tiled"]["stack"]["blocks"], json!(["chat:0", "files"]));
    // Another device hears of it without asking.
    phone.wait(seen, "the same layout", is_layout(&folder, 1));

    // A change built on the number before it is answered with the one that holds.
    let stale = mac.mark();
    mac.send(json!({"type": "layout_set", "folder": folder, "rev": 0,
        "layout": {"tabs": [{"tiled": {"stack": {"blocks": ["other"], "chosen": 0}}}]}}));
    let answered = mac.wait(stale, "the current layout", is_layout(&folder, 1));
    assert_eq!(answered["layout"]["tabs"][0]["tiled"]["stack"]["blocks"], json!(["chat:0", "files"]));
}

#[test]
fn the_layout_is_written_down_at_once_and_comes_back_after_a_restart() {
    let mut bridge = Bridge::start();
    let folder = folder(&bridge);
    let mut app = bridge.connect();
    let start = app.mark();
    app.send(json!({"type": "layout_set", "folder": folder, "rev": 0,
        "layout": {"tabs": [
            {"name": "work", "tiled": {"stack": {"blocks": ["terminal:t1"], "chosen": 0}}},
            {"name": "logs", "tiled": {"stack": {"blocks": ["page:p1"], "chosen": 0}}}
        ], "active": 1}}));
    app.wait(start, "the layout", is_layout(&folder, 1));

    bridge.restart();
    let mut app = bridge.connect();
    let from = app.mark();
    app.send(json!({"type": "layout", "folder": folder}));
    let kept = app.wait(from, "the kept layout", is_layout(&folder, 1));
    let tabs = kept["layout"]["tabs"].as_array().unwrap();
    assert_eq!((tabs.len(), kept["layout"]["active"].as_u64()), (2, Some(1)));
    assert_eq!(tabs[0]["name"], "work");
    assert_eq!(tabs[1]["tiled"]["stack"]["blocks"], json!(["page:p1"]));
}

#[test]
fn an_op_arranges_the_project_and_listing_changes_nothing() {
    let bridge = Bridge::start();
    let folder = folder(&bridge);
    let mut app = bridge.connect();
    let start = app.mark();
    app.send(json!({"type": "layout_op", "folder": folder, "id": "op1", "op": "open",
        "block": "files", "at": "edge", "side": "right"}));
    let kept = app.wait(start, "the layout", is_layout(&folder, 1));
    assert_eq!(kept["blocks"]["tabs"][0]["blocks"], json!(["files"]));

    // Listing shows what there is and does not go up in number.
    let list = app.mark();
    app.send(json!({"type": "layout_op", "folder": folder, "id": "op2", "op": "list"}));
    let listed = app.wait(list, "the list", is_layout(&folder, 1));
    assert_eq!(listed["blocks"]["stacks"][0]["shown"], "files");

    // A split, a float and a tab, as an agent does them.
    let more = app.mark();
    app.send(json!({"type": "layout_op", "folder": folder, "id": "op3", "op": "split",
        "block": "changes", "anchor": "files", "side": "bottom"}));
    app.wait(more, "the split", is_layout(&folder, 2));
    let more = app.mark();
    app.send(json!({"type": "layout_op", "folder": folder, "id": "op4", "op": "tab_new", "name": "logs"}));
    app.wait(more, "the new tab", is_layout(&folder, 3));

    // Something unknown says so, and does not change the layout.
    let bad = app.mark();
    app.send(json!({"type": "layout_op", "folder": folder, "id": "op5", "op": "nonsense"}));
    let error = app.wait(bad, "an error", |f| f["type"] == "error" && f["cmd"] == "layout_op");
    assert!(error["message"].as_str().unwrap().contains("nonsense"));
}

#[test]
fn a_project_that_was_never_arranged_has_an_empty_layout() {
    let bridge = Bridge::start();
    let mut app: Client = bridge.connect();
    let from = app.mark();
    app.send(json!({"type": "layout", "folder": folder(&bridge)}));
    let kept = app.wait(from, "the empty layout", is_layout(&folder(&bridge), 0));
    assert!(kept["layout"]["tabs"][0]["tiled"].is_null());
}

#[test]
fn a_saved_tab_starts_its_commands_in_another_project() {
    let bridge = Bridge::start();
    let (one, two) = (bridge.project("one"), bridge.project("two"));
    for folder in [&one, &two] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&one);
    let from = app.mark();
    app.send(json!({"type": "terminal_new", "sid": sid, "run": "echo ready; sleep 30", "name": "server"}));
    let terminal = support::text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    for (block, side) in [("files".to_owned(), "left"), (format!("terminal:{terminal}"), "right")] {
        app.send(json!({"type": "layout_op", "sid": sid, "op": "open", "block": block, "at": "edge", "side": side}));
    }
    app.send(json!({"type": "tab_save", "sid": sid, "name": "work"}));
    app.wait(from, "it to be saved", |f| {
        f["type"] == "saved_tabs" && f["tabs"][0]["runs"][0] == "echo ready; sleep 30"
    });
    let from = app.mark();
    app.send(json!({"type": "tab_use", "name": "work", "folder": two}));
    let layout = app.wait(from, "the tab there", |f| {
        f["type"] == "layout" && f["folder"].as_str().is_some_and(|folder| folder.ends_with("two"))
    });
    let blocks = layout["layout"].to_string();
    assert!(blocks.contains("files") && blocks.contains("terminal:") && !blocks.contains(&terminal), "{blocks}");
    app.wait(from, "its server", |f| {
        let all = f["terminals"].as_array().into_iter().flatten();
        f["type"] == "terminals" && all.filter(|one| one["name"] == "server").count() == 2
    });
    let from = app.mark();
    app.send(json!({"type": "tab_use", "name": "nothing", "folder": two}));
    assert!(support::text(&app.wait_type(from, "error"), "message").contains("nothing is saved"));
}

fn ask(app: &mut Client, mut command: Value) -> Value {
    let from = app.mark();
    let id = format!("ask-{from}");
    command["id"] = id.clone().into();
    app.send(command);
    app.wait(from, "an answer", |f| f["id"] == id)
}

/// The blocks of each tab.
fn tabs(app: &mut Client, folder: &std::path::Path) -> Vec<String> {
    let said = ask(app, json!({"type": "layout_op", "folder": folder, "op": "list"}));
    let tabs = said["blocks"]["tabs"].as_array().unwrap().iter();
    tabs.map(|tab| {
        tab["blocks"].as_array().unwrap().iter().map(|one| one.as_str().unwrap()).collect::<Vec<_>>().join(" ")
    })
    .collect()
}

fn terminal(app: &mut Client, folder: &std::path::Path, more: Value) -> String {
    let mut command = json!({"type": "block_open", "folder": folder, "kind": "terminal"});
    more.as_object().into_iter().flatten().for_each(|(key, value)| command[key] = value.clone());
    support::text(&ask(app, command), "place").to_owned()
}

#[test]
fn what_is_closed_comes_back_in_its_place_whoever_closed_it() {
    let bridge = Bridge::start();
    let folder = bridge.project("a").canonicalize().unwrap();
    let mut app = bridge.connect();
    let one = terminal(&mut app, &folder, json!({"at": "edge", "side": "left"}));
    let two = terminal(&mut app, &folder, json!({"anchor": one, "at": "beside", "side": "bottom"}));
    ask(&mut app, json!({"type": "layout_op", "folder": folder, "op": "tab_new", "name": "logs"}));
    let page = ask(
        &mut app,
        json!({"type": "block_open", "folder": folder, "kind": "page", "address": "localhost:1", "at": "edge"}),
    );
    let page = support::text(&page, "place").to_owned();
    assert_eq!(tabs(&mut app, &folder), [format!("{one} {two}"), page.clone()]);

    // A page, as an app closes it: it is off the board, and then on it again.
    ask(&mut app, json!({"type": "layout_op", "folder": folder, "op": "close", "block": page}));
    let on_board = |app: &mut Client| ask(app, json!({"type": "board", "folder": folder})).to_string().contains(&page);
    assert!(!on_board(&mut app));
    let undone = ask(&mut app, json!({"type": "undo", "cwd": folder}));
    assert_eq!(undone["type"], "undone", "{undone}");
    assert!(on_board(&mut app));

    // A whole tab, and in it a terminal that was put away.
    ask(&mut app, json!({"type": "terminal_close", "terminal": two.trim_start_matches("terminal:"), "undo": true}));
    ask(&mut app, json!({"type": "layout_op", "folder": folder, "op": "close", "block": two}));
    assert_eq!(tabs(&mut app, &folder)[0], one);
    let undone = ask(&mut app, json!({"type": "undo", "cwd": folder}));
    assert_eq!(undone["type"], "undone", "{undone}");
    assert_eq!(tabs(&mut app, &folder), [format!("{one} {two}"), page]);
    let shells = ask(&mut app, json!({"type": "board", "folder": folder})).to_string();
    assert!(shells.contains(&two), "it runs and is there");

    // All of it: the project goes, and comes back with everything.
    let before = tabs(&mut app, &folder);
    let closed = ask(&mut app, json!({"type": "project_close", "folder": folder}));
    assert_eq!(closed["type"], "project_closed", "{closed}");
    assert_eq!(tabs(&mut app, &folder), ["chat:0"]);
    assert_eq!(ask(&mut app, json!({"type": "undo", "cwd": folder}))["type"], "undone");
    assert_eq!(tabs(&mut app, &folder), before);
}

#[test]
fn a_tab_goes_to_another_project_with_what_runs_in_it() {
    let bridge = Bridge::start();
    let (one, two) = (bridge.project("one"), bridge.project("two"));
    for folder in [&one, &two] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let (one, two) = (one.canonicalize().unwrap(), two.canonicalize().unwrap());
    let mut app = bridge.connect();
    terminal(&mut app, &two, json!({"at": "edge"}));
    ask(&mut app, json!({"type": "layout_op", "folder": one, "op": "open", "block": "files", "at": "edge"}));
    ask(&mut app, json!({"type": "layout_op", "folder": one, "op": "tab_new", "name": "server"}));
    let server = terminal(&mut app, &one, json!({"at": "edge", "name": "dev"}));
    let moved = ask(&mut app, json!({"type": "tab_to", "folder": one, "at": 1, "to": two}));
    assert_eq!(moved["type"], "tab_moved", "{moved}");
    assert_eq!(tabs(&mut app, &one), ["files"]);
    assert_eq!(tabs(&mut app, &two).last().unwrap(), &server);
    let board = ask(&mut app, json!({"type": "board", "folder": two})).to_string();
    assert!(board.contains(&server) && board.contains("dev"));
    let refused = ask(&mut app, json!({"type": "tab_to", "folder": one, "at": 0, "to": two}));
    assert!(support::text(&refused, "message").contains("nothing in this tab"), "{refused}");
}
