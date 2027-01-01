//! Chats, from the first message to a bridge restart.

mod support;

use std::time::Duration;

use serde_json::{Value, json};
use support::{Bridge, fake, text};

fn roles_and_texts(messages: &[Value]) -> Vec<(&str, &str)> {
    messages.iter().map(|message| (text(message, "role"), text(message, "text"))).collect()
}

#[test]
fn greets_with_the_catalog_and_chats() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let hello = app.wait_type(0, "hello");
    assert_eq!(hello["protocol"], 2);
    assert_eq!(hello["defaultCwd"], json!(bridge.project("a")));
    app.wait_type(0, "sessions");
    let has_models = |f: &Value| f["models"].as_array().is_some_and(|models| !models.is_empty());
    let catalog = app.wait(0, "the model catalog", has_models);
    if fake() {
        let models = catalog["models"].as_array().unwrap();
        assert!(
            !models.iter().any(|model| text(model, "modelId").contains("fable")),
            "blocked model listed: {models:?}"
        );
    }
}

#[test]
fn a_first_turn_streams_and_is_saved() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, snapshot) = app.new_chat(&bridge.project("a"));
    assert!(uuid::Uuid::parse_str(&sid).is_ok(), "{sid} is not a uuid");
    assert_eq!(snapshot["messages"], json!([]));
    assert_eq!(snapshot["meta"]["busy"], false);
    assert_eq!(snapshot["meta"]["cwd"], json!(bridge.project("a")));
    app.wait(0, "the draft in the sidebar", |f| {
        f["type"] == "sessions" && f["sessions"].as_array().unwrap().iter().any(|s| s["sid"] == *sid)
    });

    let from = app.prompt(&sid, "hello there TOOL", "L1");
    let ack = app.wait_type(from, "ack");
    assert_eq!((text(&ack, "sid"), text(&ack, "localId")), (&*sid, "L1"));
    let echoed = app.wait(from, "the user's message", |f| f["type"] == "m" && f["msg"]["id"] == "L1");
    assert_eq!(roles_and_texts(&[echoed["msg"].clone()]), [("user", "hello there TOOL")]);
    app.wait_meta(from, &sid, "the chat to be busy", |meta| meta["busy"] == true);
    app.wait(from, "a busy status", |f| f["type"] == "status" && f["sid"] == *sid && f["busy"] == true);
    let done = app.wait_done(from, &sid);
    assert!(!text(&done, "snippet").is_empty(), "no snippet in {done}");
    app.wait_meta(from, &sid, "the chat to be idle", |meta| meta["busy"] == false);

    app.assert_no_gaps(from, &sid);
    let appended = app.frames[from..].iter().any(|f| f["type"] == "a" && f["sid"] == *sid);
    assert!(appended, "the text did not arrive as appends");
    let messages = app.messages(&sid);
    assert_eq!(messages[0]["role"], "user");
    assert!(messages.iter().any(|m| m["role"] == "assistant" && !text(m, "text").is_empty()), "no reply: {messages:?}");
    for message in &messages {
        assert_ne!(message["isStreaming"], true, "left streaming: {message}");
        let empty = text(message, "text").trim().is_empty() && text(message, "thinking").trim().is_empty();
        assert!(message["role"] == "tool" || !empty, "empty message: {message}");
    }
    if fake() {
        let reply = messages.iter().find(|m| m["role"] == "assistant").unwrap();
        assert_eq!(reply["text"], "Echo: hello there TOOL");
        let tool = messages.iter().find(|m| m["role"] == "tool").expect("a tool message");
        assert_eq!((text(tool, "toolName"), text(tool, "toolCommand")), ("bash", "echo hi"));
        assert_eq!(text(tool, "toolResult").trim(), "hi");
    }
    app.listen(Duration::from_millis(400));
    assert_eq!(bridge.session_files(&sid), 1);

    let mut other = bridge.connect();
    let snapshot = other.open(&sid);
    assert_eq!(roles_and_texts(&other.messages(&sid)), roles_and_texts(&messages));
    assert_eq!(snapshot["meta"]["live"], true, "pi should be kept warm");
}

