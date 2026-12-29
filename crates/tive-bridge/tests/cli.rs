//! `tive` as an agent and a script see it: what it prints, what it exits with,
//! and which of the ways in it offers.

mod support;

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use support::{Bridge, text};

/// A bridge with a config that `tive` finds, and the words to run it.
fn ready() -> (Bridge, PathBuf) {
    let bridge = Bridge::start();
    let config = json!({"port": bridge.port(), "token": support::TOKEN}).to_string();
    std::fs::write(bridge.dir.join("state/config.json"), config).unwrap();
    let project = bridge.project("cli");
    std::fs::create_dir_all(&project).unwrap();
    (bridge, project)
}

/// Runs `tive` there, and says what a script would see.
fn tive(bridge: &Bridge, project: &Path, words: &[&str]) -> (i32, String, String) {
    tive_at(&bridge.dir.join("state"), project, words)
}

/// The same, from a chat of Tive, which may have to ask the user first.
fn tive_in(bridge: &Bridge, project: &Path, chat: &str, words: &[&str]) -> (i32, String, String) {
    tive_where(&bridge.dir.join("state"), project, Some(chat), words)
}

/// The same, with a state folder of its own: for a bridge that is not there.
fn tive_at(state: &Path, project: &Path, words: &[&str]) -> (i32, String, String) {
    tive_where(state, project, None, words)
}

fn tive_where(state: &Path, project: &Path, chat: Option<&str>, words: &[&str]) -> (i32, String, String) {
    let ran = std::process::Command::new(env!("CARGO_BIN_EXE_tive-bridge"))
        .args(words)
        .current_dir(project)
        .env("TIVE_HOME", state)
        .env("TIVE_CHAT", chat.unwrap_or_default())
        .env_remove("TIVE_TOKEN")
        .output()
        .unwrap();
    let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (ran.status.code().unwrap_or(-1), said(&ran.stdout), said(&ran.stderr))
}

