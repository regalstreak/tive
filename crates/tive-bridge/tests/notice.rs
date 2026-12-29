//! Answers that come from a notification: taken when the question is open, and
//! refused when it is not, as a phone cannot see for itself.

mod support;

use serde_json::{Value, json};
use support::{Bridge, fake, text};

/// The question a chat asks, which a phone offers on its notification.
fn asked(app: &mut support::Client, sid: &str, from: usize) -> Value {
    app.wait_meta(from, sid, "the question", |meta| meta["dialog"]["id"].is_string())["dialog"].clone()
}

#[test]
fn an_answer_on_a_notification_is_the_one_that_was_tapped() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let from = app.prompt(&sid, "ASK", "L1");
    let dialog = asked(&mut app, &sid, from);
    // What a computer shows in its notice.
    let status = app.wait(from, "the notice", |f| f["type"] == "status" && !f["asks"].is_null());
    assert_eq!((&status["asks"]["id"], &status["asks"]["options"]), (&dialog["id"], &dialog["options"]));
    let others = dialog["options"].as_array().map(Vec::as_slice).unwrap_or_default();
    assert_eq!(others.len(), 2, "the fake asks with two: {dialog:?}");

    let at = app.mark();
    app.send(json!({"type": "notice_answer", "id": "n1", "sid": sid, "dialog": dialog["id"], "value": others[1]}));
    let answered = app.wait_type(at, "answered");
    assert_eq!(answered["ok"], true, "refused: {answered:?}");

    // What the fake says it was told, which no app has to be open for.
    let picked =
        app.wait(at, "the answer that was given", |f| f["type"] == "toast" && text(f, "text").starts_with("picked"));
    assert_eq!(text(&picked, "text"), format!("picked {}", others[1].as_str().unwrap()));
    app.wait_meta(at, &sid, "the chat to go on", |meta| meta["busy"] == false || meta["dialog"].is_null());
}

#[test]
fn a_question_that_is_closed_is_not_answered_again() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let from = app.prompt(&sid, "ASK", "L1");
    let dialog = asked(&mut app, &sid, from);

    // Answered as the app does it, on a screen that is open.
    let at = app.mark();
    app.send(json!({"type": "ui_response", "sid": sid, "id": dialog["id"], "value": dialog["options"][0]}));
    app.wait_meta(at, &sid, "the question to close", |meta| meta["dialog"].is_null());

    // The phone's notification is out of date by then.
    let at = app.mark();
    app.send(
        json!({"type": "notice_answer", "id": "n2", "sid": sid, "dialog": dialog["id"], "value": dialog["options"][1]}),
    );
    let answered = app.wait_type(at, "answered");
    assert_eq!(answered["ok"], false, "taken twice: {answered:?}");
    assert_eq!(text(&answered, "why"), "the question is not open any more");
}

#[test]
fn what_is_typed_is_what_comes_next() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    app.turn(&sid, "hello", "L1");

    let at = app.mark();
    app.send(json!({"type": "notice_answer", "id": "n3", "sid": sid, "text": "and again", "localId": "N3"}));
    assert_eq!(app.wait_type(at, "answered")["ok"], true);
    let said = app.wait(at, "the message", |f| f["type"] == "m" && f["msg"]["id"] == "N3");
    assert_eq!(text(&said["msg"], "text"), "and again");
    app.wait_done(at, &sid);
}