#[test]
fn whoever_takes_it_gets_only_what_changed_in_the_list() {
    let bridge = Bridge::start();
    let (mut app, mut older) = (bridge.connect(), bridge.connect());
    app.send(json!({"type": "introduce", "device": "p", "name": "Phone", "kind": "phone", "can": ["rows"]}));
    let has = |rows: &Value, sid: &Value| rows.as_array().is_some_and(|rows| rows.iter().any(|row| row["sid"] == *sid));
    let mut made = Vec::new();
    for name in ["one", "two", "three"] {
        let from = (app.mark(), older.mark());
        app.send(json!({"type": "new", "localId": name, "cwd": bridge.project("a")}));
        let sid = app.wait_type(from.0, "created")["sid"].clone();
        app.send(json!({"type": "prompt", "sid": sid, "text": name, "localId": name}));
        older.wait(from.1, "the whole list", |f| f["type"] == "sessions" && has(&f["sessions"], &sid));
        // The first time, it is not known what the app has.
        app.wait(from.0, "the chat", |f| has(&f["sessions"], &sid) || has(&f["rows"], &sid));
        made.push(sid);
    }
    // What the other chats still have to tell would come along with it, however slow this computer is.
    let mut heard = usize::MAX;
    while std::mem::replace(&mut heard, app.mark()) != heard {
        app.listen(Duration::from_secs(1));
    }
    let from = app.mark();
    app.send(json!({"type": "mark", "sid": made[0], "pinned": true}));
    let told = app.wait(from, "the row", |f| f["type"] == "rows" && has(&f["rows"], &made[0]));
    assert!(told["rows"].as_array().unwrap().iter().any(|row| row["sid"] == made[0] && row["pinned"] == true));
    assert!(!has(&told["rows"], &made[1]), "{told}");
}

#[test]
fn steering_reaches_every_viewer() {
    let bridge = Bridge::start();
    let (mut app, mut other) = (bridge.connect(), bridge.connect());
    let (sid, _) = app.new_chat(&bridge.project("a"));
    app.turn(&sid, "hello", "L1");
    let opened = other.mark();
    other.open(&sid);

    let from = app.prompt(&sid, "SLOW one", "L2");
    app.wait_text(from, &sid);
    app.prompt(&sid, "second while streaming", "L3");
    app.wait_done(from, &sid);
    let messages = app.messages(&sid);
    for id in ["L2", "L3"] {
        assert!(messages.iter().any(|m| m["id"] == id), "{id} is missing");
    }
    let toasts: Vec<_> = app.frames[from..].iter().filter(|f| f["type"] == "toast").collect();
    assert!(toasts.is_empty(), "{toasts:?}");

    other.wait_done(opened, &sid);
    other.wait_text(opened, &sid);
    other.assert_no_gaps(opened, &sid);
}

#[test]
fn switching_chats_never_mixes_them() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (a, _) = app.new_chat(&bridge.project("a"));
    let (b, _) = app.new_chat(&bridge.project("b"));
    app.open(&a);
    let sent = app.prompt(&a, "SLOW background", "A1");
    app.wait_text(sent, &a);

    app.open(&b);
    let switched = app.mark();
    app.listen(Duration::from_millis(700));
    let leaked = app.frames[switched..].iter().any(|f| f["sid"] == *a && (f["type"] == "a" || f["type"] == "m"));
    assert!(!leaked, "got messages of a chat that is not open");
    app.turn(&b, "hi from B", "B1");
    let messages = app.messages(&b);
    assert_eq!(messages[0]["id"], "B1");
    assert!(!messages.iter().any(|m| text(m, "text").contains("background")), "{messages:?}");
    if fake() {
        assert_eq!(messages.len(), 2);
    }
    let still_reported =
        app.frames[sent..].iter().any(|f| f["type"] == "status" && f["sid"] == *a && f["busy"] == true);
    assert!(still_reported, "no status for the chat in the background");

    // Many times, because text is held back for a moment before it is sent and
    // opening the chat in that moment is a case of its own.
    for _ in 0..25 {
        app.open(&b);
        let back = app.mark();
        app.open(&a);
        let first = app.frames[back..].iter().find(|f| f["sid"] == *a).unwrap();
        assert_eq!(first["type"], "session", "got text before the snapshot");
        app.listen(Duration::from_millis(17));
    }
    let back = app.mark();
    let snapshot = app.open(&a);
    if snapshot["meta"]["busy"] == true {
        let partial = snapshot["messages"].as_array().unwrap().last().unwrap();
        assert!(partial["role"] == "assistant" && partial["isStreaming"] == true, "{partial}");
        assert!(!text(partial, "text").is_empty(), "the partial reply is empty");
    } else {
        assert!(!fake(), "the slow reply should still be running");
    }
    app.wait_done(sent, &a);
    app.assert_no_gaps(back, &a);
    let last = app.messages(&a).pop().unwrap();
    assert_eq!(last["role"], "assistant");
    assert_ne!(last["isStreaming"], true);
    if fake() {
        assert!(text(&last, "text").starts_with("word1 word2 ") && text(&last, "text").ends_with(" word60"), "{last}");
    }
}

