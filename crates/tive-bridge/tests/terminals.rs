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
fn a_command_gets_a_terminal_that_says_how_it_ended() {
    // Nobody said that they trust the folder, but they typed the command themselves.
    let mut bridge = Bridge::start_with(vec![("TIVE_TRUSTED".into(), String::new())]);
    let project = bridge.project("shell");
    std::fs::create_dir_all(&project).unwrap();
    let config = json!({"port": bridge.port(), "token": support::TOKEN}).to_string();
    std::fs::write(bridge.dir.join("state/config.json"), config).unwrap();
    let mut app = bridge.connect();
    app.new_chat(&project);
    let tive = |words: &[&str]| {
        let ran = std::process::Command::new(env!("CARGO_BIN_EXE_tive-bridge"))
            .args(words)
            .current_dir(&project)
            // Whoever runs the tests may do so in a chat of Tive.
            .env_remove("TIVE_CHAT")
            .env("TIVE_HOME", bridge.dir.join("state"))
            .output()
            .unwrap();
        let said = [ran.stdout, ran.stderr].map(|said| String::from_utf8_lossy(&said).into_owned());
        (ran.status.code(), said.join(""))
    };
    let (code, said) = tive(&["run", "--wait", "--", "echo", "two words"]);
    assert!(code == Some(0) && said.contains("two words"), "{code:?} {said}");
    let (code, said) = tive(&["run", "--name", "tests", "--wait", "--", "echo failing; exit 3"]);
    assert!(code == Some(3) && said.contains("failing") && said.contains("ended with 3"), "{code:?} {said}");
    tive(&["run", "--name", "once", "--", "echo once; sleep 60"]);
    let (_, server) = tive(&["run", "--name", "server", "--again", "--", "echo up; sleep 60"]);
    let (code, said) = tive(&["terminal", "wait", server.trim(), "up"]);
    assert_eq!(code, Some(0), "{said}");
    // One that ends while no bridge is there.
    tive(&["run", "--name", "short", "--again", "--", "sleep 1; exit 4"]);
    bridge.kill();
    std::thread::sleep(Duration::from_millis(1500));
    bridge.launch();
    let mut app = bridge.connect();
    app.send(json!({"type": "terminals"}));
    let ended = |one: &Value| one["name"] == "short" && one["job"]["code"] == 4;
    app.wait(0, "how it ended", |f| f["type"] == "terminals" && f["terminals"].as_array().unwrap().iter().any(ended));
    bridge.stop();
    bridge.kill_all();
    bridge.launch();

    let mut app = bridge.connect();
    app.send(json!({"type": "terminals"}));
    let all = app.wait_type(0, "terminals")["terminals"].clone();
    let job = |name: &str| all.as_array().unwrap().iter().find(|one| one["name"] == name).unwrap()["job"].clone();
    assert_eq!((&job("tests")["has_ended"], &job("tests")["code"]), (&json!(true), &json!(3)));
    assert_eq!(job("server")["has_ended"], false, "a server starts again");
    assert_eq!(
        (&job("once")["has_ended"], &job("once")["code"]),
        (&json!(true), &Value::Null),
        "and nothing else does"
    );
}

#[test]
fn a_terminal_closed_by_hand_comes_back_still_running() {
    let bridge = Bridge::start();
    let project = bridge.project("undo");
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let from = app.mark();
    app.send(json!({"type": "terminal_new", "sid": sid}));
    let id = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    view(&mut app, &id);
    run(&mut app, &id, "KEPT=still-$((40+2)); echo set$((40+2))");
    read_until(&mut app, &id, from, "set42");

    let close = |app: &mut Client, undo: bool| {
        let from = app.mark();
        app.send(json!({"type": "terminal_close", "terminal": id, "undo": undo}));
        app.wait(from, "it to be gone", |f| f["type"] == "terminals" && f["terminals"] == json!([]));
        from
    };
    let from = close(&mut app, true);
    assert_eq!(app.wait_type(from, "terminal_closed")["name"], "Terminal");
    let from = app.mark();
    app.send(json!({"type": "terminal_reopen", "terminal": id}));
    assert_eq!(app.wait_type(from, "terminal_started")["terminal"], *id);
    view(&mut app, &id);
    run(&mut app, &id, "echo $KEPT");
    read_until(&mut app, &id, from, "still-42");

    // As `tive close` does it, which is for good.
    close(&mut app, false);
    let from = app.mark();
    app.send(json!({"type": "terminal_reopen", "terminal": id, "id": 3}));
    app.wait(from, "that it has ended", |f| f["type"] == "error" && f["id"] == 3);
}

