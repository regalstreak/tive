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