#[test]
fn stopping_ends_the_reply() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let from = app.prompt(&sid, "SLOW abort me", "L1");
    app.wait_text(from, &sid);
    app.send(json!({"type": "abort", "sid": sid, "id": "stop"}));
    let aborted = app.wait_type(from, "aborted");
    assert_eq!((text(&aborted, "sid"), text(&aborted, "id")), (&*sid, "stop"));
    app.wait(from, "an idle chat", |f| f["type"] == "status" && f["sid"] == *sid && f["busy"] == false);
    app.listen(Duration::from_millis(300));
    let messages = app.messages(&sid);
    assert!(messages.iter().all(|m| m["isStreaming"] != true), "left streaming: {messages:?}");
    if fake() {
        let reply = messages.last().unwrap();
        assert!(text(reply, "text").starts_with("word1"), "what was said is kept: {reply}");
        assert!(!text(reply, "text").ends_with("word60"), "the reply was not stopped");
    }
}

#[test]
fn a_dialog_waits_for_an_answer() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let from = app.prompt(&sid, "please ASK", "L1");
    let dialog = app.wait_meta(from, &sid, "a dialog", |meta| meta["dialog"].is_object())["dialog"].clone();
    assert_eq!(dialog["method"], "select");
    assert_eq!(dialog["options"], json!(["alpha", "beta"]));
    // Those not looking at the chat hear that it waits, and for what.
    let is_blocked = |f: &Value| f["type"] == "status" && f["sid"] == *sid && f["blocked"] == true;
    assert_eq!(app.wait(from, "a blocked status", is_blocked)["activity"], "Pick one");
    let answered = app.mark();
    let resumed = |f: &Value| f["type"] == "status" && f["sid"] == *sid && f["blocked"] == false;
    app.send(json!({"type": "ui_response", "sid": sid, "id": dialog["id"], "value": "beta"}));
    app.wait_meta(answered, &sid, "the dialog to close", |meta| meta["dialog"].is_null());
    app.wait(answered, "a status without the question", resumed);
    app.wait(answered, "pi to get the answer", |f| f["type"] == "toast" && text(f, "text").contains("picked beta"));
    app.wait_done(from, &sid);
}

#[test]
fn a_model_can_be_chosen_before_the_first_message() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    app.wait(0, "the model catalog", |f| f["models"].as_array().is_some_and(|models| !models.is_empty()));
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let is_smart = |meta: &Value| meta["model"]["modelId"] == "fake-smart";
    let from = app.mark();
    app.send(json!({"type": "set_model", "sid": sid, "provider": "fakeprov", "modelId": "fake-smart", "label": "Fake Smart"}));
    app.wait_meta(from, &sid, "the chosen model", is_smart);
    let from = app.mark();
    app.turn(&sid, "model check", "L1");
    let latest = app.frames[from..].iter().rfind(|f| f["type"] == "meta" && f["sid"] == *sid).unwrap();
    assert!(is_smart(&latest["meta"]), "pi runs another model: {latest}");

    // The app must not go on showing a model that could not be set.
    let from = app.mark();
    app.send(json!({"type": "set_model", "id": "gone", "sid": sid, "provider": "fakeprov", "modelId": "gone", "label": "Gone"}));
    let error = app.wait_type(from, "error");
    assert_eq!((text(&error, "cmd"), text(&error, "id")), ("set_model", "gone"));
    assert!(text(&error, "message").contains("no longer available"), "{error}");
    app.wait_meta(from, &sid, "the confirmed model again", is_smart);
}

