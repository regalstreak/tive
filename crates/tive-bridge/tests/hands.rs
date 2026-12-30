//! Who may say yes for the user: with real programs, which all know the token.

mod support;

use std::path::PathBuf;
use std::process::Command;

use serde_json::{Value, json};
use support::{Bridge, text};

/// Says one thing to a bridge and prints what comes of it. It is this program itself, under another name.
#[test]
#[ignore = "is started by the others"]
fn speaks() {
    let Ok(said) = std::env::var("SPEAKS") else { return };
    // One more in between, which has nothing in its environment that says who started it.
    if std::env::var("SPEAKS_BELOW").is_ok() {
        let mut next = Command::new(std::env::current_exe().unwrap());
        let ran = next.args(ARGS).env_remove("SPEAKS_BELOW").env_remove("TIVE_CHAT").env_remove("TIVE_HOME").output();
        return print!("{}", String::from_utf8_lossy(&ran.unwrap().stdout));
    }
    let port = std::env::var("SPEAKS_TO").unwrap();
    let stream = std::net::TcpStream::connect(("127.0.0.1", port.parse().unwrap())).unwrap();
    let url = format!("ws://127.0.0.1:{port}/ws?token={}", support::TOKEN);
    let mut client = support::Client::of(tokio_tungstenite::tungstenite::client(url, stream).unwrap().0);
    let mark = client.mark();
    client.send(serde_json::from_str(&said).unwrap());
    // What has no answer when all is well is followed by something that has.
    client.send(json!({"type": "ping", "id": "after"}));
    let is_it = |frame: &Value| frame["id"] == "x" || frame["type"] == "pong";
    let heard = client.wait(mark, "an answer", is_it);
    println!("\nHEARD {heard}");
}

const ARGS: [&str; 4] = ["speaks", "--exact", "--ignored", "--nocapture"];

struct Who<'a> {
    name: &'a str,
    env: &'a [(&'a str, &'a str)],
}

/// Judged as for the user, but that whoever runs these tests may be an agent.
fn strict(more: &[(&str, &str)]) -> Bridge {
    let hands = format!("below={}", std::process::id());
    let mut env = vec![("TIVE_HANDS".to_owned(), hands)];
    env.extend(more.iter().map(|(name, value)| (name.to_string(), value.to_string())));
    Bridge::start_with(env)
}

/// The same program is an app or not by the name of its file.
fn named(bridge: &Bridge, name: &str) -> PathBuf {
    let folder = bridge.dir.join("programs");
    std::fs::create_dir_all(&folder).unwrap();
    let place = folder.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    if !place.exists() {
        std::fs::copy(std::env::current_exe().unwrap(), &place).unwrap();
    }
    place
}

fn says(bridge: &Bridge, who: &Who, mut command: Value) -> Value {
    if command["id"].is_null() {
        command["id"] = "x".into();
    }
    let ran = Command::new(named(bridge, who.name))
        .args(ARGS)
        .env_remove("TIVE_CHAT")
        .env_remove("TIVE_HOME")
        .env_remove("TIVE_KEYS")
        .env("SPEAKS", command.to_string())
        .env("SPEAKS_TO", bridge.port.to_string())
        .envs(who.env.iter().copied())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&ran.stdout).into_owned();
    let heard = said.lines().find_map(|line| line.strip_prefix("HEARD "));
    serde_json::from_str(heard.unwrap_or_else(|| panic!("{said}{}", String::from_utf8_lossy(&ran.stderr)))).unwrap()
}

fn is_refused(heard: &Value) -> bool {
    heard["type"] == "error" && heard["code"] == "not_allowed"
}

const APP: Who = Who { name: "tivecode", env: &[] };
const SCRIPT: Who = Who { name: "script", env: &[] };

