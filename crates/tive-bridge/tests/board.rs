//! The bridge owns every block: one list of all kinds, the same calls for each,
//! and web pages that every device finds again.

use serde_json::{Value, json};
use support::{Bridge, Client, text};

mod support;

fn card<'a>(frame: &'a Value, id: &str) -> Option<&'a Value> {
    frame["blocks"].as_array()?.iter().find(|card| card["id"] == id)
}

fn answer(app: &mut Client, command: Value) -> Value {
    let from = app.mark();
    let id = format!("ask-{from}");
    let mut command = command;
    command["id"] = id.clone().into();
    app.send(command);
    app.wait(from, "an answer", |f| f["id"] == id)
}

#[test]
fn every_kind_is_on_the_board_and_changes_are_told() {
    let bridge = Bridge::start();
    let folder = bridge.project("a");
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&folder);
    let board = answer(&mut app, json!({"type": "board_follow"}));
    let chat = card(&board, &sid).expect("the chat").clone();
    assert_eq!(
        (text(&chat, "kind"), text(&chat, "place"), &chat["shown"]),
        ("chat", &*format!("chat:{sid}"), &json!(true))
    );
    let project = text(&chat, "project").to_owned();
    assert!(board["blocks"].as_array().unwrap().iter().any(|one| one["id"] == "files" && one["project"] == *project));

    // One that runs in no layout is there as well, and can be shown later.
    let from = app.mark();
    let opened = answer(
        &mut app,
        json!({"type": "block_open", "sid": sid, "kind": "terminal", "name": "quiet", "hidden": true}),
    );
    let id = text(&opened, "block").to_owned();
    let has = |shown: bool| {
        let id = id.clone();
        move |f: &Value| f["type"] == "board_changed" && card(f, &id).is_some_and(|one| one["shown"] == shown)
    };
    let told = app.wait(from, "the terminal", has(false));
    assert_eq!(text(card(&told, &id).unwrap(), "title"), "quiet");
    let from = app.mark();
    app.send(json!({"type": "layout_op", "sid": sid, "op": "open", "block": format!("terminal:{id}"), "at": "edge"}));
    app.wait(from, "it to be in sight", has(true));

    // The same calls for a block of any kind, by either of its names.
    let from = app.mark();
    let renamed = answer(
        &mut app,
        json!({"type": "block_call", "sid": sid, "block": format!("terminal:{id}"),
        "method": "rename", "params": {"name": "loud"}}),
    );
    assert_eq!(renamed["type"], "renamed");
    app.wait(from, "its new name", |f| card(f, &id).is_some_and(|one| one["title"] == "loud"));
    let wrong = answer(&mut app, json!({"type": "block_call", "sid": sid, "block": id, "method": "fly"}));
    assert!(text(&wrong, "message").contains("it can read"), "{wrong}");
    let from = app.mark();
    let closed = answer(&mut app, json!({"type": "block_call", "sid": sid, "block": id, "method": "close"}));
    assert_eq!(closed["type"], "terminal_closed");
    app.wait(from, "that it is gone", |f| {
        f["type"] == "board_changed" && f["gone"].as_array().unwrap().iter().any(|one| one["id"] == *id)
    });
    let back = answer(&mut app, json!({"type": "block_call", "sid": sid, "block": id, "method": "reopen"}));
    assert_eq!(back["type"], "terminal_started", "{back}");
}

#[test]
fn a_page_is_the_same_on_every_device_and_after_a_restart() {
    let mut bridge = Bridge::start();
    let folder = bridge.project("a").canonicalize().unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let mut mac = bridge.connect();
    let opened = answer(
        &mut mac,
        json!({"type": "block_open", "folder": folder, "kind": "page", "address": "localhost:3000/x"}),
    );
    let page = text(&opened, "block").to_owned();
    let seen = |app: &mut Client| {
        let board = answer(app, json!({"type": "board", "folder": folder}));
        card(&board, &page).cloned().unwrap_or_default()
    };
    let one = seen(&mut mac);
    assert_eq!((text(&one, "address"), text(&one, "title")), ("http://localhost:3000/x", "localhost:3000"));
    assert_eq!(one["shown"], true);
    // It went on, as an app says.
    answer(&mut mac, json!({"type": "page_keep", "page": page, "address": "http://localhost:3000/y", "title": "Why"}));
    // Nothing but the web is opened.
    let bad = answer(&mut mac, json!({"type": "page_keep", "page": page, "address": "file:///etc/passwd"}));
    assert_eq!(bad["type"], "error");

    bridge.restart();
    let mut phone = bridge.connect();
    let one = seen(&mut phone);
    assert_eq!((text(&one, "address"), text(&one, "title")), ("http://localhost:3000/y", "Why"));
    let from = phone.mark();
    answer(&mut phone, json!({"type": "block_call", "block": page, "method": "close"}));
    phone.wait(from, "the layout without it", |f| f["type"] == "layout" && !f["layout"].to_string().contains(&page));
    assert!(seen(&mut phone).is_null());
}