#[test]
fn the_thinking_level_shown_is_the_one_in_use() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    app.wait(0, "the model catalog", |f| f["models"].as_array().is_some_and(|models| !models.is_empty()));
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let all = json!(["off", "low", "medium", "high"]);
    app.wait_meta(0, &sid, "the levels of the default model", |meta| meta["thinkingLevels"] == all);
    app.send(json!({"type": "set_thinking", "sid": sid, "level": "medium"}));

    // This model has no medium.
    let from = app.mark();
    app.send(json!({"type": "set_model", "sid": sid, "provider": "fakeprov", "modelId": "fake-smart", "label": "Fake Smart"}));
    app.wait_meta(from, &sid, "the levels of the other model", |meta| {
        meta["thinkingLevels"] == json!(["low", "high"]) && meta["thinkingLevel"] == "high"
    });
    let from = app.mark();
    app.send(json!({"type": "set_thinking", "sid": sid, "level": "low"}));
    app.wait_meta(from, &sid, "a level it has", |meta| meta["thinkingLevel"] == "low");
    app.send(json!({"type": "set_thinking", "sid": sid, "level": "medium"}));
    app.listen(Duration::from_millis(500));
    let latest = app.frames[from..].iter().rfind(|f| f["type"] == "meta" && f["sid"] == *sid).unwrap();
    assert_eq!(latest["meta"]["thinkingLevel"], "high", "it shows a level that is not in use");
}

#[test]
fn pi_asks_once_it_has_limits_and_keeps_them() {
    if !fake() {
        return;
    }
    let mut bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    app.wait_meta(0, &sid, "no limits", |meta| meta["access"] == "full");
    app.turn(&sid, "TOOL one", "L1");
    let last = |app: &mut support::Client| text(app.messages(&sid).last().unwrap(), "text").to_owned();
    assert_eq!(last(&mut app), "The tool said hi.");

    app.send(json!({"type": "set_access", "sid": sid, "access": "edits"}));
    let from = app.prompt(&sid, "TOOL two", "L2");
    let asked = app.wait_meta(from, &sid, "a question", |meta| meta["dialog"].is_object());
    let dialog = &asked["dialog"];
    assert_eq!((text(dialog, "title"), text(dialog, "message")), ("Run this command?", "echo hi"));
    app.send(json!({"type": "ui_response", "sid": sid, "id": dialog["id"], "value": "Don't allow"}));
    app.wait_done(from, &sid);
    assert_eq!(last(&mut app), "It was refused.");

    bridge.restart();
    let mut app = bridge.connect();
    app.open(&sid);
    let is_limited = |f: &Value| f["type"] == "session" && f["sid"] == *sid && f["meta"]["access"] == "edits";
    app.wait(0, "the limits of before", is_limited);
}

#[test]
fn a_pi_with_limits_that_would_not_ask_is_not_used() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start_with(vec![("FAKE_ASKS_NOT".into(), "1".into())]);
    let mut app = bridge.connect();
    let from = app.mark();
    app.send(json!({"type": "new", "cwd": bridge.project("a"), "access": "ask", "localId": "n"}));
    let sid = text(&app.wait_type(from, "created"), "sid").to_owned();
    app.prompt(&sid, "TOOL", "L1");
    app.wait(from, "that it was not delivered", |f| f["type"] == "toast" && f.to_string().contains("not delivered"));
    assert!(app.messages(&sid).iter().all(|message| message["role"] == "user"));
}