#[test]
fn only_an_app_in_the_hand_of_the_user_says_yes() {
    let bridge = strict(&[]);
    let state = bridge.dir.join("state").to_string_lossy().into_owned();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let marks = [("TIVE_CHAT", &*sid), ("TIVE_HOME", &*state)];
    let hidden = [("TIVE_CHAT", &*sid), ("TIVE_HOME", &*state), ("SPEAKS_BELOW", "1")];
    let driven = [("TIVE_KEYS", "enter")];
    let agents = [
        Who { name: "script", env: &marks },
        Who { name: "script", env: &hidden },
        Who { name: "tivecode", env: &marks },
        Who { name: "tivecode", env: &hidden },
        Who { name: "tivecode", env: &driven },
        SCRIPT,
    ];
    let folder = bridge.dir.join("state/plugins/held");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("main.sh"), "sleep 100\n").unwrap();
    let manifest =
        json!({"name": "Held", "description": "", "icon": "puzzle", "version": "0.1", "run": "main.sh", "may": []});
    std::fs::write(folder.join("plugin.json"), manifest.to_string()).unwrap();
    let allow = json!({"type": "plugin_set", "plugin": "held", "allowed": true, "may": []});
    let yes = json!({"type": "ui_response", "sid": sid, "value": "Yes"});
    let full = json!({"type": "set_access", "sid": sid, "access": "full"});
    for who in &agents {
        for command in [&allow, &yes, &full, &json!({"type": "new", "access": "full", "localId": "n"})] {
            let heard = says(&bridge, who, command.clone());
            assert!(is_refused(&heard), "{} {:?}: {command} was {heard}", who.name, who.env);
        }
    }
    let heard = says(&bridge, &APP, allow);
    assert!(!is_refused(&heard), "{heard}");
    assert!(!is_refused(&says(&bridge, &APP, yes)));
    assert!(!is_refused(&says(&bridge, &APP, full)));
}

#[test]
fn who_comes_in_is_for_a_person() {
    let bridge = strict(&[]);
    let state = bridge.dir.join("state").to_string_lossy().into_owned();
    let marks = [("TIVE_CHAT", "gone"), ("TIVE_HOME", &*state)];
    let add = || json!({"type": "guest_add", "name": "mine"});
    for who in [&Who { name: "tive", env: &marks }, &SCRIPT] {
        for command in [
            add(),
            json!({"type": "pair"}),
            json!({"type": "device_rights", "device": "x", "rights": null}),
            json!({"type": "remove_device", "device": "x"}),
            json!({"type": "agent_add", "command": "sh", "name": "x"}),
            json!({"type": "settings_set", "programsTell": true}),
        ] {
            let heard = says(&bridge, who, command.clone());
            assert!(is_refused(&heard), "{}: {command} was {heard}", who.name);
        }
    }
    // One that a person types, and the app.
    for who in [&Who { name: "tive", env: &[] }, &APP] {
        let heard = says(&bridge, who, add());
        assert_eq!(heard["type"], "guests", "{heard}");
    }
    // Looking is for all.
    assert_eq!(says(&bridge, &Who { name: "script", env: &marks }, json!({"type": "devices"}))["type"], "devices");
}

#[test]
fn an_agent_is_the_one_it_is_whatever_it_says() {
    let bridge = strict(&[]);
    let state = bridge.dir.join("state").to_string_lossy().into_owned();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let (other, _) = app.new_chat(&bridge.project("b"));
    // It has to ask, and the other one may do everything.
    for (chat, access) in [(&sid, "ask"), (&other, "full")] {
        assert!(!is_refused(&says(&bridge, &APP, json!({"type": "set_access", "sid": chat, "access": access}))));
    }
    let marks = [("TIVE_CHAT", &*sid), ("TIVE_HOME", &*state)];
    let hidden = [("TIVE_CHAT", &*sid), ("TIVE_HOME", &*state), ("SPEAKS_BELOW", "1")];
    let cwd = bridge.project("a");
    app.open(&sid);
    for env in [&marks[..], &hidden] {
        for says_to_be in ["", &other] {
            let mark = app.mark();
            let run = json!({"type": "terminal_new", "sid": says_to_be, "cwd": cwd, "run": "echo hi", "id": "none"});
            says(&bridge, &Who { name: "script", env }, run);
            let asked = app.wait(mark, "a question", |frame| {
                let meta = &frame["meta"];
                frame["sid"] == *sid && text(&meta["dialog"], "title").starts_with("Let this chat act")
            });
            assert!(text(&asked["meta"]["dialog"], "message").contains("echo hi"), "{asked}");
            let no = json!({"type": "ui_response", "id": "tive-tools", "sid": sid, "value": "No"});
            assert!(!is_refused(&says(&bridge, &APP, no)));
        }
        let typed = json!({"type": "terminal_input", "terminal": "x", "data": ""});
        assert!(is_refused(&says(&bridge, &Who { name: "script", env }, typed)));
    }
    // An agent of another bridge, which nobody here could be asked for.
    let foreign = [("TIVE_CHAT", "elsewhere"), ("TIVE_HOME", "/elsewhere")];
    let run = json!({"type": "terminal_new", "cwd": cwd, "run": "echo hi"});
    assert!(is_refused(&says(&bridge, &Who { name: "script", env: &foreign }, run)));
}
