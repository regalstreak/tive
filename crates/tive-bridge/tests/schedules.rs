//! Schedules: creating, running, editing, and what a restart keeps.

mod support;

use serde_json::{Value, json};
use support::{Bridge, Client, fake, text};

#[track_caller]
fn save(app: &mut Client, schedule: Value) -> Value {
    let from = app.mark();
    app.send(json!({"type": "save_schedule", "id": "save", "schedule": schedule}));
    app.wait_type(from, "schedule_saved")["schedule"].clone()
}

/// Runs a schedule now and returns the id of its chat.
#[track_caller]
fn run(app: &mut Client, schedule: &Value) -> String {
    let from = app.mark();
    app.send(json!({"type": "run_schedule", "id": "run", "scheduleId": schedule["id"]}));
    app.wait_type(from, "schedule_ran")["sid"].as_str().unwrap().to_owned()
}

fn triage(bridge: &Bridge) -> Value {
    let mut schedule = json!({"name": "Daily triage", "prompt": "TOOL check the build", "cadence": "daily@09:00",
        "tz": "Asia/Kolkata", "cwd": bridge.project("b")});
    if fake() {
        schedule["model"] = json!({"provider": "fakeprov", "modelId": "fake-smart", "label": "Fake Smart"});
    }
    schedule
}

fn in_future(time: &Value) -> bool {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
    time.as_u64().is_some_and(|time| u128::from(time) > now)
}

#[test]
fn bad_schedules_are_refused_with_a_reason() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    assert_eq!(app.wait_type(0, "schedules")["schedules"], json!([]));
    for (what, schedule) in [
        ("an empty name", json!({"name": "", "prompt": "x", "cadence": "1h"})),
        ("an empty prompt", json!({"name": "n", "prompt": "", "cadence": "1h"})),
        ("nonsense", json!({"name": "n", "prompt": "x", "cadence": "sometimes"})),
        ("too often", json!({"name": "n", "prompt": "x", "cadence": "1m"})),
        ("an unknown timezone", json!({"name": "n", "prompt": "x", "cadence": "0 9 * * *", "tz": "Mars/Olympus"})),
    ] {
        let from = app.mark();
        app.send(json!({"type": "save_schedule", "id": what, "schedule": schedule}));
        let error = app.wait(from, what, |f| f["type"] == "error" || f["type"] == "schedule_saved");
        assert_eq!((text(&error, "cmd"), text(&error, "id")), ("save_schedule", what), "{what} was accepted");
        assert!(!text(&error, "message").is_empty(), "no reason given for {what}");
    }
}

#[test]
fn a_run_is_an_ordinary_chat() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    app.wait(0, "the model catalog", |f| f["models"].as_array().is_some_and(|models| !models.is_empty()));
    let from = app.mark();
    let schedule = save(&mut app, triage(&bridge));
    assert!(!text(&schedule, "id").is_empty());
    assert_eq!(schedule["cron"], "0 9 * * *");
    assert_eq!(schedule["cadenceLabel"], "daily at 09:00");
    assert_eq!(schedule["enabled"], true);
    assert!(in_future(&schedule["nextRunAt"]), "{schedule}");
    let pushed = app.wait(from, "the new list", |f| f["type"] == "schedules" && f["schedules"][0].is_object());
    assert_eq!(pushed["schedules"][0]["name"], "Daily triage");

    let from = app.mark();
    let sid = run(&mut app, &schedule);
    assert!(uuid::Uuid::parse_str(&sid).is_ok(), "{sid} is not a uuid");
    app.wait(from, "a busy status", |f| f["type"] == "status" && f["sid"] == *sid && f["busy"] == true);
    let done = app.wait_done(from, &sid);
    assert_eq!(done["name"], "Daily triage");
    assert!(!text(&done, "snippet").is_empty(), "nothing to put in a notification: {done}");

    let meta = app.open(&sid)["meta"].clone();
    assert_eq!((text(&meta["origin"], "kind"), text(&meta["origin"], "name")), ("schedule", "Daily triage"));
    assert_eq!(meta["cwd"], json!(bridge.project("b")));
    if fake() {
        assert_eq!(meta["model"]["modelId"], "fake-smart");
    }
    let messages = app.messages(&sid);
    assert!(messages.iter().any(|m| m["role"] == "user" && text(m, "text").contains("check the build")));
    assert!(messages.iter().any(|m| m["role"] == "assistant" && !text(m, "text").is_empty()));
    app.wait(from, "a marked chat in the sidebar", |f| {
        let mut sessions = f["sessions"].as_array().into_iter().flatten();
        sessions.any(|s| s["sid"] == *sid && s["origin"]["kind"] == "schedule")
    });
    app.wait(from, "the run in the schedule's history", |f| {
        let schedule = &f["schedules"][0];
        schedule["lastStatus"] == "ok" && schedule["lastSid"] == *sid && schedule["runs"][0]["sid"] == *sid
    });
}