#[test]
fn only_an_empty_chat_can_change_folder() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    app.wait(0, "the model catalog", |f| f["models"].as_array().is_some_and(|models| !models.is_empty()));
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let folder = json!(bridge.project("b"));
    let from = app.mark();
    app.send(json!({"type": "set_model", "sid": sid, "provider": "fakeprov", "modelId": "fake-smart", "label": "Fake Smart"}));
    app.wait_meta(from, &sid, "the chosen model", |meta| meta["model"]["modelId"] == "fake-smart");
    app.send(json!({"type": "set_cwd", "sid": sid, "cwd": folder, "id": "move"}));
    let moved = app.wait_meta(from, &sid, "the new folder", |meta| meta["cwd"] == folder);
    assert_eq!(moved["model"]["modelId"], "fake-smart", "the model was lost");

    let from = app.mark();
    app.turn(&sid, "where am I", "L1");
    app.listen(Duration::from_millis(300));
    let latest = app.frames[from..].iter().rfind(|f| f["type"] == "meta" && f["sid"] == *sid).unwrap();
    assert_eq!(latest["meta"]["cwd"], folder);
    assert_eq!(latest["meta"]["model"]["modelId"], "fake-smart");

    let from = app.mark();
    app.send(json!({"type": "set_cwd", "sid": sid, "cwd": bridge.project("a"), "id": "again"}));
    let refused = app.wait_type(from, "error");
    assert_eq!((text(&refused, "cmd"), text(&refused, "id")), ("set_cwd", "again"));
}

#[test]
fn unknown_requests_are_errors_and_old_ones_are_ignored() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    app.send(json!({"type": "get_state", "id": "old"}));
    app.send(json!({"type": "switch_session", "sessionPath": "/nope"}));
    app.send(json!({"type": "bogus", "id": "x"}));
    app.send(json!({"type": "open", "sid": "does-not-exist"}));
    app.wait(0, "an error for open", |f| f["type"] == "error" && f["cmd"] == "open" && f["sid"] == "does-not-exist");
    let errors: Vec<_> = app.frames.iter().filter(|f| f["type"] == "error").map(|f| text(f, "cmd")).collect();
    assert_eq!(errors, ["bogus", "open"]);
}

#[test]
fn a_chat_survives_a_crash_of_pi() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let from = app.prompt(&sid, "CRASH now", "L1");
    app.wait(from, "a toast about it", |f| f["type"] == "toast" && text(f, "text").contains("stopped unexpectedly"));
    app.wait_done(from, &sid);
    app.wait_meta(from, &sid, "the chat to be idle", |meta| meta["busy"] == false);
    app.turn(&sid, "after crash", "L2");
    let messages = app.messages(&sid);
    assert!(messages.iter().any(|m| m["id"] == "L2"));
    assert_eq!(messages.last().unwrap()["text"], "Echo: after crash");
}

#[test]
fn chats_continue_after_a_bridge_restart() {
    let mut bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    app.turn(&sid, "hello there TOOL", "L1");
    app.turn(&sid, "more", "L2");
    let before = app.messages(&sid);
    bridge.restart();

    let mut app = bridge.connect();
    let listed = app.wait(0, "the chat in the sidebar", |f| {
        f["type"] == "sessions" && f["sessions"].as_array().unwrap().iter().any(|s| s["sid"] == *sid)
    });
    let row = listed["sessions"].as_array().unwrap().iter().find(|s| s["sid"] == *sid).unwrap();
    assert!(text(row, "preview").starts_with("hello there"), "{row}");
    let snapshot = app.open(&sid);
    let reloaded = snapshot["messages"].as_array().unwrap();
    assert_eq!(roles_and_texts(reloaded), roles_and_texts(&before));
    assert!(!text(&snapshot["meta"]["model"], "modelId").is_empty(), "the model was not read back");

    app.turn(&sid, "continue after restart", "L3");
    let messages = app.messages(&sid);
    assert_eq!(roles_and_texts(&messages[..reloaded.len()]), roles_and_texts(reloaded));
    let last = messages.last().unwrap();
    assert!(last["role"] == "assistant" && last["isStreaming"] != true, "{last}");
    if fake() {
        assert_eq!(messages.len(), reloaded.len() + 2);
    }
    assert_eq!(bridge.session_files(&sid), 1, "the chat was split over several files");
}

