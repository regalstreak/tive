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

/// Stands in for `tive-push`: says when a phone is woken.
fn pushes() -> (String, std::sync::mpsc::Receiver<()>) {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (sender, woken) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            stream.read(&mut [0; 4096]).ok();
            stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").ok();
            sender.send(()).ok();
        }
    });
    (address, woken)
}

#[test]
fn only_the_device_in_use_is_told_and_phones_later_if_nobody_looked() {
    if !fake() {
        return;
    }
    use base64::Engine as _;
    use std::time::Duration;
    let (push, woken) = pushes();
    let mut bridge = Bridge::start_with(vec![("TIVE_PUSH_URL".into(), push), ("TIVE_PHONES_MS".into(), "1500".into())]);
    bridge.kill();
    let key = base64::prelude::BASE64_STANDARD.encode([7; 32]);
    let phone = json!([{"id": "p", "name": "Pixel", "pairedAt": 1, "push": {"token": "t", "key": key}}]);
    std::fs::write(bridge.dir.join("state/devices.json"), phone.to_string()).unwrap();
    bridge.launch();
    let mut app = bridge.connect();
    let ask = |app: &mut support::Client| {
        let (sid, _) = app.new_chat(&bridge.project("a"));
        let from = app.prompt(&sid, "ASK", &uuid::Uuid::new_v4().to_string());
        let dialog = asked(app, &sid, from);
        (sid, dialog, from)
    };
    let soon = Duration::from_millis(900);
    // The one that is answered also gets done, which is another story.
    app.send(json!({"type": "settings_set", "tellsDone": false}));
    // Nobody is at the computer.
    ask(&mut app);
    woken.recv_timeout(Duration::from_secs(5)).expect("the phone is told");
    // Someone is, and answers there.
    app.send(json!({"type": "used"}));
    let (sid, dialog, _) = ask(&mut app);
    app.send(json!({"type": "ui_response", "sid": sid, "id": dialog["id"], "value": dialog["options"][0]}));
    // Or does not.
    let (_, _, _) = ask(&mut app);
    assert!(woken.recv_timeout(soon).is_err(), "too early");
    woken.recv_timeout(Duration::from_secs(5)).expect("the phone is told of the one that still waits");
    assert!(woken.recv_timeout(soon).is_err(), "but not of the one that was answered");
    // Of this only computers are to tell.
    app.send(json!({"type": "settings_set", "needsOn": "computers", "oneDevice": false}));
    ask(&mut app);
    assert!(woken.recv_timeout(soon).is_err(), "not for phones");
    app.send(json!({"type": "settings_set", "needsOn": "phones"}));
    ask(&mut app);
    woken.recv_timeout(Duration::from_secs(5)).expect("for phones only");
    app.send(json!({"type": "settings_set", "tellsNeeds": true, "oneDevice": true}));
    // On the phone, the computer keeps quiet.
    let mut held = bridge.connect();
    held.send(json!({"type": "used", "phone": true}));
    held.listen(Duration::from_millis(200));
    let (sid, _, from) = ask(&mut app);
    let is_it = |f: &Value| f["type"] == "status" && f["sid"] == *sid && f["blocked"] == true;
    assert_eq!(app.wait(from, "its status", is_it)["elsewhere"], true);
    assert!(held.wait(0, "its status", is_it)["elsewhere"].is_null());
}
