//! Chats with an agent other than pi.

mod support;

use serde_json::{Value, json};
use support::{Bridge, Client, text};

fn new_chat(app: &mut Client, more: Value) -> String {
    let from = app.frames.len();
    let mut command = json!({"type": "new", "agent": "opencode", "localId": "n"});
    command.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    app.send(command);
    text(&app.wait_type(from, "created"), "sid").to_owned()
}

fn last_said(app: &mut Client, sid: &str) -> String {
    let messages = app.messages(sid);
    let said = messages.iter().rfind(|m| m["role"] == "assistant").expect("the agent said something");
    text(said, "text").to_owned()
}

fn ask(app: &mut Client, sid: &str, prompt: &str) -> String {
    let local = uuid::Uuid::new_v4().to_string();
    let from = app.prompt(sid, prompt, &local);
    app.wait_done(from, sid);
    last_said(app, sid)
}

#[test]
fn lists_what_is_installed_and_what_it_offers() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let offers = |f: &Value| {
        let agents = f["agents"].as_array().into_iter().flatten();
        agents.into_iter().any(|a| a["id"] == "opencode" && a["models"].as_array().is_some_and(|m| m.len() == 2))
    };
    let frame = app.wait(0, "the agent's models", offers);
    let agents: Vec<_> = frame["agents"].as_array().unwrap().iter().map(|a| text(a, "id")).collect();
    assert_eq!(agents, ["pi", "opencode"]);
    assert_eq!(frame["agents"][1]["defaultModel"]["label"], "Small");
}

#[test]
fn a_chat_is_kept_and_goes_on_after_a_restart() {
    let mut bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({}));
    assert_eq!(ask(&mut app, &sid, "hello"), "small: hello");
    bridge.restart();
    let mut app = bridge.connect();
    let list = app.wait_type(0, "sessions");
    let row = list["sessions"].as_array().unwrap().iter().find(|s| s["sid"] == *sid).expect("the chat is listed");
    assert_eq!((text(row, "agent"), text(row, "preview")), ("opencode", "hello"));
    app.open(&sid);
    assert_eq!(app.messages(&sid).len(), 2);
    // This agent forgets, which is no reason to be stuck.
    assert_eq!(ask(&mut app, &sid, "again"), "small: again");
    assert_eq!(app.messages(&sid).len(), 4);
}

#[test]
#[cfg(unix)]
fn an_agent_goes_on_without_the_bridge_and_a_cut_is_told_until_it_goes_on() {
    // One with a process for each chat.
    let fake = env!("CARGO_BIN_EXE_fakeacp");
    let mut bridge = Bridge::start_with(vec![("TIVE_GEMINI_BIN".into(), fake.into())]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({"agent": "gemini"}));
    assert_eq!(ask(&mut app, &sid, "hello"), "small: hello");
    let from = app.prompt(&sid, "ASK", "a1");
    app.wait_meta(from, &sid, "a question", |meta| meta["dialog"].is_object());
    bridge.restart();
    let mut app = bridge.connect();
    assert_eq!(text(&app.open(&sid)["meta"]["dialog"], "title"), "Run this command?");
    let from = app.mark();
    app.send(json!({"type": "ui_response", "sid": sid, "value": "Allow once"}));
    app.wait_done(from, &sid);
    assert_eq!(last_said(&mut app, &sid), "allowed execute");

    let from = app.prompt(&sid, "HANG", "a2");
    app.wait_text(from, &sid);
    bridge.stop();
    bridge.kill_all();
    bridge.launch();
    // However often it starts again.
    bridge.restart();
    let mut app = bridge.connect();
    assert_eq!(app.open(&sid)["meta"]["problem"]["interrupted"], true);
    assert_eq!(last_said(&mut app, &sid), "Working on it");
    ask(&mut app, &sid, "again");
    bridge.kill_all();
    bridge.launch();
    let mut app = bridge.connect();
    assert!(app.open(&sid)["meta"]["problem"].is_null());
}