#[test]
fn a_reply_goes_on_while_the_bridge_is_gone() {
    if !fake() {
        return;
    }
    let mut bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    app.turn(&sid, "first TOOL", "L1");
    let from = app.prompt(&sid, "SLOW one two three four five", "L2");
    app.wait_text(from, &sid);
    app.send(json!({"type": "prompt", "sid": sid, "text": "and then", "localId": "L3", "whenDone": true}));
    app.wait_meta(from, &sid, "the waiting message", |meta| meta["queue"][0]["text"] == "and then");
    // Once in the middle of it, and once for longer than it takes.
    bridge.restart();
    let mut app = bridge.connect();
    let snapshot = app.open(&sid);
    assert_eq!(snapshot["meta"]["busy"], true, "{}", snapshot["meta"]);
    bridge.kill();
    std::thread::sleep(Duration::from_secs(9));
    bridge.launch();
    let mut app = bridge.connect();
    app.open(&sid);
    app.wait(0, "the reply to the one that waited", |f| f.to_string().contains("Echo: and then"));
    let messages = app.messages(&sid);
    let users: Vec<_> = messages.iter().filter(|m| m["role"] == "user").map(|m| text(m, "id")).collect();
    assert_eq!(users, ["L1", "L2", "L3"]);
    let slow = messages.iter().position(|m| m["id"] == "L2").unwrap() + 1;
    // What a reply says without any restart.
    let mut other = Bridge::start();
    let mut calm = other.connect();
    let (calm_sid, _) = calm.new_chat(&other.project("a"));
    calm.turn(&calm_sid, "SLOW one two three four five", "L2");
    assert_eq!(messages[slow]["text"], calm.messages(&calm_sid)[1]["text"]);
    other.kill_all();

    // A question waits for its answer all the same.
    let from = app.prompt(&sid, "ASK me", "L4");
    app.wait_meta(from, &sid, "a question", |meta| meta["dialog"]["id"].is_string());
    bridge.restart();
    let mut app = bridge.connect();
    let dialog = app.open(&sid)["meta"]["dialog"].clone();
    assert!(dialog["id"].is_string(), "{dialog}");

    // Switched off in the middle, it says so.
    bridge.kill_all();
    bridge.launch();
    bridge.restart();
    let mut app = bridge.connect();
    let meta = app.open(&sid)["meta"].clone();
    assert_eq!((&meta["busy"], &meta["problem"]["interrupted"]), (&json!(false), &json!(true)), "{meta}");
    app.turn(&sid, "go on", "L5");
    assert_eq!(app.messages(&sid).last().unwrap()["text"], "Echo: go on");
}

#[test]
fn a_queued_message_waits_and_can_be_changed_or_sent_early() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let queue = |app: &mut support::Client, text: &str, id: &str| {
        app.send(json!({"type": "prompt", "sid": sid, "text": text, "localId": id, "whenDone": true}));
    };
    let from = app.prompt(&sid, "SLOW first", "q1");
    app.wait_text(from, &sid);
    queue(&mut app, "second", "q2");
    queue(&mut app, "third", "q3");
    let texts = |meta: &Value| -> Vec<String> {
        meta["queue"].as_array().into_iter().flatten().map(|prompt| text(prompt, "text").to_owned()).collect()
    };
    app.wait_meta(from, &sid, "both to wait", |meta| texts(meta) == ["second", "third"]);
    app.send(json!({"type": "unqueue", "sid": sid, "message": "q2"}));
    app.wait_meta(from, &sid, "one to be gone", |meta| texts(meta) == ["third"]);
    let done = app.mark();
    app.wait(done, "the third message", |f| f["type"] == "m" && f["msg"]["id"] == "q3");
    app.wait_done(done, &sid);
    let messages = app.messages(&sid);
    let said: Vec<_> = roles_and_texts(&messages).into_iter().filter(|(role, _)| *role == "user").collect();
    assert_eq!(said, [("user", "SLOW first"), ("user", "third")]);
}