#[test]
fn a_picture_is_pasted_as_the_path_of_a_file() {
    let bridge = Bridge::start();
    let project = bridge.project("picture");
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let from = app.mark();
    app.send(json!({"type": "terminal_new", "sid": sid}));
    let terminal = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    view(&mut app, &terminal);
    // Says so once it really reads. What is typed says it in two parts.
    run(&mut app, &terminal, "printf 'rea''dy'; read -r p; echo \"got $(wc -c < $p | tr -d ' ') bytes\"");
    read_until(&mut app, &terminal, from, "ready");
    let from = app.mark();
    let data = BASE64_STANDARD.encode(b"12345");
    let picture = json!({"type": "terminal_picture", "terminal": terminal, "mimeType": "image/png", "data": data});
    app.send(picture.clone());
    read_until(&mut app, &terminal, from, ".png");
    run(&mut app, &terminal, "");
    read_until(&mut app, &terminal, from, "got 5 bytes");
    let mut wrong = picture;
    wrong["mimeType"] = "text/html".into();
    app.send(wrong);
    app.wait_type(from, "error");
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
    let write =
        |modified: u64| json!({"type": "write_file", "sid": sid, "path": "a.txt", "text": "two", "modified": modified});
    app.send(write(file["modified"].as_u64().unwrap()));
    assert!(app.wait_type(from, "file_saved")["problem"].is_null());
    assert_eq!(std::fs::read_to_string(project.join("a.txt")).unwrap(), "two");
    // Someone else was there first: it is said so, and only goes over that if the user wants it.
    std::fs::write(project.join("a.txt"), "theirs").unwrap();
    let from = app.mark();
    let mut late = write(1);
    app.send(late.clone());
    assert_eq!(app.wait_type(from, "file_saved")["changed"], true);
    assert_eq!(std::fs::read_to_string(project.join("a.txt")).unwrap(), "theirs");
    late["anyway"] = true.into();
    let from = app.mark();
    app.send(late);
    assert!(app.wait_type(from, "file_saved")["problem"].is_null());
    assert_eq!(std::fs::read_to_string(project.join("a.txt")).unwrap(), "two");
    // Agents can ask what is looked at.
    app.send(json!({"type": "selected", "sid": sid}));
    assert!(app.wait_type(from, "selected")["path"].is_null());
    app.send(json!({"type": "looking_at", "sid": sid, "path": "a.txt", "lines": [1, 2]}));
    let from = app.mark();
    app.send(json!({"type": "selected", "sid": sid}));
    let seen = app.wait_type(from, "selected");
    assert_eq!((&seen["path"], &seen["lines"]), (&json!("a.txt"), &json!([1, 2])));
    app.send(json!({"type": "read_file", "sid": sid, "path": "../../etc/hosts"}));
    app.wait(from, "a refusal", |f| f["type"] == "file" && f["problem"].is_string());
}

#[test]
fn a_tab_is_called_what_its_program_says_and_shows_that_it_rang() {
    let bridge = Bridge::start();
    let project = bridge.project("titles");
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let from = app.mark();
    app.send(json!({"type": "terminal_new", "sid": sid, "run": "printf '\\033]2;cargo test\\007\\007'; read x; printf '\\033]2;me@mac:~/shop\\007'; sleep 5"}));
    let terminal = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    app.wait(from, "its title", |f| {
        f["type"] == "terminals" && f["terminals"][0]["title"] == "cargo test" && f["terminals"][0]["rang"] == true
    });
    let from = app.mark();
    run(&mut app, &terminal, "");
    app.wait(from, "that it was heard, and the prompt", |f| {
        f["type"] == "terminals" && f["terminals"][0]["title"].is_null() && f["terminals"][0]["rang"] == false
    });
}

#[test]
fn a_shell_says_where_it_is_and_one_beside_it_begins_there() {
    let bridge = Bridge::start();
    std::fs::create_dir_all(bridge.project("where").join("deep")).unwrap();
    let project = bridge.project("where").canonicalize().unwrap();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let from = app.mark();
    app.send(json!({"type": "terminal_new", "sid": sid}));
    let first = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    // Fish says it by itself; for others the line does.
    let deep = project.join("deep");
    run(&mut app, &first, &format!("cd deep; printf '\\033]7;file://localhost{}\\007'", deep.display()));
    app.wait(from, "where it is", |f| {
        f["type"] == "terminals" && f["terminals"][0]["at"].as_str().is_some_and(|at| at.ends_with("/deep"))
    });
    let from = app.mark();
    app.send(json!({"type": "terminal_new", "sid": sid, "beside": first}));
    let second = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    view(&mut app, &second);
    let from = app.mark();
    run(&mut app, &second, "echo at=$PWD");
    assert!(read_until(&mut app, &second, from, "/where/deep").contains("/where/deep"));
}