#[test]
fn access_decides_what_is_asked() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({"access": "edits"}));
    assert_eq!(ask(&mut app, &sid, "EDIT"), "allowed edit");

    let from = app.prompt(&sid, "ASK", "a1");
    let meta = app.wait_meta(from, &sid, "a question", |meta| meta["dialog"].is_object());
    assert_eq!((text(&meta["dialog"], "title"), text(&meta["dialog"], "message")), ("Run this command?", "date"));
    app.send(json!({"type": "ui_response", "sid": sid, "value": "Reject"}));
    app.wait_done(from, &sid);
    assert_eq!(last_said(&mut app, &sid), "refused execute");

    app.send(json!({"type": "set_access", "sid": sid, "access": "full"}));
    assert_eq!(ask(&mut app, &sid, "ASK"), "allowed execute");
    app.send(json!({"type": "set_access", "sid": sid, "access": "ask"}));
    let from = app.prompt(&sid, "EDIT", "a2");
    app.wait_meta(from, &sid, "a question about the edit", |meta| meta["dialog"].is_object());
}

#[test]
fn models_change_within_a_chat_but_agents_do_not() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({}));
    ask(&mut app, &sid, "one");
    app.send(json!({"type": "set_model", "sid": sid, "provider": "opencode", "modelId": "large", "label": "Large"}));
    assert_eq!(ask(&mut app, &sid, "two"), "large: two");
    let from = app.frames.len();
    app.send(json!({"type": "set_model", "sid": sid, "agent": "pi", "provider": "fakeprov", "modelId": "fake-fast"}));
    app.wait_type(from, "error");
}

#[test]
fn another_agent_is_told_what_happened() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let (old, _) = app.new_chat(&bridge.project("b"));
    let from = app.prompt(&old, "the word is plum", "p");
    app.wait_done(from, &old);
    let from = app.frames.len();
    app.send(json!({"type": "hand_over", "sid": old, "agent": "opencode"}));
    let sid = text(&app.wait_type(from, "created"), "sid").to_owned();
    let said = ask(&mut app, &sid, "go on");
    assert!(said.contains("the word is plum") && said.ends_with("go on"), "{said}");
    // Told once, and not shown as something the user wrote.
    assert_eq!(app.messages(&sid)[0]["text"], "go on");
    assert_eq!(ask(&mut app, &sid, "more"), "small: more");
}

#[test]
fn stopping_silence_and_a_crash_are_all_survived() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({}));
    let from = app.prompt(&sid, "HANG", "h");
    app.wait(from, "the first words", |f| f["type"] == "a" && f["sid"] == *sid);
    app.send(json!({"type": "abort", "sid": sid}));
    app.wait_done(from, &sid);
    assert_eq!(last_said(&mut app, &sid), "Working on it");
    assert!(ask(&mut app, &sid, "SILENT").contains("stopped without an answer"));
    let from = app.prompt(&sid, "DIE", "d");
    app.wait(from, "the reason", |f| f["type"] == "toast" && text(f, "text").contains("out of luck"));
    assert_eq!(ask(&mut app, &sid, "alive?"), "small: alive?");
}

#[test]
fn a_signed_out_agent_says_what_to_do() {
    let bridge = Bridge::start_with_acp(&[("FAKEACP_SIGNED_OUT", "1")]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({}));
    let from = app.prompt(&sid, "hello", "h");
    app.wait(from, "how to sign in", |f| f["type"] == "toast" && text(f, "text").contains("opencode auth login"));
    app.wait_meta(from, &sid, "the chat to be idle", |meta| meta["busy"] == false);
}

