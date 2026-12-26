//! Terminals that belong to the bridge, and the files next to them.
#![cfg(unix)]

mod support;

use std::time::Duration;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};
use support::{Bridge, Client, text};

fn is_output(frame: &Value) -> bool {
    frame["type"] == "terminal_output"
}

fn output(frame: &Value) -> String {
    String::from_utf8_lossy(&BASE64_STANDARD.decode(text(frame, "data")).unwrap()).into_owned()
}

fn run(app: &mut Client, terminal: &str, line: &str) {
    let data = BASE64_STANDARD.encode(format!("{line}\r"));
    app.send(json!({"type": "terminal_input", "terminal": terminal, "data": data}));
}

fn view(app: &mut Client, terminal: &str) {
    app.send(json!({"type": "terminal_view", "terminal": terminal, "columns": 100, "lines": 30}));
}

/// Reads and confirms like an app does, until `wanted` was printed.
fn read_until(app: &mut Client, terminal: &str, mut from: usize, wanted: &str) -> String {
    let mut all = String::new();
    while !all.contains(wanted) {
        let frame = app.wait(from, wanted, is_output);
        from = app.position(from, is_output) + 1;
        if frame["reset"] == true {
            all.clear();
        }
        all += &output(&frame);
        app.send(json!({"type": "terminal_got", "terminal": terminal}));
    }
    all
}

#[test]
fn a_terminal_is_shared_outlives_its_apps_and_never_floods_them() {
    let bridge = Bridge::start();
    let project = bridge.project("shell");
    let mut mac = bridge.connect();
    let (sid, _) = mac.new_chat(&project);
    let from = mac.mark();
    mac.send(json!({"type": "terminal_new", "sid": sid}));
    let terminal = text(&mac.wait_type(from, "terminal_started"), "terminal").to_owned();

    mac.send(json!({"type": "terminal_rename", "terminal": terminal, "name": " server\n"}));
    mac.wait(from, "the new name", |f| f["type"] == "terminals" && f["terminals"][0]["name"] == "server");

    // What is typed on one is seen on both.
    let mut phone = bridge.connect();
    let seen = phone.mark();
    view(&mut mac, &terminal);
    view(&mut phone, &terminal);
    run(&mut mac, &terminal, "echo first$((40+2))");
    read_until(&mut mac, &terminal, from, "first42");
    read_until(&mut phone, &terminal, seen, "first42");

    // The bridge answers what programs ask, and only it.
    run(&mut mac, &terminal, r"printf '\033[6n'; read -rsd R; echo answered$((40+2))");
    read_until(&mut mac, &terminal, from, "answered42");

    // An app that confirms nothing gets a few pieces and no more.
    let quiet = phone.mark();
    run(&mut mac, &terminal, "seq 1 600000; echo last$((40+2))");
    read_until(&mut mac, &terminal, from, "last42");
    phone.listen(Duration::from_millis(500));
    assert!(phone.count(quiet, is_output) <= 6);
    // Once it goes on, it gets the end and not all of it.
    for _ in 0..6 {
        phone.send(json!({"type": "terminal_got", "terminal": terminal}));
    }
    let rest = read_until(&mut phone, &terminal, quiet, "last42");
    assert!(rest.len() < 3_000_000);

    // Closing the app does not end what runs.
    drop((mac, phone));
    let mut later = bridge.connect();
    let from = later.mark();
    view(&mut later, &terminal);
    read_until(&mut later, &terminal, from, "last42");
    later.send(json!({"type": "terminal_close", "terminal": terminal}));
    later.wait(from, "no terminals", |f| f["type"] == "terminals" && f["terminals"] == json!([]));
}

#[test]
fn a_terminal_goes_on_without_the_bridge_and_comes_back_after_a_restart() {
    let mut bridge = Bridge::start();
    let project = bridge.project("shell");
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let from = app.mark();
    app.send(json!({"type": "terminal_new", "sid": sid}));
    let first = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    app.send(json!({"type": "terminal_rename", "terminal": first, "name": "server"}));
    app.send(json!({"type": "terminal_new", "sid": sid, "beside": first, "column": true}));
    let split = |f: &Value| f["type"] == "terminals" && f["tabs"][0]["parts"][1]["terminal"].is_string();
    let before = app.wait(from, "the split", split);
    view(&mut app, &first);
    // Asks the terminal something, which must be answered once and not again.
    run(
        &mut app,
        &first,
        r"printf '\033[6n'; read -rsd R; echo ready$((40+2)); sleep 2; echo later$((40+2)); read X; echo got-$X",
    );
    read_until(&mut app, &first, from, "ready42");
    let holder = bridge.holder();
    bridge.kill();
    std::thread::sleep(Duration::from_millis(2500));
    bridge.launch();
    assert_eq!(bridge.holder(), holder, "the same holder");

    let mut app = bridge.connect();
    app.send(json!({"type": "terminals"}));
    let after = app.wait_type(0, "terminals");
    assert_eq!((&after["terminals"], &after["tabs"]), (&before["terminals"], &before["tabs"]));
    view(&mut app, &first);
    read_until(&mut app, &first, 0, "later42");
    let from = app.mark();
    run(&mut app, &first, "hello");
    // Had the question been answered again, that would be in front of it.
    read_until(&mut app, &first, from, "got-hello");

    // The bridge had the time to write down what was said; now all is gone.
    app.send(json!({"type": "terminal_text", "terminal": first, "id": "x"}));
    app.wait_type(from, "terminal_text");
    bridge.stop();
    bridge.kill_all();
    bridge.launch();
    assert_ne!(bridge.holder(), holder);
    let mut app = bridge.connect();
    app.send(json!({"type": "terminals"}));
    let after = app.wait_type(0, "terminals");
    assert_eq!((&after["terminals"], &after["tabs"]), (&before["terminals"], &before["tabs"]));
    view(&mut app, &first);
    read_until(&mut app, &first, 0, "got-hello");
    run(&mut app, &first, "echo alive$((40+2))");
    read_until(&mut app, &first, 0, "alive42");
}

#[test]
fn files_are_listed_read_and_saved() {
    let bridge = Bridge::start();
    let project = bridge.project("files");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("a.txt"), "one").unwrap();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let from = app.mark();
    app.send(json!({"type": "list_files", "sid": sid, "path": ""}));
    assert_eq!(app.wait_type(from, "folder")["entries"][0]["name"], "a.txt");
    app.send(json!({"type": "read_file", "sid": sid, "path": "a.txt"}));
    let file = app.wait_type(from, "file");
    assert_eq!(file["text"], "one");
    let write = json!({"type": "write_file", "sid": sid, "path": "a.txt", "text": "two", "modified": file["modified"]});
    app.send(write);
    assert!(app.wait_type(from, "file_saved")["problem"].is_null());
    assert_eq!(std::fs::read_to_string(project.join("a.txt")).unwrap(), "two");
    app.send(json!({"type": "read_file", "sid": sid, "path": "../../etc/hosts"}));
    app.wait(from, "a refusal", |f| f["type"] == "file" && f["problem"].is_string());
}