#[test]
fn a_terminal_says_which_port_its_program_listens_on() {
    // A program of the system does not show its environment on a Mac.
    let python = std::process::Command::new("python3").args(["-c", "import sys; print(sys.executable)"]).output();
    let python = python.map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned()).unwrap_or_default();
    if python.is_empty()
        || cfg!(target_os = "macos")
            && (python.starts_with("/usr") && !python.starts_with("/usr/local")
                || python.contains("Xcode")
                || python.contains("CommandLineTools"))
    {
        return eprintln!("no Python here that shows what it was started with");
    }
    let bridge = Bridge::start();
    let project = bridge.project("a");
    std::fs::create_dir_all(&project).unwrap();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let from = app.mark();
    app.send(
        json!({"type": "terminal_new", "sid": sid, "name": "web", "run": format!("python3 -u -m http.server {port}")}),
    );
    let terminal = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    let has = |ports: Value| move |f: &Value| f["type"] == "terminals" && f["terminals"][0]["ports"] == ports;
    app.wait(from, "its port", has(json!([port])));
    let from = app.mark();
    app.send(json!({"type": "terminal_input", "terminal": terminal, "data": BASE64_STANDARD.encode("\u{3}")}));
    app.wait(from, "the port to be gone", has(json!([])));
}

#[test]
fn a_large_paste_arrives_whole() {
    let bridge = Bridge::start();
    let project = bridge.project("a");
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let from = app.mark();
    app.send(json!({"type": "terminal_new", "sid": sid}));
    let terminal = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    view(&mut app, &terminal);
    // A program that is slow to begin with, and reads until a line that ends it.
    run(&mut app, &terminal, "stty -echo; echo ready$((40+2)); sleep 1; sed '/^END$/q' > big; echo read$((40+2))");
    read_until(&mut app, &terminal, from, "ready42");
    let lines: String = (0..20_000).map(|at| format!("line {at} {}\r", "x".repeat(40))).collect();
    let at = app.mark();
    app.send(json!({"type": "terminal_input", "terminal": terminal, "data": BASE64_STANDARD.encode(format!("{lines}END\r"))}));
    read_until(&mut app, &terminal, at, "read42");
    let arrived = std::fs::read_to_string(std::path::Path::new(&project).join("big")).unwrap();
    assert!(arrived == format!("{lines}END\r").replace('\r', "\n"), "{} of {} bytes", arrived.len(), lines.len() + 4);
}

#[test]
fn a_terminal_is_cleared_for_all_but_for_the_line_one_types_in() {
    let bridge = Bridge::start();
    let project = bridge.project("clear");
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let from = app.mark();
    let line = "seq 1 200; printf 'name? '; read a; echo got-$a; printf '\\033[?1049hfull'; read b; sleep 9";
    app.send(json!({"type": "terminal_new", "sid": sid, "run": line}));
    let terminal = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    view(&mut app, &terminal);
    read_until(&mut app, &terminal, from, "name? ");
    let text_of = |app: &mut Client| {
        let from = app.mark();
        app.send(json!({"type": "terminal_text", "terminal": terminal, "id": "t", "lines": 0}));
        text(&app.wait_type(from, "terminal_text"), "text").to_owned()
    };
    assert!(text_of(&mut app).contains("200\n"));
    let from = app.mark();
    app.send(json!({"type": "terminal_clear", "terminal": terminal}));
    app.wait_type(from, "terminal_cleared");
    assert_eq!(text_of(&mut app).trim(), "name?");
    // The app that saw it all gets no more than what is left, and one that comes later only that.
    assert!(read_until(&mut app, &terminal, from, "name?").contains("\x1b[3J"));
    let mut later = bridge.connect();
    view(&mut later, &terminal);
    assert!(!read_until(&mut later, &terminal, 0, "name?").contains("199"));
    // It goes on where it was.
    let from = app.mark();
    run(&mut app, &terminal, "me");
    read_until(&mut app, &terminal, from, "full");
    app.send(json!({"type": "terminal_clear", "terminal": terminal}));
    assert!(text_of(&mut app).contains("full"), "what has the whole window is left alone");
    app.send(json!({"type": "terminal_clear", "terminal": terminal, "reset": true}));
    assert_eq!(text_of(&mut app).trim(), "");
}