#[test]
fn stopping_keeps_what_waits_even_over_a_restart() {
    let mut bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    app.turn(&sid, "hello", "s1");
    let from = app.prompt(&sid, "SLOW", "s2");
    app.wait_text(from, &sid);
    app.send(json!({"type": "prompt", "sid": sid, "text": "later", "localId": "s3", "whenDone": true}));
    app.wait_meta(from, &sid, "it to wait", |meta| meta["queue"].as_array().is_some_and(|q| q.len() == 1));
    app.send(json!({"type": "abort", "sid": sid}));
    app.wait_meta(from, &sid, "the chat to be idle", |meta| meta["busy"] == false);
    app.listen(Duration::from_millis(400));
    assert!(!app.messages(&sid).iter().any(|m| m["id"] == "s3"), "it was sent after a stop");
    bridge.restart();
    let mut app = bridge.connect();
    assert_eq!(app.open(&sid)["meta"]["queue"][0]["text"], "later");
    let from = app.mark();
    app.send(json!({"type": "send_queued", "sid": sid, "message": "s3"}));
    app.wait(from, "the message", |f| f["type"] == "m" && f["msg"]["id"] == "s3");
    app.wait_done(from, &sid);
}

#[test]
fn a_chat_branches_from_any_message() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    app.turn(&sid, "first", "b1");
    app.turn(&sid, "second", "b2");
    let mut branch = |command: Value| {
        let from = app.mark();
        let mut command = command;
        command["type"] = json!("branch");
        command["sid"] = json!(sid);
        app.send(command);
        let new = text(&app.wait_type(from, "created"), "sid").to_owned();
        app.wait(from, "its messages", |f| f["type"] == "session" && f["sid"] == *new);
        let messages = app.messages(&new);
        let users: Vec<_> =
            messages.iter().filter(|m| m["role"] == "user").map(|m| text(m, "text").to_owned()).collect();
        (new, users)
    };
    let (edited, users) = branch(json!({"message": "b2", "edit": true}));
    assert_eq!(users, ["first"]);
    assert_eq!(branch(json!({"message": "b1"})).1, ["first"]);
    assert_eq!(branch(json!({"message": "b1", "edit": true})).1, Vec::<String>::new());
    // A chat of the list, without a message: all of it.
    assert_eq!(branch(json!({})).1, ["first", "second"]);
    app.open(&edited);
    app.turn(&edited, "another way", "b3");
    let ended = app.messages(&edited);
    assert_eq!(ended.iter().filter(|m| m["role"] == "user").count(), 2);
}

#[test]
fn a_chat_that_works_branches_without_the_turn_that_goes_on() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let from = app.mark();
    app.send(json!({"type": "branch", "sid": sid}));
    assert!(text(&app.wait_type(from, "error"), "message").contains("nothing in this chat"));
    app.turn(&sid, "first", "w1");
    let from = app.mark();
    app.send(json!({"type": "prompt", "sid": sid, "text": "SLOW", "localId": "w2"}));
    app.wait(from, "it to work", |f| f["type"] == "a" && f["sid"] == *sid);
    let from = app.mark();
    app.send(json!({"type": "branch", "sid": sid}));
    let new = text(&app.wait_type(from, "created"), "sid").to_owned();
    app.wait(from, "its messages", |f| f["type"] == "session" && f["sid"] == *new);
    let said = app.messages(&new);
    assert_eq!(said.iter().filter(|m| m["role"] == "user").count(), 1, "{said:?}");
}

#[test]
fn a_folder_for_a_project_is_made_and_looked_into() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let project = bridge.project("a");
    let mut ask = |command: Value| {
        let from = app.mark();
        app.send(command);
        app.wait_type(from, "dir_listing")
    };
    let made = ask(json!({"type": "make_dir", "path": project, "name": " new one "}));
    assert!(made["made"] == true && text(&made, "path").ends_with("new one"), "{made}");
    assert!(std::path::Path::new(text(&made, "path")).is_dir());
    let all = ask(json!({"type": "list_dir", "path": project}));
    assert!(all["entries"].as_array().unwrap().iter().any(|e| e["name"] == "new one") && all["problem"].is_null());
    for name in ["new one", "", "..", ".hidden", "a/b", "a\\b"] {
        let refused = ask(json!({"type": "make_dir", "path": project, "name": name}));
        assert!(refused["problem"].is_string(), "{name}: {refused}");
    }
    assert!(ask(json!({"type": "list_dir", "path": made["path"].to_string()}))["problem"].is_string());
}