#[test]
fn an_agent_reaches_only_blocks_of_its_project() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (one, two) = (bridge.project("one"), bridge.project("two"));
    for folder in [&one, &two] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let (sid, _) = app.new_chat(&one);
    let opened = answer(&mut app, json!({"type": "block_open", "folder": two, "kind": "terminal"}));
    let other = text(&opened, "block").to_owned();
    let refused = answer(&mut app, json!({"type": "block_call", "sid": sid, "block": other, "method": "read"}));
    assert!(text(&refused, "message").contains("no such block"), "{refused}");
    let board = answer(&mut app, json!({"type": "board", "sid": sid, "folder": two}));
    assert!(card(&board, &other).is_none() && card(&board, &sid).is_some());
}

#[test]
fn files_and_changes_need_no_chat() {
    let bridge = Bridge::start();
    let folder = bridge.project("a");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("note.txt"), "hello").unwrap();
    let mut app = bridge.connect();
    let call = |block: &str, method: &str, params: Value| json!({"type": "block_call", "cwd": folder, "block": block, "method": method, "params": params});
    let read = answer(&mut app, call("files", "read", json!({"path": "note.txt"})));
    assert_eq!(read["text"], "hello", "{read}");
    let changes = answer(&mut app, call("changes", "read", json!({})));
    assert_eq!(changes["type"], "changes", "{changes}");
    let nowhere = answer(&mut app, json!({"type": "block_call", "block": "files", "method": "list"}));
    assert_eq!(nowhere["type"], "error");
}

#[test]
#[cfg(unix)]
fn the_memory_of_a_block_is_known_and_too_much_is_told() {
    let bridge = Bridge::start();
    let folder = bridge.project("a");
    std::fs::create_dir_all(&folder).unwrap();
    let mut app = bridge.connect();
    let run = json!({"type": "terminal_new", "cwd": folder, "name": "big", "run": "perl -e '$x = q(x) x 60_000_000; print qq(up\\n); sleep 60'"});
    let id = text(&answer(&mut app, run), "terminal").to_owned();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let costs = answer(&mut app, json!({"type": "costs", "cwd": folder}));
        let memory = costs["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|one| one["block"] == *id)
            .map(|one| one["memory"].as_u64().unwrap());
        if memory.is_some_and(|memory| memory > 50_000_000) {
            break;
        }
        assert!(std::time::Instant::now() < end, "{costs}");
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    let from = app.mark();
    answer(&mut app, json!({"type": "costs_set", "most": 0.03}));
    answer(&mut app, json!({"type": "costs", "cwd": folder}));
    assert!(text(&app.wait_type(from, "block_heavy"), "text").contains("“big” uses"));
}

#[test]
fn what_has_nothing_to_see_is_a_block_as_long_as_its_program() {
    let bridge = Bridge::start();
    let folder = bridge.project("a");
    let mut app = bridge.connect();
    let mut program = bridge.connect();
    let opened = answer(
        &mut program,
        json!({"type": "quiet_open", "cwd": folder, "kind": "forward", "title": "localhost:3000 to mini:3000"}),
    );
    let id = text(&opened, "block").to_owned();
    program.send(json!({"type": "quiet_says", "block": id, "detail": "used by one", "progress": 40}));
    // Nobody else says how it goes.
    app.send(json!({"type": "quiet_says", "block": id, "progress": 99}));
    let listed = |app: &mut Client| card(&answer(app, json!({"type": "blocks", "cwd": folder})), &id).cloned();
    assert_eq!(listed(&mut program).unwrap()["progress"], 40);
    let one = listed(&mut app).unwrap();
    assert_eq!((text(&one, "kind"), text(&one, "state"), &one["progress"]), ("forward", "working", &json!(40)));
    let from = program.mark();
    answer(&mut app, json!({"type": "block_call", "cwd": folder, "block": id, "method": "close"}));
    assert_eq!(program.wait_type(from, "quiet_end")["block"], id);
    assert!(listed(&mut app).is_none());
    // One whose program is gone is gone.
    answer(&mut program, json!({"type": "quiet_open", "cwd": folder, "kind": "copy", "title": "Copy dist"}));
    drop(program);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !answer(&mut app, json!({"type": "blocks", "cwd": folder}))["blocks"].as_array().unwrap().is_empty() {
        assert!(std::time::Instant::now() < end);
    }
    let odd = answer(&mut app, json!({"type": "quiet_open", "cwd": folder, "kind": "terminal", "title": "x"}));
    assert_eq!(odd["type"], "error");
}