#[test]
fn an_edited_schedule_can_be_sent_straight_back() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let mut schedule =
        save(&mut app, json!({"name": "Slow job", "prompt": "SLOW work", "cadence": "1h", "cwd": bridge.project("a")}));
    let from = app.mark();
    let sid = run(&mut app, &schedule);
    app.wait(from, "a busy status", |f| f["type"] == "status" && f["sid"] == *sid && f["busy"] == true);
    let cron = schedule["cron"].clone();
    schedule["enabled"] = false.into();
    let disabled = save(&mut app, schedule);
    assert_eq!(disabled["cron"], cron);
    assert_eq!(disabled["enabled"], false);
    assert!(disabled["nextRunAt"].is_null(), "{disabled}");
}

#[test]
fn schedules_and_deletions_survive_a_restart() {
    let mut bridge = Bridge::start();
    let mut app = bridge.connect();
    app.wait(0, "the model catalog", |f| f["models"].as_array().is_some_and(|models| !models.is_empty()));
    let schedule = save(&mut app, triage(&bridge));
    save(&mut app, json!({"name": "Off", "prompt": "x", "cadence": "1h", "enabled": false}));
    let from = app.mark();
    let sid = run(&mut app, &schedule);
    app.wait(from, "the run to be recorded", |f| {
        f["schedules"].as_array().into_iter().flatten().any(|s| s["lastSid"] == *sid && s["lastStatus"] == "ok")
    });
    bridge.restart();
    assert!(bridge.schedules_file().exists());

    let mut app = bridge.connect();
    let list = app.wait_type(0, "schedules")["schedules"].as_array().unwrap().clone();
    assert_eq!(list.len(), 2);
    let find = |name: &str| list.iter().find(|s| s["name"] == name).unwrap();
    let kept = find("Daily triage");
    for field in ["id", "cron", "tz", "cwd", "model", "prompt"] {
        assert_eq!(kept[field], schedule[field], "{field} changed");
    }
    assert_eq!(kept["runs"][0]["sid"], *sid);
    assert!(in_future(&kept["nextRunAt"]), "{kept}");
    assert_eq!(find("Off")["enabled"], false);

    let from = app.mark();
    app.send(json!({"type": "delete_schedule", "id": "delete", "scheduleId": schedule["id"]}));
    assert_eq!(app.wait_type(from, "schedule_deleted")["ok"], true);
    let gone = |f: &Value| f["type"] == "schedules" && f["schedules"].as_array().unwrap().len() == 1;
    app.wait(from, "the shorter list", gone);
    bridge.restart();
    let list = bridge.connect().wait_type(0, "schedules");
    assert!(gone(&list), "the deleted schedule came back: {list}");
}

#[test]
fn a_damaged_file_does_not_stop_the_bridge() {
    let mut bridge = Bridge::start();
    bridge.kill();
    std::fs::write(bridge.schedules_file(), "{ this is not json").unwrap();
    bridge.launch();
    assert_eq!(bridge.connect().wait_type(0, "schedules")["schedules"], json!([]));
}