#[test]
fn chats_are_found_by_what_was_said_and_can_be_put_aside() {
    let mut bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    app.turn(&sid, "about the walrus", "f1");
    app.turn(&sid, "something else", "f2");
    let from = app.mark();
    app.send(json!({"type": "search", "query": "WALRUS"}));
    let found = app.wait(from, "the chat", |f| f["type"] == "found" && f["complete"] == true);
    assert_eq!(found["chats"][0]["sid"], *sid);
    assert!(text(&found["chats"][0], "snippet").contains("walrus"));
    app.send(json!({"type": "find", "sid": sid, "query": "Walrus"}));
    let matches = app.wait_type(from, "matches");
    // The fake agent repeats what it is told.
    assert_eq!(matches["at"][0], 0);

    app.send(json!({"type": "mark", "sid": sid, "pinned": true, "archived": true}));
    let marked = |f: &Value| {
        let rows = f["sessions"].as_array().into_iter().flatten();
        rows.into_iter().any(|row| row["sid"] == *sid && row["pinned"] == true && row["archived"] == true)
    };
    app.wait(from, "the marks", marked);
    bridge.restart();
    let mut app = bridge.connect();
    app.wait(0, "the marks after a restart", marked);
}

#[test]
fn a_chat_of_pi_goes_back_and_forth_in_its_file() {
    if !fake() {
        return;
    }
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    app.turn(&sid, "one", "L1");
    app.turn(&sid, "two", "L2");
    let from = app.mark();
    app.send(json!({"type": "go_back", "sid": sid, "message": "L2"}));
    assert_eq!(app.wait_type(from, "went_back")["text"], "two");
    app.turn(&sid, "other", "L3");
    let said = |app: &support::Client| {
        let prompts = app.messages(&sid).into_iter().filter(|m| m["role"] == "user");
        prompts.map(|m| text(&m, "text").to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(said(&app), ["one", "other"]);
    let file = std::fs::read_dir(bridge.dir.join("sessions"))
        .unwrap()
        .flatten()
        .find(|f| f.file_name().to_string_lossy().contains(&*sid));
    let written = std::fs::read_to_string(file.expect("one file, under the same name").path()).unwrap();
    assert!(written.contains("other") && !written.contains("\"two\""), "{written}");
    app.send(json!({"type": "version", "sid": sid, "message": "L3", "to": 1}));
    app.listen(Duration::from_millis(500));
    assert_eq!(said(&app), ["one", "two"]);
    app.turn(&sid, "after two", "L4");
    assert_eq!(said(&app), ["one", "two", "after two"]);
}

#[test]
fn an_agent_keeps_the_name_it_was_given_over_a_restart() {
    if !fake() {
        return;
    }
    let mut bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    app.turn(&sid, "hello", "L1");
    let from = app.mark();
    app.send(json!({"type": "start_beside", "sid": sid, "text": "a long task", "name": "Short", "id": "1"}));
    let child = text(&app.wait_type(from, "started_beside"), "block").to_owned();
    app.wait(from, "it to be done", |f| f["type"] == "status" && f["sid"] == *child && f["done"] == true);
    // Nothing is left of the running agent, only its own file, which has no name in it.
    bridge.kill();
    std::fs::remove_dir_all(bridge.dir.join("state/live")).ok();
    bridge.launch();
    let mut app = bridge.connect();
    let is_named = |f: &Value| {
        f["sessions"].as_array().into_iter().flatten().any(|row| row["sid"] == *child && row["name"] == "Short")
    };
    app.wait(0, "its name in the list", is_named);
    assert_eq!(app.open(&child)["meta"]["name"], "Short");
}
