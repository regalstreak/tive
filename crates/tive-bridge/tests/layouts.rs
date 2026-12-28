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
