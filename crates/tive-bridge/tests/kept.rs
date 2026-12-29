//! What is kept of a chat beside what is in it, on all devices alike.

mod support;

use serde_json::{Value, json};
use support::{Bridge, Client, fake};

fn row(app: &mut Client, from: usize, sid: &str, what: &str, is_it: impl Fn(&Value) -> bool) {
    app.wait(from, what, |frame| {
        let rows = frame["sessions"].as_array().into_iter().flatten();
        frame["type"] == "sessions" && rows.into_iter().any(|row| row["sid"] == *sid && is_it(row))
    });
}

#[test]
fn news_is_unread_until_someone_looks_on_any_device() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start();
    let (mut app, mut phone) = (bridge.connect(), bridge.connect());
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let (other, _) = app.new_chat(&bridge.project("a"));
    app.send(json!({"type": "open", "sid": other}));
    let from = phone.mark();
    app.prompt(&sid, "hello", "L1");
    row(&mut phone, from, &sid, "it to be unread", |row| row["unread"] == true);
    let from = app.mark();
    phone.send(json!({"type": "open", "sid": sid}));
    row(&mut app, from, &sid, "it to be read", |row| row["unread"] == false);

    let from = app.mark();
    phone.send(json!({"type": "mark", "sid": sid, "muted": true, "unread": true}));
    row(&mut app, from, &sid, "both marks", |row| row["muted"] == true && row["unread"] == true);
}

#[test]
fn what_the_user_stopped_is_no_news() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let (other, _) = app.new_chat(&bridge.project("a"));
    let of = |f: &Value, what: &str| f["type"] == "status" && f["sid"] == *sid && f[what] == true;
    app.send(json!({"type": "open", "sid": sid}));
    let from = app.mark();
    app.send(json!({"type": "prompt", "sid": sid, "text": "SLOW", "localId": "L1"}));
    app.wait(from, "it to write", |f| f["type"] == "a" && f["sid"] == *sid);
    app.send(json!({"type": "open", "sid": other}));
    let from = app.mark();
    app.send(json!({"type": "abort", "sid": sid}));
    assert_eq!(app.wait(from, "its end", |f| of(f, "done"))["known"], true);
    app.send(json!({"type": "list_sessions"}));
    row(&mut app, from, &sid, "it to be read", |row| row["busy"] == false && row["unread"] == false);
    // The next turn counts again.
    let from = app.mark();
    app.prompt(&sid, "hello", "L2");
    row(&mut app, from, &sid, "it to be unread", |row| row["unread"] == true);
}

#[test]
fn a_chat_put_away_until_it_is_done_comes_back_then() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let from = app.mark();
    app.send(json!({"type": "mark", "sid": sid, "later": {}}));
    row(&mut app, from, &sid, "it to be away", |row| row["later"].is_object());
    let from = app.mark();
    app.prompt(&sid, "hello", "L1");
    row(&mut app, from, &sid, "it to be back", |row| row["later"].is_null() && row["unread"] == true);
}

#[test]
fn comments_on_lines_reach_the_agent_as_one_message() {
    if !fake() {
        return;
    }
    let mut bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    app.turn(&sid, "first", "C1");
    let set = |app: &mut support::Client, path: &str, line: u32, text: &str| {
        let comment = json!({"path": path, "line": line, "removed": false, "code": "let a = 1;", "text": text});
        app.send(json!({"type": "comment_set", "sid": sid, "comment": comment}));
    };
    let from = app.mark();
    set(&mut app, "b.rs", 3, "why not two?");
    set(&mut app, "a.rs", 7, "a better name");
    let has =
        |count: usize| move |f: &Value| f["type"] == "comments" && f["comments"].as_array().unwrap().len() == count;
    app.wait(from, "both", has(2));
    // They are there after a restart, for whoever opens the chat.
    bridge.restart();
    let mut app = bridge.connect();
    app.open(&sid);
    app.wait(0, "both again", has(2));
    let from = app.mark();
    app.send(json!({"type": "comments_send", "sid": sid}));
    app.wait(from, "none to be left", has(0));
    app.wait_done(from, &sid);
    let said = app.messages(&sid).into_iter().rfind(|m| m["role"] == "user").unwrap();
    let said = said["text"].as_str().unwrap();
    assert!(said.find("a.rs:7").unwrap() < said.find("b.rs:3").unwrap() && said.contains("why not two?"), "{said}");
}