#[test]
fn changes_of_a_turn_are_shown_undone_and_committed() {
    let bridge = Bridge::start_with_acp(&[]);
    let project = bridge.project("a");
    let git = |args: &[&str]| {
        let identity = ["-c", "user.name=t", "-c", "user.email=t@t"];
        let done = std::process::Command::new("git").current_dir(&project).args(identity).args(args).status();
        assert!(done.unwrap().success(), "{args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "t"]);
    git(&["config", "user.email", "t@t"]);
    std::fs::write(project.join("mine.txt"), "mine\n").unwrap();
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({"access": "full"}));
    let from = app.prompt(&sid, "WRITE", "w");
    app.wait_done(from, &sid);
    app.wait_meta(from, &sid, "the count of changes", |meta| meta["changes"]["files"] == 2);
    let mut ask = |command: Value, kind: &str| {
        let from = app.frames.len();
        let mut command = command;
        command["sid"] = json!(sid);
        app.send(command);
        app.wait_type(from, kind)
    };
    let paths = |frame: &Value| {
        let files = frame["files"].as_array().unwrap().iter();
        files.map(|file| text(file, "path").to_owned()).collect::<Vec<_>>()
    };
    let all = ask(json!({"type": "changes"}), "changes");
    assert_eq!((paths(&all), text(&all, "branch")), (vec!["mine.txt".into(), "wrote.txt".into()], "main"));
    assert_eq!(paths(&ask(json!({"type": "changes", "scope": "turn"}), "changes")), ["wrote.txt"]);
    let diff = ask(json!({"type": "diff", "path": "wrote.txt", "scope": "turn"}), "diff");
    assert!(text(&diff, "diff").contains("+by the agent"));
    ask(json!({"type": "diff", "path": "../../etc/passwd"}), "error");
    assert_eq!(paths(&ask(json!({"type": "undo_turn"}), "changes")), ["mine.txt"]);
    assert!(!project.join("wrote.txt").exists());
    let committed = ask(json!({"type": "commit", "message": "mine"}), "changes");
    assert!(paths(&committed).is_empty() && text(&committed, "note").starts_with("Committed"), "{committed}");
}

#[test]
fn a_chat_can_work_in_a_copy_of_the_project() {
    let bridge = Bridge::start_with_acp(&[]);
    let project = bridge.project("a").canonicalize().unwrap();
    let git = |args: &[&str]| {
        assert!(std::process::Command::new("git").current_dir(&project).args(args).status().unwrap().success());
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "t"]);
    git(&["config", "user.email", "t@t"]);
    git(&["commit", "-qm", "first", "--allow-empty"]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({"access": "full", "worktree": true, "cwd": project}));
    let from = app.prompt(&sid, "WRITE", "w");
    let meta = app.wait_meta(from, &sid, "the copy", |meta| meta["worktree"]["branch"].is_string());
    assert_eq!(meta["worktree"]["project"], json!(project));
    let copy = std::path::PathBuf::from(text(&meta, "cwd"));
    app.wait_done(from, &sid);
    assert!(copy.join("wrote.txt").exists() && !project.join("wrote.txt").exists());
    let listed = app.wait(from, "it under its project", |f| {
        let rows = f["sessions"].as_array().into_iter().flatten();
        rows.into_iter().any(|row| row["sid"] == *sid && row["project"] == json!(project))
    });
    drop(listed);
    app.send(json!({"type": "remove_worktree", "sid": sid}));
    let refused = app.wait_type(from, "error");
    assert!(text(&refused, "message").contains("not committed"), "{refused}");
    let from = app.mark();
    app.send(json!({"type": "commit", "sid": sid, "message": "wrote"}));
    app.wait_type(from, "changes");
    app.send(json!({"type": "merge", "sid": sid}));
    assert_eq!(app.wait_type(from, "merged")["into"], "main");
    assert!(project.join("wrote.txt").exists());
    app.send(json!({"type": "remove_worktree", "sid": sid}));
    app.wait(from, "it to be removed", |f| f["type"] == "toast" && text(f, "text").contains("Removed"));
    assert!(!copy.exists());
}