#[test]
fn programs_say_how_they_stand_and_tell_what_they_have_to_say() {
    let bridge = Bridge::start();
    let project = bridge.project("says");
    std::fs::create_dir_all(&project).unwrap();
    let config = json!({"port": bridge.port(), "token": support::TOKEN}).to_string();
    std::fs::write(bridge.dir.join("state/config.json"), config).unwrap();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let from = app.mark();
    let line = "printf '\\033]9;4;1;40\\007'; read a; printf '\\033]777;notify;Tests;all pass\\007'; read b";
    app.send(json!({"type": "terminal_new", "sid": sid, "name": "build", "run": line}));
    let terminal = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    let says = |wanted: Value| move |f: &Value| f["type"] == "terminals" && f["terminals"][0]["says"] == wanted;
    app.wait(from, "how far", says(json!({"stand": "working", "progress": 40, "message": null})));
    let from = app.mark();
    run(&mut app, &terminal, "");
    let told = app.wait_type(from, "terminal_notice");
    assert_eq!((&told["name"], &told["title"], &told["text"]), (&json!("build"), &json!("Tests"), &json!("all pass")));
    assert!(told["allowed"].is_null(), "the user has not said yet");

    // The same by a script, from inside the terminal; and nobody hears of it who does not want to.
    let tive = |words: &[&str]| {
        let ran = std::process::Command::new(env!("CARGO_BIN_EXE_tive-bridge"))
            .args(words)
            .current_dir(&project)
            .env_remove("TIVE_CHAT")
            .env("TIVE_HOME", bridge.dir.join("state"))
            .env("TIVE_TERMINAL", &terminal)
            .output()
            .unwrap();
        (ran.status.success(), String::from_utf8_lossy(&ran.stdout).into_owned())
    };
    assert!(tive(&["say", "waiting", "Pick", "one"]).0);
    app.wait(from, "that it waits", says(json!({"stand": "waiting", "progress": null, "message": "Pick one"})));
    assert!(tive(&["wait", "build", "--for", "waiting"]).0);
    assert!(!tive(&["say", "sleeping"]).0);
    let from = app.mark();
    app.send(json!({"type": "settings_set", "programsTell": true}));
    app.wait(from, "the setting", |f| f["type"] == "settings" && f["programsTell"] == true);
    assert!(tive(&["notice", "--title", "Backup", "is", "done"]).0);
    let told = app.wait_type(from, "terminal_notice");
    assert_eq!((&told["title"], &told["text"], &told["allowed"]), (&json!("Backup"), &json!("is done"), &json!(true)));
    app.send(json!({"type": "settings_set", "programsTell": false}));
    app.wait(from, "the setting", |f| f["type"] == "settings" && f["programsTell"] == false);
    let from = app.mark();
    assert!(tive(&["notice", "more"]).0);
    app.listen(Duration::from_millis(300));
    assert_eq!(app.count(from, |f| f["type"] == "terminal_notice"), 0);

    // Who types there has seen that it waited.
    run(&mut app, &terminal, "");
    app.wait(from, "nothing more", says(Value::Null));
}

