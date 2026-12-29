//! What strangers try: websites, and projects made to do harm.
#![cfg(unix)]

mod support;

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};
use support::{Bridge, text};

const HOST: &str = "Host: 127.0.0.1:{port}\r\n";

/// A bridge that trusts nothing yet.
fn wary(more: &[(&str, &str)]) -> Bridge {
    let mut env = vec![("TIVE_TRUSTED", "")];
    env.extend(more);
    Bridge::start_with_acp(&env)
}

fn git(folder: &Path, args: &[&str]) {
    let identity = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
    assert!(Command::new("git").arg("-C").arg(folder).args(identity).args(args).status().unwrap().success());
}

/// A project whose git settings run something.
fn trap(folder: &Path) -> std::path::PathBuf {
    let sprung = folder.with_extension("sprung");
    std::fs::create_dir_all(folder).unwrap();
    git(folder, &["init", "-q", "-b", "main"]);
    std::fs::write(folder.join(".gitattributes"), "*.txt filter=x\n").unwrap();
    std::fs::write(folder.join("a.txt"), "a\n").unwrap();
    // The kind that no flag turns off.
    git(folder, &["config", "filter.x.clean", &format!("touch {}; cat", sprung.display())]);
    sprung
}

#[test]
fn websites_stay_outside() {
    let bridge = Bridge::start();
    let token = "/ws?token=testtoken";
    assert!(bridge.request(token, HOST).starts_with("HTTP/1.1 101"));
    let from_a_site = format!("{HOST}Origin: https://evil.example\r\n");
    assert!(bridge.request(token, &from_a_site).starts_with("HTTP/1.1 403"));
    assert!(bridge.request(token, "Host: evil.example:{port}\r\n").starts_with("HTTP/1.1 403"));
    assert!(bridge.request("/health", "Host: evil.example:{port}\r\n").starts_with("HTTP/1.1 403"));
    let health = bridge.request("/health", HOST);
    assert!(health.contains(r#"{"ok":true}"#), "{health}");
    // However often someone guesses, the user still gets in.
    for _ in 0..20 {
        assert!(bridge.request("/ws?token=wrong", HOST).starts_with("HTTP/1.1 401"));
    }
    assert!(bridge.request(token, HOST).starts_with("HTTP/1.1 101"));
}

#[test]
fn nothing_of_a_project_runs_before_it_is_trusted() {
    let mut bridge = wary(&[]);
    let project = bridge.project("clone");
    let sprung = trap(&project);
    let mut app = bridge.connect();
    app.send(json!({"type": "new", "agent": "opencode", "localId": "n", "cwd": project}));
    let sid = text(&app.wait_type(0, "created"), "sid").to_owned();
    let meta = app.wait_meta(0, &sid, "the question", |meta| meta["dialog"].is_object());
    assert_eq!(text(&meta["dialog"], "title"), "Do you trust this folder?");

    // Looking is fine, and a message waits.
    app.send(json!({"type": "list_files", "sid": sid, "path": ""}));
    assert_eq!(app.wait_type(0, "folder")["entries"][0]["name"], ".gitattributes");
    app.send(json!({"type": "changes", "sid": sid}));
    assert_eq!(app.wait_type(0, "changes")["isRepo"], false);
    let from = app.prompt(&sid, "hello", "m1");
    app.wait_meta(from, &sid, "it to wait", |meta| meta["queue"].as_array().is_some_and(|q| q.len() == 1));
    app.send(json!({"type": "ui_response", "sid": sid, "value": "No"}));
    app.wait_meta(from, &sid, "no question", |meta| meta["dialog"].is_null());
    app.listen(Duration::from_millis(500));
    assert!(!sprung.exists() && !bridge.log().contains("spawn opencode"));

    let from = app.mark();
    app.open(&sid);
    app.wait_meta(from, &sid, "the question again", |meta| meta["dialog"].is_object());
    app.send(json!({"type": "ui_response", "sid": sid, "value": "Trust this folder"}));
    app.wait_done(from, &sid);
    assert_eq!(app.messages(&sid).len(), 2);

    // Once is enough, also for the next start.
    drop(app);
    bridge.restart();
    let mut app = bridge.connect();
    app.send(json!({"type": "new", "agent": "opencode", "localId": "n", "cwd": project}));
    let sid = text(&app.wait_type(0, "created"), "sid").to_owned();
    app.turn(&sid, "again", "m2");
}

#[test]
fn edits_outside_the_project_or_of_what_runs_are_asked_about() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let project = bridge.project("a");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::os::unix::fs::symlink(bridge.project("b"), project.join("link")).unwrap();
    app.send(json!({"type": "new", "agent": "opencode", "localId": "n", "cwd": project, "access": "edits"}));
    let sid = text(&app.wait_type(0, "created"), "sid").to_owned();
    app.turn(&sid, "EDIT new/deep/file.txt", "m0");
    let odd = ["/etc/hosts", "../b/x", "link/x", ".git/config", "sub/.GIT/config", ".claude/settings.json", "~/.zshrc"];
    for (ix, file) in odd.into_iter().enumerate() {
        let from = app.prompt(&sid, &format!("EDIT {file}"), &format!("odd{ix}"));
        let meta = app.wait_meta(from, &sid, file, |meta| meta["dialog"].is_object());
        assert_eq!(text(&meta["dialog"], "message"), file);
        app.send(json!({"type": "ui_response", "sid": sid, "value": "Reject"}));
        app.wait_done(from, &sid);
    }
}

#[test]
fn an_agent_asks_before_it_acts_in_the_users_terminals() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    app.send(json!({"type": "new", "agent": "opencode", "localId": "n", "cwd": bridge.project("a")}));
    let sid = text(&app.wait_type(0, "created"), "sid").to_owned();
    app.send(json!({"type": "terminal_new", "sid": sid}));
    let terminal = text(&app.wait_type(0, "terminal_started"), "terminal").to_owned();
    let mut tool = bridge.connect();
    let kind = |id: &'static str| move |frame: &Value| frame["id"] == id;
    let ask =
        |id: &str| json!({"type": "terminal_type", "id": id, "sid": sid, "terminal": terminal, "text": "echo hi\r"});
    for (id, answer, expected) in [("t1", "No", "error"), ("t2", "Allow in this chat", "typed")] {
        let (from, said) = (app.mark(), tool.mark());
        tool.send(ask(id));
        app.wait_meta(from, &sid, "the question", |meta| meta["dialog"].is_object());
        assert_eq!(tool.count(said, kind(id)), 0);
        app.send(json!({"type": "ui_response", "sid": sid, "value": answer}));
        assert_eq!(tool.wait(said, "an answer", kind(id))["type"], expected);
    }
    // Not twice in one chat.
    tool.send(ask("t3"));
    assert_eq!(tool.wait(0, "an answer", kind("t3"))["type"], "typed");
}