/// Of several chats, only the one that is looked at says everything.
fn ask_in(app: &mut Client, sid: &str, prompt: &str) -> String {
    app.open(sid);
    ask(app, sid, prompt)
}

#[test]
fn chats_share_a_process_and_nothing_else() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    // More than run at once with a process each.
    let chats: Vec<_> =
        (0..6).map(|n| new_chat(&mut app, json!({"localId": format!("n{n}"), "access": "ask"}))).collect();
    app.send(
        json!({"type": "set_model", "sid": chats[1], "provider": "opencode", "modelId": "large", "label": "Large"}),
    );
    app.open(&chats[0]);
    let from = app.prompt(&chats[0], "HANG", "h");
    app.wait(from, "the first words", |f| f["type"] == "a" && f["sid"] == *chats[0]);
    app.open(&chats[2]);
    let from = app.prompt(&chats[2], "ASK", "a");
    let meta = app.wait_meta(from, &chats[2], "a question", |meta| meta["dialog"].is_object());
    assert_eq!(meta["dialog"]["message"], "date");
    assert_eq!(ask_in(&mut app, &chats[1], "one"), "large: one");
    for sid in &chats[3..] {
        assert_eq!(ask_in(&mut app, sid, sid), format!("small: {sid}"));
    }
    app.open(&chats[2]);
    let from = app.frames.len();
    app.send(json!({"type": "ui_response", "sid": chats[2], "value": "Reject"}));
    app.wait_done(from, &chats[2]);
    assert_eq!(last_said(&mut app, &chats[2]), "refused execute");
    // Starting one over leaves the others alone.
    app.open(&chats[3]);
    let from = app.prompt(&chats[3], "/reload", "r");
    app.wait(from, "the reload", |f| f["type"] == "toast" && text(f, "text") == "Reloaded");
    let from = app.frames.len();
    app.send(json!({"type": "abort", "sid": chats[0]}));
    app.wait_done(from, &chats[0]);
    assert_eq!(last_said(&mut app, &chats[0]), "Working on it");
    assert_eq!(ask_in(&mut app, &chats[4], "still there"), "small: still there");
}

#[test]
fn a_shared_agent_that_dies_is_started_again_for_all() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let [one, two] = ["n1", "n2"].map(|n| new_chat(&mut app, json!({"localId": n})));
    assert_eq!(ask_in(&mut app, &two, "hi"), "small: hi");
    app.open(&one);
    let from = app.prompt(&one, "DIE", "d");
    app.wait(from, "the reason", |f| f["type"] == "toast" && text(f, "text").contains("out of luck"));
    assert_eq!(ask_in(&mut app, &two, "again"), "small: again");
    assert_eq!(ask_in(&mut app, &one, "again"), "small: again");
}

#[test]
fn tools_of_a_shared_agent_are_asked_about_in_their_own_chat() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let [one, two] = ["n1", "n2"].map(|n| new_chat(&mut app, json!({"localId": n})));
    let name = ask_in(&mut app, &one, "NAME");
    assert_ne!(name, ask_in(&mut app, &two, "NAME"));
    app.open(&one);
    let mut tool = bridge.connect();
    let act = |native: &str| json!({"type": "terminal_type", "id": "t", "sid": "", "native": native, "cwd": "/", "text": "ls"});
    let from = app.frames.len();
    tool.send(act(&name));
    let meta = app.wait_meta(from, &one, "the question", |meta| meta["dialog"].is_object());
    assert!(text(&meta["dialog"], "title").contains("act in your terminals"), "{meta}");
    app.open(&two);
    let snapshot = app.frames.iter().rfind(|f| f["type"] == "session" && f["sid"] == *two).unwrap();
    assert!(snapshot["meta"]["dialog"].is_null(), "{snapshot}");
    // Better nothing than a guess.
    tool.send(act("nobody"));
    assert!(text(&tool.wait_type(0, "error"), "message").contains("which chat"));
}