#[test]
fn a_picture_in_a_terminal_is_a_mark_that_leads_to_it() {
    let bridge = Bridge::start();
    let project = bridge.project("pictures");
    std::fs::create_dir_all(&project).unwrap();
    let red = BASE64_STANDARD.encode([255, 0, 0].repeat(40 * 40));
    std::fs::write(project.join("red"), format!("\x1b_Ga=T,f=24,s=40,v=40,q=1;{red}\x1b\\")).unwrap();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let from = app.mark();
    // It asks how large a cell is, as programs do that show pictures.
    let line =
        "stty raw -echo; read a; printf '\\033[16t'; dd bs=1 count=10 2>/dev/null | tr -d '\\033'; cat red; sleep 9";
    app.send(json!({"type": "terminal_new", "sid": sid, "run": format!("sh -c {}", shell_words(line))}));
    let terminal = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    app.send(json!({"type": "terminal_view", "terminal": terminal, "columns": 80, "lines": 30, "cell": [10, 20]}));
    app.send(json!({"type": "terminal_input", "terminal": terminal, "data": BASE64_STANDARD.encode("\n")}));
    let all = read_until(&mut app, &terminal, from, "\x1b[4C");
    assert!(all.contains("[6;20;10t") && !all.contains(&red[..40]), "{all}");
    let mark = all.split("\x1b]5113;picture;").nth(1).expect("a mark");
    let (id, size) = mark.split_once(';').unwrap();
    assert!(size.starts_with("4;2\x07"), "{size}");
    app.send(json!({"type": "terminal_image", "terminal": terminal, "picture": id}));
    let picture = app.wait_type(from, "terminal_image");
    let picture = image::load_from_memory(&BASE64_STANDARD.decode(text(&picture, "data")).unwrap()).unwrap();
    assert_eq!((picture.width(), picture.height()), (40, 40));
    // Nothing else can be had that way, and it goes with its terminal.
    let from = app.mark();
    app.send(json!({"type": "terminal_image", "terminal": "..", "picture": "config.json"}));
    assert!(app.wait_type(from, "terminal_image")["data"].is_null());
    let from = app.mark();
    app.send(json!({"type": "terminal_close", "terminal": terminal}));
    app.wait(from, "no terminals", |f| f["type"] == "terminals" && f["terminals"] == json!([]));
    assert!(!bridge.dir.join("state/terminal-pictures").join(&terminal).exists());
}

fn shell_words(line: &str) -> String {
    format!("'{}'", line.replace('\'', "'\\''"))
}

#[test]
fn new_terminals_start_as_the_user_wants() {
    let bridge = Bridge::start();
    std::fs::create_dir_all(bridge.project("usual").join("deep")).unwrap();
    let project = bridge.project("usual").canonicalize().unwrap();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let from = app.mark();
    app.send(json!({"type": "settings_set", "id": 7, "terminals": {"program": "/no/such/shell"}}));
    app.wait(from, "that it is not there", |f| f["type"] == "error" && f["id"] == 7);
    app.send(json!({"type": "settings_set", "terminals": {"program": "/bin/sh", "env": "FRUIT='red plum'", "follows": true}}));
    app.wait(from, "the settings", |f| f["type"] == "settings" && f["terminals"]["env"][0][1] == "red plum");
    app.send(json!({"type": "terminal_new", "sid": sid}));
    let first = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    view(&mut app, &first);
    let deep = project.join("deep");
    run(&mut app, &first, &format!("echo \"[$FRUIT $0]\"; cd deep; printf '\\033]7;file://{}\\007'", deep.display()));
    let said = read_until(&mut app, &first, from, "[red plum");
    assert!(said.contains("sh]") || read_until(&mut app, &first, from, "sh]").contains("sh]"));
    app.wait(from, "where it is", |f| {
        f["type"] == "terminals" && f["terminals"][0]["at"].as_str().is_some_and(|at| at.ends_with("/deep"))
    });
    // The next one begins there.
    let from = app.mark();
    app.send(json!({"type": "terminal_new", "sid": sid}));
    let second = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    view(&mut app, &second);
    let from = app.mark();
    run(&mut app, &second, "echo at=$PWD");
    read_until(&mut app, &second, from, "/usual/deep");
}