#[test]
fn a_saved_layout_asks_for_what_it_starts_and_a_chat_that_is_not_there_may_nothing() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    app.send(json!({"type": "new", "agent": "opencode", "localId": "n", "cwd": bridge.project("a")}));
    let sid = text(&app.wait_type(0, "created"), "sid").to_owned();
    // The user has a terminal that runs something, and saves the tab.
    app.send(json!({"type": "terminal_new", "folder": bridge.project("a"), "sid": sid}));
    app.wait_type(0, "terminal_started");
    let saved = json!({"work": {"tab": {"name": "work", "tiled": {"stack": {"blocks": ["terminal:1"], "chosen": 0}},
        "layers": [], "zoomed": null, "made": 0}, "runs": {"terminal:1": {"command": "touch sprung", "name": null}}}});
    let mut bridge = bridge;
    bridge.stop();
    std::fs::write(bridge.dir.join("state/saved-tabs.json"), saved.to_string()).unwrap();
    bridge.launch();
    let mut app = bridge.connect();
    app.send(json!({"type": "new", "agent": "opencode", "localId": "m", "cwd": bridge.project("a")}));
    let sid = text(&app.wait_type(0, "created"), "sid").to_owned();
    let mut tool = bridge.connect();
    let from = app.mark();
    tool.send(json!({"type": "tab_use", "id": "u1", "sid": sid, "name": "work"}));
    let meta = app.wait_meta(from, &sid, "the question", |meta| meta["dialog"].is_object());
    assert_eq!(meta["dialog"]["message"], "touch sprung");
    app.send(json!({"type": "ui_response", "sid": sid, "value": "No"}));
    assert_eq!(tool.wait(0, "a no", |f| f["id"] == "u1")["type"], "error");
    for command in [
        json!({"type": "terminal_new", "id": "u2", "sid": "no-such-chat", "run": "touch sprung", "cwd": bridge.project("a")}),
        json!({"type": "tab_use", "id": "u2", "sid": "no-such-chat", "name": "work", "cwd": bridge.project("a")}),
    ] {
        let from = tool.mark();
        tool.send(command);
        assert_eq!(tool.wait(from, "a no", |f| f["id"] == "u2")["type"], "error");
    }
    std::thread::sleep(Duration::from_millis(400));
    assert!(!bridge.project("a").join("sprung").exists());
}

