//! `tive action`: what is asked of a window comes to the one in front last, and an
//! agent has to be allowed first.

mod support;

use serde_json::{Value, json};
use support::{Bridge, text};

#[test]
fn an_action_goes_to_the_window_in_front_and_an_agent_asks_first() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let mut tool = bridge.connect();
    let kind = |id: &'static str| move |frame: &Value| frame["id"] == id;
    // Nobody is there to do it.
    tool.send(json!({"type": "action", "id": "a0", "action": "new-chat"}));
    assert_eq!(tool.wait(0, "a no", kind("a0"))["code"], "away");

    let mut other = bridge.connect();
    other.send(json!({"type": "app_host"}));
    std::thread::sleep(std::time::Duration::from_millis(100));
    app.send(json!({"type": "app_host"}));
    std::thread::sleep(std::time::Duration::from_millis(100));
    tool.send(json!({"type": "action", "id": "a1", "action": "tab 2"}));
    let ask = app.wait(0, "the action", |frame| frame["type"] == "app_ask");
    assert_eq!((text(&ask, "action"), &ask["byAgent"]), ("tab 2", &json!(false)));
    app.send(json!({"type": "app_answer", "from": ask["from"], "id": ask["id"], "answer": {"done": "Tab"}}));
    assert_eq!(tool.wait(0, "the answer", kind("a1"))["answer"]["done"], "Tab");
    assert_eq!(other.count(0, |frame| frame["type"] == "app_ask"), 0);

    app.send(json!({"type": "new", "agent": "opencode", "localId": "n", "cwd": bridge.project("a")}));
    let sid = text(&app.wait_type(0, "created"), "sid").to_owned();
    let from = app.mark();
    tool.send(json!({"type": "action", "id": "a2", "sid": sid, "action": "fill"}));
    let meta = app.wait_meta(from, &sid, "the question", |meta| meta["dialog"].is_object());
    assert_eq!(meta["dialog"]["message"], "fill");
    assert_eq!(app.count(from, |frame| frame["type"] == "app_ask"), 0);
    app.send(json!({"type": "ui_response", "sid": sid, "value": "No"}));
    assert_eq!(tool.wait(0, "a no", kind("a2"))["type"], "error");
    // The list is only read.
    tool.send(json!({"type": "action", "id": "a3", "sid": sid}));
    let ask = app.wait(from, "the list", |frame| frame["type"] == "app_ask");
    assert_eq!(ask["byAgent"], true);
}