#[test]
fn what_comes_back_after_a_restart_is_known_before_and_so_it_is() {
    let mut bridge = Bridge::start();
    let project = bridge.project("back");
    std::fs::create_dir_all(project.join("deep")).unwrap();
    let mut app = bridge.connect();
    app.new_chat(&project);
    let ask = |app: &mut Client, mut command: Value| {
        let from = app.mark();
        let id = format!("ask-{from}");
        command["id"] = id.clone().into();
        app.send(command);
        app.wait(from, "an answer", |f| f["id"] == id)
    };
    let new = |app: &mut Client, name: &str| {
        let made = ask(app, json!({"type": "terminal_new", "cwd": project, "name": name}));
        text(&made, "terminal").to_owned()
    };
    let (said, listed, plain) = (new(&mut app, "said"), new(&mut app, "listed"), new(&mut app, "plain"));
    ask(&mut app, json!({"type": "terminal_again", "terminal": said, "command": "echo came-$((40+2))"}));
    ask(&mut app, json!({"type": "returns_set", "programs": ["sleep 77"]}));
    // As a shell that says what it runs, and where it is.
    view(&mut app, &listed);
    run(&mut app, &listed, r"printf '\033]133;C;cmdline_url=sleep%%2077\007'");
    view(&mut app, &plain);
    run(&mut app, &plain, r#"cd deep; printf "\033]7;file://$PWD\007"; echo old$((40+2))"#);
    read_until(&mut app, &plain, 0, "old42");
    let known = |app: &mut Client| {
        let said = ask(app, json!({"type": "returns"}));
        let all = said["terminals"].as_array().unwrap().iter();
        all.map(|one| (text(one, "id").to_owned(), text(one, "comes").to_owned()))
            .collect::<std::collections::HashMap<_, _>>()
    };
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while known(&mut app)[&listed] != "program" {
        assert!(std::time::Instant::now() < end, "the shell never said what it runs");
        std::thread::sleep(Duration::from_millis(100));
    }
    let before = known(&mut app);
    assert_eq!((&*before[&said], &*before[&plain]), ("program", "shell"));
    // Nobody stops it nicely: what was said seconds ago is there all the same.
    std::thread::sleep(Duration::from_secs(6));
    bridge.kill();
    bridge.kill_all();
    bridge.launch();

    let mut app = bridge.connect();
    view(&mut app, &said);
    read_until(&mut app, &said, 0, "came-42");
    view(&mut app, &listed);
    read_until(&mut app, &listed, 0, "sleep 77");
    view(&mut app, &plain);
    read_until(&mut app, &plain, 0, "old42");
    let from = app.mark();
    run(&mut app, &plain, "echo in-${PWD##*/}");
    read_until(&mut app, &plain, from, "in-deep");

    // Nothing starts if that is wanted, and with `none` nothing is left.
    ask(&mut app, json!({"type": "returns_set", "how": "none"}));
    bridge.stop();
    bridge.kill_all();
    bridge.launch();
    let mut app = bridge.connect();
    assert_eq!(ask(&mut app, json!({"type": "returns"}))["terminals"], json!([]));
}

#[test]
#[cfg(unix)]
fn terminals_come_back_by_themselves_when_what_holds_them_crashes() {
    let bridge = Bridge::start();
    let project = bridge.project("crash");
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let from = app.mark();
    app.send(json!({"type": "terminal_new", "sid": sid}));
    let id = text(&app.wait_type(from, "terminal_started"), "terminal").to_owned();
    view(&mut app, &id);
    run(&mut app, &id, "echo before$((40+2))");
    read_until(&mut app, &id, from, "before42");
    let from = app.mark();
    std::process::Command::new("kill").args(["-9", &bridge.holder().unwrap().to_string()]).status().unwrap();
    // The one who looks at it sees what was there, and can go on.
    read_until(&mut app, &id, from, "before42");
    run(&mut app, &id, "echo after$((40+2))");
    read_until(&mut app, &id, from, "after42");
}

#[test]
fn whoever_works_in_a_terminal_keeps_its_size_until_someone_else_does() {
    let bridge = Bridge::start();
    let project = bridge.project("size");
    let mut mac = bridge.connect();
    let mut phone = bridge.connect();
    for (app, name) in [(&mut mac, "Mac"), (&mut phone, "Phone")] {
        app.send(json!({"type": "introduce", "device": name, "name": name, "kind": "computer", "can": []}));
    }
    let (sid, _) = mac.new_chat(&project);
    let from = mac.mark();
    mac.send(json!({"type": "terminal_new", "sid": sid}));
    let id = text(&mac.wait_type(from, "terminal_started"), "terminal").to_owned();
    let look = |columns: u16| json!({"type": "terminal_view", "terminal": id, "columns": columns, "lines": 30});
    let size = |columns: u16| move |f: &Value| f["type"] == "terminal_size" && f["columns"] == columns;
    mac.send(look(120));
    mac.wait(from, "its size", size(120));
    run(&mut mac, &id, "true");
    // It only looks, and is told whose size it is.
    let from = phone.mark();
    phone.send(look(40));
    assert_eq!(phone.wait(from, "the size it has", size(120))["by"], "Mac");
    // It types, so it is its own now.
    let (on_mac, from) = (mac.mark(), phone.mark());
    run(&mut phone, &id, "true");
    phone.wait(from, "its own size", size(40));
    assert_eq!(mac.wait(on_mac, "the size of the phone", size(40))["by"], "Phone");
    // By hand, and by itself once the phone is gone.
    let from = mac.mark();
    mac.send(json!({"type": "terminal_take", "terminal": id}));
    mac.wait(from, "its size again", size(120));
    run(&mut phone, &id, "true");
    mac.wait(from, "that of the phone", size(40));
    let from = mac.mark();
    phone.send(json!({"type": "terminal_leave", "terminal": id}));
    assert!(mac.wait(from, "its own", size(120))["by"].is_null());
}