#[test]
fn a_failure_says_its_kind_and_a_script_gets_a_number_for_it() {
    let (bridge, project) = ready();
    // Asked wrong: a word that is not one of ours, and what was probably meant.
    let (code, _, why) = tive(&bridge, &project, &["termnal"]);
    assert_eq!(code, 2, "{why}");
    assert!(why.contains("did you mean `tive terminal`?"), "{why}");
    // There is no such thing.
    let (code, _, why) = tive(&bridge, &project, &["read", "nothing"]);
    assert_eq!(code, 3, "{why}");
    // What an agent sees as one value, with what to do next.
    let (code, _, why) = tive(&bridge, &project, &["read", "nothing", "--json"]);
    let told: Value = serde_json::from_str(why.trim()).expect("an error as JSON");
    assert_eq!(code, 3);
    assert_eq!(told["code"], "not_found");
    assert!(told["message"].as_str().unwrap().contains("nothing"), "{told}");
    assert!(told["next"].as_str().is_some(), "{told}");
    // Tive that is not there is not a failure of the words.
    let away = project.join("away");
    std::fs::create_dir_all(&away).unwrap();
    std::fs::write(away.join("config.json"), r#"{"port": 9, "token": "x"}"#).unwrap();
    let (code, _, why) = tive_at(&away, &project, &["list"]);
    assert_eq!(code, 6, "{why}");
    assert!(why.contains("cannot reach Tive"), "{why}");
}

/// What an agent may do with each command. A new one has to be put here, by whoever
/// thought about that: whether it only looks or shows, whether the user is asked
/// before it acts, or whether it is for people alone.
const LOOKS: &[&str] = &[
    "agents",
    "show",
    "list",
    "read",
    "wait",
    "selected",
    "events",
    "status",
    "costs",
    "usage",
    "logs",
    "report",
    "api",
    "completion",
    "ids",
    "words",
    "help",
    // Its own words and its own name for things, in its own project.
    "say",
    "notice",
    "rename",
    "undo",
    "close",
    "block",
    "agent",
    "open",
];
const ASKS: &[&str] = &[
    "run", "tell", "call", "terminal", "browser", "secret", "plugin", "action", "again", "app",
    // By way of `hub/far.rs`: only once the user let it use that computer.
    "computer", "copy", "forward",
];
const REFUSED: &[&[&str]] = &[
    &["pair"],
    &["move", "x", "--to", "y"],
    &["service", "stop"],
    &["update"],
    &["device", "remove", "x"],
    &["device", "let", "x", "all"],
    &["computer", "add", "a@b"],
    &["computer", "setup", "a@b"],
    &["computer", "remove", "x"],
    &["guest", "add", "x"],
    &["returns", "add", "x"],
    &["setup", "add", "claude"],
];

#[test]
fn it_was_decided_for_every_command_what_an_agent_may_do() {
    let (bridge, project) = ready();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let (_, all, _) = tive(&bridge, &project, &["help"]);
    let all: std::collections::BTreeSet<_> = all
        .lines()
        .filter_map(|line| line.strip_prefix("  tive ").filter(|line| !line.starts_with(' ')))
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert!(all.len() > 30, "{all:?}");
    let known = |tool: &str| {
        LOOKS.contains(&tool)
            || ASKS.contains(&tool)
            || REFUSED.iter().any(|words| words[0] == tool)
            || ELSEWHERE.contains(&tool)
    };
    let new: Vec<_> = all.iter().filter(|tool| !known(tool)).collect();
    assert!(new.is_empty(), "decide what an agent may do with these, and put them in the lists here: {new:?}");
    for words in REFUSED {
        let (code, _, why) = tive_in(&bridge, &project, &sid, words);
        assert_eq!(code, 4, "tive {}: {why}", words.join(" "));
    }
}

/// Those with tests of their own about it.
const ELSEWHERE: &[&str] = &[];

#[test]
fn only_a_person_lets_others_in() {
    let (bridge, project) = ready();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    for words in [&["pair"][..], &["device", "remove", "x"], &["service", "stop"], &["computer", "setup", "a@b"]] {
        let (code, _, why) = tive_in(&bridge, &project, &sid, words);
        assert_eq!(code, 4, "tive {}: {why}", words.join(" "));
    }
    let (code, said, _) = tive(&bridge, &project, &["device", "list"]);
    assert!(code == 0 && said.contains("tive pair"), "{said}");
}

#[test]
fn a_program_gets_one_value_and_a_person_gets_a_table() {
    let (bridge, project) = ready();
    tive(&bridge, &project, &["run", "--name", "dev", "--", "sleep", "20"]);
    let (code, said, _) = tive(&bridge, &project, &["list", "--json"]);
    let told: Value = serde_json::from_str(said.trim()).expect("one value");
    assert_eq!(code, 0);
    let all = told["blocks"].as_array().unwrap();
    assert!(all.iter().any(|one| one["title"] == "dev" && one["kind"] == "terminal"), "{told}");
    // For a person: short ids, lined up, no colour without a terminal.
    let (_, said, _) = tive(&bridge, &project, &["list"]);
    let line = said.lines().find(|line| line.contains("dev")).unwrap_or_default().to_owned();
    assert!(line.starts_with("  ") || line.len() > 8, "{said}");
    assert!(!said.contains('\x1b'), "no colour into a pipe: {said}");
    // The bridge says how it stands, in the same value.
    let (_, said, _) = tive(&bridge, &project, &["status", "--json"]);
    let told: Value = serde_json::from_str(said.trim()).unwrap();
    assert!(told["version"].as_str().is_some() && told["terminals"].as_u64() == Some(1), "{told}");
    // And what it wrote down.
    let (_, said, _) = tive(&bridge, &project, &["logs", "--lines", "5"]);
    assert!(said.contains("listening on"), "{said}");
}

#[test]
fn a_name_or_the_end_of_an_id_finds_one_and_says_when_several_do() {
    let (bridge, project) = ready();
    let (_, first, _) = tive(&bridge, &project, &["run", "--name", "dev", "--", "sleep", "20"]);
    let first = first.trim().to_owned();
    tive(&bridge, &project, &["run", "--name", "deploy", "--", "sleep", "20"]);
    // The whole id, the start of it, and the name, without case.
    for wanted in [first.as_str(), &first[..6], "dEv"] {
        let (code, said, why) = tive(&bridge, &project, &["read", wanted]);
        assert_eq!(code, 0, "“{wanted}”: {why}");
        assert!(said.is_empty() || !said.contains("several"), "{wanted}: {said}");
    }
    // Two that start the same say which they are.
    let (code, _, why) = tive(&bridge, &project, &["read", "de"]);
    assert_eq!(code, 5, "{why}");
    assert!(why.contains("several fit") && why.contains("deploy"), "{why}");
}

#[test]
fn every_method_of_the_api_is_one_the_bridge_knows() {
    let (bridge, project) = ready();
    let (_, listed, _) = tive(&bridge, &project, &["api"]);
    for method in tive_bridge::cli::api::METHODS {
        // A method that is not in the table cannot be called at all.
        assert!(listed.contains(method.name), "{} is not listed", method.name);
        let (_, said, why) = tive(&bridge, &project, &["api", method.name, method.example]);
        assert!(!why.contains("unknown command"), "{} is not known to the bridge: {why}", method.name);
        assert!(!said.contains("unknown command"), "{}: {said}", method.name);
        assert!(!why.contains("there is no method"), "{} is not callable: {why}", method.name);
    }
    // One that is not in the table is refused, and says what is near.
    let (code, _, why) = tive(&bridge, &project, &["api", "terminal_tex"]);
    assert_eq!(code, 2);
    assert!(why.contains("did you mean `terminal_text`?"), "{why}");
}

#[test]
fn asking_twice_with_one_key_makes_one() {
    let (bridge, project) = ready();
    let once = |words: &[&str]| tive(&bridge, &project, words).1.trim().to_owned();
    let (first, again) =
        (once(&["run", "--key", "dev", "--", "sleep", "20"]), once(&["run", "--key", "dev", "--", "sleep", "20"]));
    assert_eq!(first, again, "the same answer, and no second terminal");
    let (_, said, _) = tive(&bridge, &project, &["list", "--json"]);
    let told: Value = serde_json::from_str(said.trim()).unwrap();
    assert_eq!(told["blocks"].as_array().unwrap().len(), 1);
    // Another key is another one.
    let other = once(&["run", "--key", "dev2", "--", "sleep", "20"]);
    assert_ne!(other, first);
}

// Its shell on Windows has no `printf`.
#[cfg(unix)]
#[test]
fn a_terminal_can_be_read_with_its_colours_or_as_a_page() {
    let (bridge, project) = ready();
    let (_, id, _) =
        tive(&bridge, &project, &["run", "--name", "colours", "--", "printf", "\\033[31mred\\033[0m done"]);
    let id = id.trim().to_owned();
    tive(&bridge, &project, &["wait", &id]);
    let (code, plain, _) = tive(&bridge, &project, &["terminal", "read", &id, "--all"]);
    assert_eq!(code, 0);
    assert!(plain.contains("red done") && !plain.contains('\x1b'), "{plain}");
    let (_, ansi, _) = tive(&bridge, &project, &["terminal", "read", &id, "--format", "ansi", "--all"]);
    assert!(ansi.contains("\x1b[31mred"), "{ansi:?}");
    let (_, html, _) = tive(&bridge, &project, &["terminal", "read", &id, "--format", "html", "--all"]);
    assert!(html.contains("<pre class=\"tive\">") && html.contains("red"), "{html}");
    // Without the spaces at the end of what it shows.
    let (_, trimmed, _) = tive(&bridge, &project, &["terminal", "read", &id, "--all", "--trim"]);
    assert!(trimmed.lines().all(|line| !line.ends_with(' ')), "{trimmed:?}");
}

#[test]
fn what_happens_is_followed_by_a_block_or_a_project() {
    let (bridge, project) = ready();
    // As the bridge says it, which is where it really is.
    let folder = std::fs::canonicalize(&project).unwrap();
    let mut app = bridge.connect();
    let from = app.mark();
    app.send(json!({"type": "events_follow", "what": {"cwd": folder}, "id": "1"}));
    let started = app.wait(from, "events to start", |f| f["type"] == "events_started");
    assert!(started["scope"].as_str().is_some(), "{started}");
    let from = app.mark();
    tive(&bridge, &project, &["run", "--name", "watched", "--", "sleep", "20"]);
    let opened = app.wait(from, "it to open", |f| f["type"] == "event" && f["event"] == "opened");
    assert_eq!(text(&opened["block"], "title"), "watched");
    assert_eq!(text(&opened["block"], "kind"), "terminal");
    // A term that was closed is news too, when it goes.
    let id = text(&opened["block"], "id").to_owned();
    let from = app.mark();
    app.send(json!({"type": "terminal_close", "terminal": id, "id": "2"}));
    app.wait(from, "it to close", |f| f["type"] == "event" && f["event"] == "closed");
    // One block is followed, and nothing else of the project.
    let (_, mine, _) = tive(&bridge, &project, &["run", "--name", "mine", "--", "sleep", "20"]);
    let mine = mine.trim().to_owned();
    let mut one = bridge.connect();
    let from = one.mark();
    one.send(json!({"type": "events_follow", "what": {"block": mine}, "id": "4"}));
    one.wait(from, "one block to be followed", |f| f["type"] == "events_started");
    let from = one.mark();
    tive(&bridge, &project, &["run", "--name", "not mine", "--", "sleep", "20"]);
    one.listen(Duration::from_millis(1200));
    assert_eq!(one.count(from, |f| f["type"] == "event"), 0, "only the block that was asked for");
    // The stream outlives nobody: it ends with the connection.
    drop(app);
    let mut after = bridge.connect();
    let from = after.mark();
    after.send(json!({"type": "events_follow", "what": {"all": true}, "id": "3"}));
    after.wait(from, "the bridge to go on", |f| f["type"] == "events_started");
}

#[test]
fn a_terminal_comes_back_after_a_soft_close() {
    let (bridge, project) = ready();
    let (_, id, _) = tive(&bridge, &project, &["run", "--name", "back", "--", "sleep", "30"]);
    let id = id.trim().to_owned();
    let (code, _, why) = tive(&bridge, &project, &["close", &id, "--undo"]);
    assert_eq!(code, 0, "{why}");
    let (code, said, why) = tive(&bridge, &project, &["undo"]);
    assert_eq!(code, 0, "{why}");
    assert!(said.contains("is back"), "{said}");
    // Only the last one, and only while it still runs.
    let (code, _, why) = tive(&bridge, &project, &["undo"]);
    assert_eq!(code, 3, "{why}");
    assert!(why.contains("nothing was closed"), "{why}");
}

#[test]
fn every_command_has_help_and_is_in_the_completion() {
    let (bridge, project) = ready();
    let (_, said, _) = tive(&bridge, &project, &["help"]);
    let shells = ["bash", "zsh", "fish", "powershell", "nu"];
    let scripts: Vec<String> = shells.iter().map(|shell| tive(&bridge, &project, &["completion", shell]).1).collect();
    for tool in tive_bridge::cli::help::tools() {
        assert!(said.contains(&format!("tive {tool}")), "no help for {tool}");
        assert_eq!(tive(&bridge, &project, &["help", tool]).0, 0, "{tool}");
        for (at, shell) in shells.iter().enumerate() {
            assert!(scripts[at].contains(tool), "{shell} does not complete {tool}");
        }
    }
    // Also where agents look for it.
    let (code, said, _) = tive(&bridge, &project, &["secret", "ask", "--help"]);
    assert!(code == 0 && said.contains("tive secret ask NAME --host HOST"), "{said}");
    // Each command says an example of its own.
    for tool in tive_bridge::cli::help::tools() {
        let (_, help, _) = tive(&bridge, &project, &["help", tool]);
        assert!(help.contains("as in: tive"), "{tool} has no example");
    }
}

#[test]
fn a_method_that_acts_for_the_user_asks_the_same_as_the_command() {
    // A chat that may not act in the terminals yet, and the user says no.
    let bridge = Bridge::start_with_acp(&[]);
    let config = json!({"port": bridge.port(), "token": support::TOKEN}).to_string();
    std::fs::write(bridge.dir.join("state/config.json"), config).unwrap();
    let project = bridge.project("a");
    let mut app = bridge.connect();
    app.send(json!({"type": "new", "agent": "opencode", "localId": "n", "cwd": project, "access": "edits"}));
    let sid = text(&app.wait_type(0, "created"), "sid").to_owned();
    let (_, terminal, _) = tive_in(&bridge, &bridge.project("a"), &sid, &["terminal", "new"]);
    let terminal = terminal.trim().to_owned();
    // The same frame as `tive terminal send`, so the same question is asked.
    let ask = json!({"terminal": terminal, "text": "echo hi\r"}).to_string();
    // It waits for the answer, so it runs beside this one.
    let asked = {
        let (state, project, sid) = (bridge.dir.join("state"), bridge.project("a"), sid.clone());
        std::thread::spawn(move || {
            let ran = std::process::Command::new(env!("CARGO_BIN_EXE_tive-bridge"))
                .args(["api", "terminal_type", &ask])
                .current_dir(&project)
                .env("TIVE_HOME", &state)
                .env("TIVE_CHAT", &sid)
                .output()
                .unwrap();
            (ran.status.code().unwrap_or(-1), String::from_utf8_lossy(&ran.stderr).into_owned())
        })
    };
    app.wait_meta(0, &sid, "the question", |meta| meta["dialog"].is_object());
    app.send(json!({"type": "ui_response", "sid": sid, "value": "No"}));
    let (code, why) = asked.join().unwrap();
    assert_eq!(code, 4, "{why}");
    assert!(why.contains("does not want"), "{why}");
}

#[test]
fn all_agents_are_told_with_what_they_need() {
    let bridge = Bridge::start_with_acp(&[]);
    let config = json!({"port": bridge.port(), "token": support::TOKEN}).to_string();
    std::fs::write(bridge.dir.join("state/config.json"), config).unwrap();
    let mut app = bridge.connect();
    let mut chat = |project: &str, prompt: &str| {
        let from = app.mark();
        app.send(json!({"type": "new", "agent": "opencode", "localId": "n", "cwd": bridge.project(project), "access": "ask"}));
        let sid = text(&app.wait_type(from, "created"), "sid").to_owned();
        app.send(json!({"type": "open", "sid": ""}));
        let from = app.prompt(&sid, prompt, &uuid::Uuid::new_v4().to_string());
        app.wait(from, "it to get there", |f| {
            f["type"] == "status" && f["sid"] == *sid && (f["blocked"] == true || f["done"] == true)
        });
        sid
    };
    let (asks, done) = (chat("a", "ASK"), chat("b", "hello"));
    let told = |chat: &str, words: &[&str]| -> Vec<(String, String)> {
        let (_, said, why) = tive_in(&bridge, &bridge.project("a"), chat, words);
        let told: Value = serde_json::from_str(said.trim()).unwrap_or_else(|_| panic!("{said} {why}"));
        let all = told["agents"].as_array().unwrap().iter();
        all.map(|one| (text(one, "id").to_owned(), text(one, "state").to_owned())).collect()
    };
    // A person sees all projects, an agent its own.
    let all = told("", &["agents", "--json"]);
    assert_eq!(all, [(asks.clone(), "waiting".into()), (done, "done".into())]);
    assert_eq!(told(&asks, &["agents", "--json"]).len(), 1);
    assert_eq!(told("", &["agents", "--needs", "--json"]).len(), 1);
    let (_, said, _) = tive_in(&bridge, &bridge.project("a"), "", &["agents"]);
    assert!(said.contains("waiting") && said.contains("ASK"), "{said}");
}

#[cfg(unix)]
#[test]
fn agents_elsewhere_are_told_of_tive_by_the_user_alone() {
    let home = std::env::temp_dir().join(format!("tive-home-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).unwrap();
    let bridge = Bridge::start_with_acp(&[("TIVE_KIT_HOME", home.to_str().unwrap())]);
    let config = json!({"port": bridge.port(), "token": support::TOKEN}).to_string();
    std::fs::write(bridge.dir.join("state/config.json"), config).unwrap();
    let project = bridge.project("a");
    let states = |words: &[&str]| -> Vec<String> {
        let (code, said, why) = tive(&bridge, &project, words);
        assert_eq!(code, 0, "{why}");
        let told: Value = serde_json::from_str(said.trim()).unwrap();
        told["agents"].as_array().unwrap().iter().map(|one| text(one, "state").to_owned()).collect()
    };
    assert_eq!(states(&["setup", "--json"]), ["none", "none"]);
    assert_eq!(states(&["setup", "add", "--json"]), ["ready", "ready"]);
    let skill = std::fs::read_to_string(home.join(".pi/agent/skills/tive/SKILL.md")).unwrap();
    assert!(skill.starts_with("---\nname: tive\ndescription: ") && skill.contains("/bin/tive"), "{skill}");
    assert_eq!(states(&["setup", "remove", "pi", "--json"]), ["ready", "none"]);
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let (code, _, why) = tive_in(&bridge, &project, &sid, &["setup", "add"]);
    assert!(code == 4 && why.contains("only the user"), "{code} {why}");
    std::fs::remove_dir_all(home).unwrap();
}

#[cfg(unix)]
#[test]
fn a_guest_sees_its_project_and_acts_only_if_it_may() {
    let (bridge, project) = ready();
    // As a project is known: by what runs there.
    tive(&bridge, &project, &["run", "--name", "server", "--wait", "--", "echo", "listening"]);
    let elsewhere = bridge.project("b");
    tive(&bridge, &elsewhere, &["run", "--name", "hidden-one", "--", "echo", "secret words"]);
    let let_in = |words: &[&str]| -> String {
        let (code, said, why) = tive(&bridge, &project, words);
        assert_eq!(code, 0, "{why}");
        let told: Value = serde_json::from_str(said.trim()).unwrap();
        text(&told, "key").to_owned()
    };
    let address = format!("http://127.0.0.1:{}/mcp", bridge.port());
    let looks = let_in(&["guest", "add", "Cloud", "--project", "--json"]);
    let acts = let_in(&["guest", "add", "Helper", "--project", "--acts", "--json"]);
    let everywhere = let_in(&["guest", "add", "Deck", "--json"]);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let post = |secret: &str, more: &str, asked: Value| {
        let body = asked.to_string();
        let lines = format!("Authorization: Bearer {secret}\r\n{more}Content-Length: {}\r\n", body.len());
        let (head, said) = runtime.block_on(support::http(&address, "POST", &lines, body.as_bytes()));
        (head.lines().next().unwrap().to_owned(), serde_json::from_slice::<Value>(&said).unwrap_or_default())
    };
    let ask = |secret: &str, method: &str, params: Value| {
        post(secret, "", json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})).1
    };
    let use_tool =
        |secret: &str, name: &str, given: Value| ask(secret, "tools/call", json!({"name": name, "arguments": given}));
    let names = |secret: &str| -> Vec<String> {
        let all = ask(secret, "tools/list", json!({}))["result"]["tools"].clone();
        all.as_array().unwrap().iter().map(|tool| text(tool, "name").to_owned()).collect()
    };
    assert!(
        names(&looks).contains(&"terminal_read".into())
            && !names(&looks).iter().any(|n| n.contains("run") || n.starts_with("browser"))
    );
    assert!(
        names(&acts).contains(&"terminal_run".into())
            && !names(&acts).iter().any(|name| name.starts_with("secret") || name.starts_with("browser"))
    );
    // Its own project and no other.
    let seen = use_tool(&looks, "block_list", json!({})).to_string();
    assert!(seen.contains("server") && !seen.contains("hidden-one"), "{seen}");
    assert!(use_tool(&looks, "terminal_read", json!({"id": "server"})).to_string().contains("listening"));
    assert_eq!(use_tool(&looks, "terminal_read", json!({"id": "hidden-one"}))["result"]["isError"], true);
    // Not by asking for it all the same.
    let mark = project.join("made");
    let touch = json!({"command": format!("touch '{}'", mark.display()), "wait": true});
    assert!(text(&use_tool(&looks, "terminal_run", touch.clone())["error"], "message").contains("does not let you"));
    assert!(!mark.exists());
    use_tool(&acts, "terminal_run", touch);
    assert!(mark.exists());
    // Nobody else, no website, and not after it was sent away.
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    assert!(post(&everywhere, "", ping.clone()).0.contains("401"), "it is for no project");
    let socket = bridge.request(&format!("/ws?token={acts}"), "Host: localhost:{port}\r\n");
    assert!(socket.contains("401"), "and one for a project gets nowhere else: {socket}");
    assert!(post("wrong", "", ping.clone()).0.contains("401") && post("", "", ping.clone()).0.contains("401"));
    let site = format!("Authorization: Bearer {acts}\r\nOrigin: https://evil.example\r\n");
    assert!(runtime.block_on(support::http(&address, "POST", &site, b"")).0.contains("403"));
    assert!(post(&acts, "", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).0.contains("202"));
    let kept = std::fs::read_to_string(bridge.dir.join("state/guests.json")).unwrap();
    assert!(!kept.contains(&acts) && !kept.contains(&looks));
    assert_eq!(tive(&bridge, &project, &["guest", "remove", "Helper"]).0, 0);
    assert!(post(&acts, "", ping).0.contains("401"));
    // An agent lets nobody in.
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let before = std::fs::read_to_string(bridge.dir.join("state/guests.json")).unwrap();
    assert_ne!(tive_in(&bridge, &project, &sid, &["guest", "add", "Friend", "--project"]).0, 0);
    assert_eq!(std::fs::read_to_string(bridge.dir.join("state/guests.json")).unwrap(), before);
}

#[test]
fn a_folder_is_opened_in_the_app_and_says_so_if_there_is_none() {
    let (bridge, project) = ready();
    let folder = std::fs::canonicalize(&project).unwrap();
    let mut app = bridge.connect();
    let from = app.mark();
    app.send(json!({"type": "folder_open", "path": folder, "id": "1"}));
    assert_eq!(app.wait_type(from, "error")["code"], "away", "nobody is there to show it");
    app.send(json!({"type": "introduce", "device": "mac", "name": "Mac", "kind": "computer", "version": "1", "can": ["do:open"]}));
    let from = app.mark();
    let (code, said, why) = tive(&bridge, &project, &["open", "."]);
    assert!(code == 0 && said.contains("Opened"), "{said} {why}");
    let asked = app.wait_type(from, "device_asked");
    let told = std::fs::canonicalize(text(&asked, "folder")).unwrap();
    assert_eq!((text(&asked, "do"), told), ("open", folder));
}

#[test]
fn without_a_service_it_is_there_while_someone_needs_it() {
    let home = std::env::temp_dir().join(format!("tive-alone-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(home.join("state")).unwrap();
    let tive = |starts: bool| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_tive-bridge"));
        for (name, _) in
            std::env::vars().filter(|(name, _)| name.starts_with("TIVE") || name == "PORT" || name.starts_with("PI_"))
        {
            command.env_remove(name);
        }
        command.env("HOME", &home).env("USERPROFILE", &home).env("TIVE_HOME", home.join("state"));
        command.env("TIVE_LEAVES_AFTER", "8").current_dir(&home).args(["list", "--json"]);
        if starts {
            command.env("TIVE_STARTS", "1");
        }
        command.output().unwrap()
    };
    assert_eq!(tive(false).status.code(), Some(6), "tests and those with a home of their own start nothing");
    let first = tive(true);
    let why = String::from_utf8_lossy(&first.stderr).into_owned();
    assert!(first.status.success() && why.contains("starts here"), "{why}");
    let again = tive(true);
    assert!(again.status.success() && again.stderr.is_empty(), "it was still there");
    // The lock is let go of when it ends.
    let log = || std::fs::read_to_string(home.join("state/bridge.log")).unwrap_or_default();
    let until = std::time::Instant::now() + Duration::from_secs(40);
    while !log().contains("ends until somebody does") {
        assert!(std::time::Instant::now() < until, "it goes on: {}", log());
        std::thread::sleep(Duration::from_millis(200));
    }
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(tive(false).status.code(), Some(6), "nobody is there any more");
    std::fs::remove_dir_all(home).ok();
}
