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