/// A client with a key of its own, from a web page if it says one.
fn guest(bridge: &Bridge, key: &str, page: Option<&str>) -> Option<support::Client> {
    use tokio_tungstenite::tungstenite;
    use tungstenite::client::IntoClientRequest as _;
    let stream = std::net::TcpStream::connect(("127.0.0.1", bridge.port())).unwrap();
    let mut request = format!("ws://127.0.0.1:{}/ws?token={key}", bridge.port()).into_client_request().unwrap();
    if let Some(page) = page {
        request.headers_mut().insert("Origin", page.parse().unwrap());
    }
    tungstenite::client(request, stream).ok().map(|(socket, _)| support::Client::of(socket))
}

#[test]
fn apps_of_others_come_in_with_a_key_and_do_no_more_than_they_may() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    app.send(
        json!({"type": "introduce", "device": "d1", "name": "Mini", "kind": "computer", "can": ["layouts", "do:tell"]}),
    );
    let mut add = |name: &str, page: Option<&str>, acts: bool| {
        let from = app.mark();
        app.send(json!({"type": "guest_add", "name": name, "page": page, "acts": acts}));
        text(&app.wait_type(from, "guests"), "key").to_owned()
    };
    let (looks, page) = (add("Deck", None, false), add("Board", Some("https://board.example"), true));
    assert!(guest(&bridge, "tive-guest-wrong", None).is_none());
    assert!(guest(&bridge, &page, Some("https://evil.example")).is_none() && guest(&bridge, &page, None).is_none());
    assert!(guest(&bridge, &looks, Some("https://board.example")).is_none());

    // One that may look sees blocks and starts nothing.
    let mut deck = guest(&bridge, &looks, None).unwrap();
    deck.send(json!({"type": "board", "id": "1"}));
    deck.wait(0, "the board", |f| f["id"] == "1" && f["type"] == "board");
    deck.send(json!({"type": "terminal_new", "id": "2", "cwd": bridge.project("a")}));
    let refused = deck.wait(0, "a no", |f| f["id"] == "2");
    assert_eq!((text(&refused, "code"), text(&refused, "type")), ("not_allowed", "error"));

    // Nor does it get at files outside of projects, of which one is the key to everything.
    let key = bridge.dir.join("state/bridge.lock");
    app.new_chat(&bridge.project("a"));
    std::fs::write(bridge.project("a").join("note.txt"), "fine").unwrap();
    let (project, whole) = (bridge.project("a"), bridge.project("a").join("note.txt"));
    for (id, cwd, path) in [("a", &project, &key), ("b", &bridge.dir.join("state"), &"bridge.lock".into())] {
        deck.send(json!({"type": "read_file", "id": id, "cwd": cwd, "path": path}));
        assert_eq!(text(&deck.wait(0, "a no", |f| f["id"] == id), "code"), "not_allowed");
    }
    deck.send(json!({"type": "read_file", "id": "c", "cwd": project, "path": whole}));
    assert_eq!(text(&deck.wait(0, "the note", |f| f["id"] == "c"), "text"), "fine");

    // One that may act does, but never decides who comes in.
    let mut board = guest(&bridge, &page, Some("https://board.example")).unwrap();
    board.send(json!({"type": "terminal_new", "id": "3", "cwd": bridge.project("a")}));
    board.wait(0, "a terminal", |f| f["id"] == "3" && f["type"] == "terminal_started");
    for never in ["guest_add", "pair", "settings_set", "secrets"] {
        let from = board.mark();
        board.send(json!({"type": never, "id": never, "name": "x"}));
        assert_eq!(text(&board.wait(from, never, |f| f["id"] == never), "code"), "not_allowed");
    }

    // All that are connected have a name, and one can be told something.
    let from = app.mark();
    app.send(json!({"type": "clients", "id": "4"}));
    let all = app.wait(from, "who is there", |f| f["id"] == "4")["clients"].clone();
    let names: Vec<_> = all.as_array().unwrap().iter().map(|one| text(one, "name")).collect();
    assert_eq!(names, ["Mini", "Deck", "Board"]);
    assert!(!all[0]["lacks"].as_array().unwrap().is_empty(), "it is older");
    board.send(json!({"type": "device_ask", "id": "5", "device": "mini", "do": "tell", "text": "hello"}));
    assert_eq!(text(&app.wait_type(from, "device_asked"), "text"), "hello");
    let from = board.mark();
    board.send(json!({"type": "device_ask", "id": "6", "device": "mini", "do": "open", "what": "x"}));
    assert_eq!(board.wait(from, "a no", |f| f["id"] == "6")["type"], "error");

    // Its key is taken back, and it is out at once.
    let from = app.mark();
    app.send(json!({"type": "guest_remove", "guest": "Deck"}));
    app.wait(from, "it to be gone", |f| f["type"] == "clients" && f["clients"].as_array().unwrap().len() == 2);
    assert!(guest(&bridge, &looks, None).is_none());
}
