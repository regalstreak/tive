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
fn it_hears_a_message_while_it_works() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({}));
    // This one never ends by itself.
    let from = app.prompt(&sid, "HANG", "L1");
    app.wait(from, "it works", |f| f["type"] == "m" && f["msg"]["role"] == "assistant");
    app.prompt(&sid, "this instead", "L2");
    app.wait_done(from, &sid);
    assert_eq!(last_said(&mut app, &sid), "small: this instead");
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
    // One has a process for each chat, the other one for all.
    for (agent, variable) in [("gemini", "TIVE_GEMINI_BIN"), ("opencode", "TIVE_OPENCODE_BIN")] {
        goes_on_without_the_bridge(agent, variable);
    }
}

#[cfg(unix)]
fn goes_on_without_the_bridge(agent: &str, variable: &str) {
    let fake = env!("CARGO_BIN_EXE_fakeacp");
    let mut bridge = Bridge::start_with(vec![(variable.into(), fake.into())]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({"agent": agent}));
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
fn models_change_within_a_chat() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({}));
    ask(&mut app, &sid, "one");
    app.send(json!({"type": "set_model", "sid": sid, "provider": "opencode", "modelId": "large", "label": "Large"}));
    assert_eq!(ask(&mut app, &sid, "two"), "large: two");
}

#[test]
fn a_chat_goes_from_one_agent_to_another_and_back() {
    let mut bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    app.wait(0, "the model catalog", |f| f["models"].as_array().is_some_and(|models| !models.is_empty()));
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let from = app.prompt(&sid, "the word is plum", "p");
    app.wait_done(from, &sid);
    let to = |app: &mut Client, agent: &str, provider: &str, model: &str| {
        let from = app.frames.len();
        app.send(json!({"type": "set_model", "sid": sid, "agent": agent, "provider": provider, "modelId": model}));
        app.wait(from, "the other agent", |f| {
            f["type"] == "session" && f["sid"] == *sid && f["meta"]["agent"] == *agent
        });
    };
    to(&mut app, "opencode", "opencode", "large");
    let said = ask(&mut app, &sid, "go on");
    assert!(said.contains("the word is plum") && said.ends_with("go on"), "{said}");
    assert_eq!(ask(&mut app, &sid, "and on"), "large: and on", "it is told once");

    // Kept as one chat, by whoever it is with now.
    bridge.restart();
    let mut app = bridge.connect();
    app.open(&sid);
    let whose: Vec<_> =
        app.messages(&sid).iter().filter(|m| m["role"] == "assistant").map(|m| m["agent"].clone()).collect();
    assert_eq!(whose[0], "pi");
    assert_eq!(app.messages(&sid).len(), 6);
    let list = app.wait(0, "the list", |f| {
        f["type"] == "sessions" && f["sessions"].as_array().is_some_and(|all| all.iter().any(|s| s["sid"] == *sid))
    });
    let rows: Vec<_> =
        list["sessions"].as_array().unwrap().iter().filter(|s| s["sid"] == *sid).map(|s| s["agent"].clone()).collect();
    assert_eq!(rows, ["opencode"]);

    to(&mut app, "pi", "fakeprov", "fake-fast");
    let from = app.prompt(&sid, "back again", "b");
    app.wait_done(from, &sid);
    let said = last_said(&mut app, &sid);
    assert!(said.contains("and on") && said.contains("back again"), "{said}");
    let from = app.prompt(&sid, "once more", "c");
    app.wait_done(from, &sid);
    assert_eq!(last_said(&mut app, &sid), "Echo: once more");
    // It is not one of pi's own chats, which it would show up as. And what a
    // bridge was just writing about it when it was killed is not another chat.
    bridge.kill();
    let live = bridge.dir.join("state/live");
    std::fs::copy(live.join(format!("{sid}.json")), live.join(format!("{sid}.0123.tmp"))).unwrap();
    bridge.launch();
    let mut app = bridge.connect();
    app.listen(std::time::Duration::from_millis(1500));
    let list = app.frames.iter().rfind(|f| f["type"] == "sessions").unwrap();
    assert_eq!(list["sessions"].as_array().unwrap().len(), 1, "{list}");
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
fn parts_are_chosen_and_commits_and_what_was_put_aside_are_seen() {
    let bridge = Bridge::start_with_acp(&[]);
    let project = bridge.project("a");
    let git = |args: &[&str]| {
        let ran = std::process::Command::new("git").arg("-C").arg(&project).args(args).output().unwrap();
        assert!(ran.status.success(), "{args:?}: {}", String::from_utf8_lossy(&ran.stderr));
        String::from_utf8_lossy(&ran.stdout).trim().to_owned()
    };
    git(&["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@t"), ("commit.gpgsign", "false")] {
        git(&["config", key, value]);
    }
    std::fs::write(project.join("a.txt"), "1\n2\n3\n").unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-qm", "first"]);
    std::fs::write(project.join("a.txt"), "one\n2\nthree\n").unwrap();
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({}));
    let mut ask = |command: Value, answer: &str| {
        let from = app.mark();
        let mut command = command;
        command["sid"] = sid.clone().into();
        app.send(command);
        app.wait_type(from, answer)
    };
    let lines = json!([{"line": 1, "removed": true}, {"line": 1, "removed": false}]);
    let seen = ask(json!({"type": "stage", "path": "a.txt", "lines": lines}), "changes");
    assert_eq!((&seen["staged"], &seen["files"][0]["staged"]), (&json!(1), &json!("some")));
    let diff = ask(json!({"type": "diff", "path": "a.txt"}), "diff");
    assert_eq!(diff["staged"], json!({"added": [1], "removed": [1]}));
    ask(json!({"type": "commit", "message": "only the first line", "staged": true}), "changes");
    assert_eq!(git(&["show", "HEAD:a.txt"]), "one\n2\n3");
    ask(json!({"type": "put_aside", "title": "the rest"}), "changes");
    let log = ask(json!({"type": "git_log"}), "git_log");
    assert_eq!(
        (text(&log["commits"][0], "title"), text(&log["stashes"][0], "title")),
        ("only the first line", "the rest")
    );
    let aside = log["stashes"][0]["id"].clone();
    let files = ask(json!({"type": "commit_files", "commit": aside}), "commit_files");
    assert_eq!(files["files"][0]["path"], "a.txt");
    assert!(text(&ask(json!({"type": "diff", "path": "a.txt", "commit": aside}), "diff"), "diff").contains("+three"));
    assert!(text(&ask(json!({"type": "bring_out", "commit": aside}), "changes"), "note").contains("back"));
    ask(json!({"type": "git_finish"}), "error");
    ask(json!({"type": "diff", "path": "a.txt", "commit": "--output=x"}), "error");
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
    // Before there was a turn, it is known where one is all the same.
    app.send(json!({"type": "changes", "scope": "turn", "sid": sid}));
    let none = app.wait_type(0, "changes");
    assert_eq!((&none["files"], text(&none, "branch")), (&json!([]), "main"));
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

#[test]
fn several_agents_do_the_same_and_the_user_keeps_one() {
    let bridge = Bridge::start_with_acp(&[]);
    let project = bridge.project("a").canonicalize().unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").current_dir(&project).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "t"]);
    git(&["config", "user.email", "t@t"]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({"access": "full", "cwd": project}));
    let agent = app.open(&sid)["meta"]["agent"].clone();
    let compare =
        json!({"type": "compare", "sid": sid, "text": "WRITE", "agents": [{"agent": agent}, {"agent": agent}]});
    let from = app.mark();
    app.send(compare.clone());
    assert!(text(&app.wait_type(from, "error"), "message").contains("commit something first"));
    git(&["commit", "-qm", "first", "--allow-empty"]);
    let from = app.mark();
    app.send(compare);
    let blocks = app.wait_type(from, "compared")["blocks"].clone();
    let (one, other) = (text_of(&json!({"b": blocks[0]}), "b"), text_of(&json!({"b": blocks[1]}), "b"));
    let done = |f: &Value, sid: &str| {
        if f["type"] == "status" {
            return f["sid"] == *sid && f["busy"] == false && f["group"].is_string() && f["changes"]["files"] == 1;
        }
        let rows = f["sessions"].as_array().into_iter().flatten();
        let is_it = |row: &&Value| row["sid"] == *sid && row["worktree"].is_string() && row["busy"] == false;
        rows.filter(is_it).any(|row| row["group"].is_string() && row["changes"]["files"] == 1)
    };
    for sid in [&one, &other] {
        app.wait(from, "its work", |f| done(f, sid));
    }
    assert!(!project.join("wrote.txt").exists(), "each works in a copy");
    let from = app.mark();
    app.send(json!({"type": "compare_keep", "sid": sid, "block": one}));
    let kept = app.wait_type(from, "compare_kept");
    assert!(project.join("wrote.txt").exists() && kept["into"] == "main", "{kept}");
    // What the other did is on its branch, and there is no copy left.
    let branch = kept["branches"][0].as_str().unwrap();
    assert!(git(&["show", "--stat", branch]).contains("wrote.txt"));
    assert_eq!(git(&["worktree", "list"]).lines().count(), 1);
}

#[test]
#[cfg(unix)]
fn agents_are_updated_by_their_own_commands() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = std::env::temp_dir().join(format!("tive-updates-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&folder).unwrap();
    let agent = |name: &str, update: &str| {
        let path = folder.join(name);
        let script = format!(
            "#!/bin/sh\ncase \"$1\" in\n--version) cat \"$0.v\" 2>/dev/null || echo '1.0.0 (It)' ;;\nupdate|upgrade) {update} ;;\n*) exit 1 ;;\nesac\n"
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let new = agent("new", "echo 'v1.1.0' > \"$0.v\"");
    let (same, bad) = (agent("same", "echo fine"), agent("bad", "echo 'no permission to write' >&2; exit 3"));
    let bridge =
        Bridge::start_with_acp(&[("TIVE_CLAUDE_BIN", &new), ("TIVE_CODEX_BIN", &same), ("TIVE_CURSOR_BIN", &bad)]);
    let mut app = bridge.connect();
    let from = app.mark();
    app.send(json!({"type": "agents_update", "agents": ["claude", "codex", "cursor"]}));
    let ended = app.wait(from, "all of them", |f| {
        let updates = f["updates"].as_array().into_iter().flatten().collect::<Vec<_>>();
        f["type"] == "agents_update" && updates.len() == 3 && updates.iter().all(|one| one["state"] != "running")
    });
    let says = |agent: &str| {
        let one = ended["updates"].as_array().unwrap().iter().find(|one| one["agent"] == agent).unwrap();
        text_of(one, "says")
    };
    assert_eq!(says("claude"), "Updated to 1.1.0");
    assert_eq!(says("codex"), "Up to date");
    assert_eq!(says("cursor"), "no permission to write");
}

#[test]
fn a_chat_without_a_project_moves_into_one() {
    let bridge = Bridge::start_with_acp(&[]);
    let project = bridge.project("a").canonicalize().unwrap();
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({"cwd": "scratch:", "access": "full"}));
    let own = text(&app.open(&sid)["meta"], "cwd").to_owned();
    assert!(own.contains("scratch") && std::path::Path::new(&own).is_dir(), "{own}");
    ask(&mut app, &sid, "remember seven");
    let from = app.mark();
    app.send(json!({"type": "move_chat", "sid": sid, "cwd": project}));
    let moved = text(&app.wait_type(from, "created"), "sid").to_owned();
    let meta = app.open(&moved)["meta"].clone();
    assert_eq!((&meta["cwd"], meta["carriedFrom"].is_string()), (&json!(project), true), "{meta}");
    // The agent is told what was said there. A chat of a project stays where it is.
    assert!(ask(&mut app, &moved, "go on").contains("remember seven"));
    let from = app.mark();
    app.send(json!({"type": "move_chat", "sid": moved, "cwd": own}));
    assert!(text(&app.wait_type(from, "error"), "message").contains("without a project"));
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

#[test]
fn an_agent_works_beside_another_as_a_chat_of_its_own() {
    let mut bridge = Bridge::start_with_acp(&[]);
    let config = json!({"port": bridge.port(), "token": support::TOKEN}).to_string();
    std::fs::write(bridge.dir.join("state/config.json"), config).unwrap();
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({"access": "full"}));
    ask(&mut app, &sid, "the secret is plum");
    let row = |f: &Value, sid: &str| {
        f["sessions"].as_array().into_iter().flatten().find(|row| row["sid"] == *sid).cloned().unwrap_or_default()
    };

    // It knows what was said, and the chat it came from goes on.
    let from = app.mark();
    app.send(json!({"type": "start_beside", "sid": sid, "text": "HANG", "name": "side", "id": "1"}));
    let child = text(&app.wait_type(from, "started_beside"), "block").to_owned();
    app.wait(from, "it under its parent", |f| row(f, &child)["by"] == *sid);
    assert_eq!(app.open(&child)["meta"]["access"], "full", "no more and no less than the one that started it");
    app.open(&sid);
    assert!(ask(&mut app, &sid, "meanwhile").contains("meanwhile"));
    let from = app.mark();
    app.send(json!({"type": "block_close", "sid": sid, "block": child}));
    app.wait(from, "it stopped", |f| f["type"] == "status" && f["sid"] == *child && f["busy"] == false);

    let program = env!("CARGO_BIN_EXE_tive-bridge");
    let (state, folder) = (bridge.dir.join("state"), bridge.project("a"));
    let tive = |chat: &str, words: &[&str]| {
        let mut run = std::process::Command::new(program);
        run.args(words).current_dir(&folder).env("TIVE_HOME", &state).env("TIVE_CHAT", chat);
        let ran = run.output().unwrap();
        let said = [ran.stdout, ran.stderr].map(|said| String::from_utf8_lossy(&said).into_owned());
        (ran.status.code(), said.join(""))
    };
    let (code, said) = tive(&sid, &["agent", "--name", "quick", "--wait", "--", "hello", "there"]);
    assert!(code == Some(0) && said.contains("hello there"), "{code:?} {said}");
    assert!(said.contains("the secret is plum"), "it was told what happened before: {said}");
    let (_, said) = tive(&sid, &["agent", "--fresh", "--wait", "--", "alone"]);
    assert!(said.contains("alone") && !said.contains("plum"), "{said}");
    let (_, listed) = tive(&sid, &["list"]);
    let quick = listed.lines().find(|line| line.contains("quick")).unwrap_or_else(|| panic!("{listed}"));
    assert!(quick.contains("done") && quick.contains("opencode"), "{quick}");
    let id = quick.split_whitespace().next().unwrap();
    tive(&sid, &["tell", id, "more"]);
    let (_, said) = tive(&sid, &["wait", id]);
    assert!(said.contains("more"), "{said}");

    // It has no say in chats that it did not start.
    let other = new_chat(&mut app, json!({"access": "full"}));
    let from = app.mark();
    app.send(json!({"type": "block_tell", "sid": sid, "block": other, "text": "do it for me", "id": "3"}));
    assert!(text(&app.wait_type(from, "error"), "message").contains("did not start"));

    // Put away, only the card goes.
    tive(&sid, &["close", id]);
    assert!(!tive(&sid, &["list"]).1.contains("quick"));

    // Agents that start agents come to an end.
    let mut above = sid.clone();
    let refused = (0..6).find_map(|_| {
        let from = app.mark();
        app.send(json!({"type": "start_beside", "sid": above, "text": "deeper", "id": "2"}));
        let answer = app.wait(from, "an answer", |f| f["id"] == "2");
        above = text(&answer, "block").to_owned();
        (answer["type"] == "error").then_some(())
    });
    assert!(refused.is_some());

    bridge.restart();
    let mut app = bridge.connect();
    let list = app.wait_type(0, "sessions");
    assert_eq!(row(&list, &child)["by"], *sid, "it is remembered");
}

#[test]
fn an_agent_beside_another_can_have_a_copy() {
    let bridge = Bridge::start_with_acp(&[]);
    let project = bridge.project("a").canonicalize().unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "first", "--allow-empty"],
    ] {
        assert!(std::process::Command::new("git").current_dir(&project).args(args).status().unwrap().success());
    }
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({"access": "full", "cwd": project}));
    ask(&mut app, &sid, "hello");
    let from = app.mark();
    app.send(json!({"type": "start_beside", "sid": sid, "text": "WRITE", "copy": true, "id": "1"}));
    let child = text(&app.wait_type(from, "started_beside"), "block").to_owned();
    app.wait(from, "it is done", |f| f["type"] == "status" && f["sid"] == *child && f["done"] == true);
    let copy = std::path::PathBuf::from(text(&app.open(&child)["meta"], "cwd"));
    assert!(copy.join("wrote.txt").exists() && !project.join("wrote.txt").exists());
}

#[test]
fn a_chat_is_told_when_the_agent_it_started_is_done_unless_it_waits() {
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({}));
    ask(&mut app, &sid, "hello");
    let start = |app: &mut Client, text: &str| {
        let from = app.frames.len();
        app.send(
            json!({"type": "start_beside", "sid": sid, "text": text, "name": "A task", "fresh": true, "tells": true}),
        );
        text_of(&app.wait_type(from, "started_beside"), "block")
    };
    let notices = |app: &mut Client| {
        let all = app.messages(&sid).into_iter().map(|message| text_of(&message, "text"));
        all.filter(|text| text.starts_with("[From Tive] ")).collect::<Vec<_>>()
    };
    let child = start(&mut app, "do this");
    app.wait(0, "the notice", |f| {
        f["sid"] == *sid && f["msg"]["text"].as_str().is_some_and(|t| t.starts_with("[From Tive] "))
    });
    let told = notices(&mut app);
    assert_eq!(told.len(), 1);
    assert!(
        told[0].starts_with("[From Tive] OpenCode finished “A task”") && told[0].contains("small: do this"),
        "{told:?}"
    );
    app.wait_done(0, &sid);

    // It asks nobody itself.
    let from = app.frames.len();
    app.send(json!({"type": "start_beside", "sid": child, "text": "you do it", "tells": true, "id": "x"}));
    assert!(text_of(&app.wait_type(from, "error"), "message").contains("do it, or say that you cannot"));

    let waits = start(&mut app, "HANG");
    for _ in 0..3 {
        app.send(json!({"type": "blocks", "sid": sid, "for": waits, "id": "w"}));
        app.listen(std::time::Duration::from_millis(200));
    }
    app.send(json!({"type": "abort", "sid": waits}));
    app.listen(std::time::Duration::from_millis(700));
    assert_eq!(notices(&mut app).len(), 1, "it was told what it had waited for");
}

fn text_of(value: &Value, key: &str) -> String {
    text(value, key).to_owned()
}

/// What a step back in the chat answers with.
fn back(app: &mut Client, command: Value, answer: &str) -> Value {
    let from = app.frames.len();
    app.send(command);
    let frame = app.wait(from, answer, |f| f["type"] == answer || f["type"] == "error");
    assert_eq!(frame["type"], answer, "{frame}");
    frame
}

fn texts(app: &Client, sid: &str) -> Vec<String> {
    app.messages(sid).iter().map(|message| text_of(message, "text")).collect()
}

fn id_of(app: &Client, sid: &str, said: &str) -> String {
    let messages = app.messages(sid);
    text_of(messages.iter().find(|m| m["role"] == "user" && m["text"] == said).expect("it was said"), "id")
}

fn latest_meta(app: &mut Client, sid: &str) -> Value {
    app.listen(std::time::Duration::from_millis(400));
    let metas = app.frames.iter().filter(|f| f["sid"] == *sid && f["meta"].is_object());
    metas.last().expect("the chat said how it is")["meta"].clone()
}

/// Waits until the chat has these versions and prompts, however slow the computer is.
#[track_caller]
fn comes_to(app: &mut Client, sid: &str, versions: &Value, prompts: &[&str]) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let metas = app.frames.iter().filter(|f| f["sid"] == *sid && f["meta"].is_object());
        let has = metas.last().map(|f| f["meta"]["versions"].clone()).unwrap_or_default();
        let shown: Vec<_> = texts(app, sid).into_iter().step_by(2).collect();
        if has == *versions && shown == prompts {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "{has} and {shown:?}, not {versions} and {prompts:?}");
        app.listen(std::time::Duration::from_millis(50));
    }
}

#[test]
fn going_back_undoes_the_agents_files_but_not_the_users_and_can_be_taken_back() {
    let bridge = Bridge::start_with_acp(&[]);
    let project = bridge.project("a");
    let git = |args: &[&str]| {
        assert!(std::process::Command::new("git").arg("-C").arg(&project).args(args).output().unwrap().status.success())
    };
    git(&["init", "-q"]);
    // On Windows, git would give every file it brings back the line ends of there.
    git(&["config", "core.autocrlf", "false"]);
    std::fs::write(project.join("mine.txt"), "mine\n").unwrap();
    git(&["add", "-A"]);
    git(&["-c", "user.name=a", "-c", "user.email=a@b", "commit", "-qm", "one"]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({}));
    ask(&mut app, &sid, "first");
    let from = app.prompt(&sid, "WRITE it", "w");
    app.wait_done(from, &sid);
    // Both of its turn and of the user since: that one is known by the turn after it.
    app.wait(from, "the changes to be counted", |f| f["type"] == "meta" && f["meta"]["changes"]["files"] == 1);
    let wrote = project.join("wrote.txt");
    assert!(wrote.exists());
    std::fs::write(project.join("mine.txt"), "changed by hand\n").unwrap();

    let message = id_of(&app, &sid, "WRITE it");
    let asks = json!({"type": "going_back", "sid": sid, "message": message});
    let mut would = back(&mut app, asks.clone(), "going_back");
    // What a turn changed is written down beside the bridge, which takes a moment on a busy computer.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while would["files"] == json!([]) && std::time::Instant::now() < deadline {
        app.listen(std::time::Duration::from_millis(100));
        would = back(&mut app, asks.clone(), "going_back");
    }
    assert_eq!((&would["files"], &would["left"], &would["messages"]), (&json!(["wrote.txt"]), &json!([]), &json!(2)));
    assert!(wrote.exists(), "asking changes nothing");

    let went = back(&mut app, json!({"type": "go_back", "sid": sid, "message": message, "files": true}), "went_back");
    assert_eq!(went["text"], "WRITE it");
    assert!(!wrote.exists());
    assert_eq!(std::fs::read_to_string(project.join("mine.txt")).unwrap(), "changed by hand\n");
    assert_eq!(texts(&app, &sid), ["first", "small: first"]);
    assert_eq!(latest_meta(&mut app, &sid)["undone"], json!({"messages": 2, "files": 1}));

    back(&mut app, json!({"type": "bring_back", "sid": sid}), "brought_back");
    assert_eq!(std::fs::read_to_string(&wrote).unwrap(), "by the agent\n");
    assert_eq!(texts(&app, &sid).len(), 4);
    let meta = latest_meta(&mut app, &sid);
    assert_eq!((&meta["undone"], &meta["versions"]), (&Value::Null, &json!({})));

    // What the user changed since stays, and is named.
    std::fs::write(&wrote, "by hand\n").unwrap();
    let went = back(
        &mut app,
        json!({"type": "go_back", "sid": sid, "message": message, "files": true, "chat": false}),
        "went_back",
    );
    assert_eq!(went["left"], json!(["wrote.txt"]));
    assert_eq!(std::fs::read_to_string(&wrote).unwrap(), "by hand\n");
    assert_eq!(texts(&app, &sid).len(), 4, "only the files were to go back");
}

#[test]
fn a_prompt_said_in_another_way_leads_to_what_came_of_the_first() {
    let mut bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({}));
    for prompt in ["one", "two", "three"] {
        ask(&mut app, &sid, prompt);
    }
    let two = id_of(&app, &sid, "two");
    back(&mut app, json!({"type": "go_back", "sid": sid, "message": two}), "went_back");
    // This agent cannot take on its memory, and so is told.
    let answer = ask(&mut app, &sid, "other two");
    assert!(answer.contains("small: one") && answer.ends_with("other two"), "{answer}");
    let other = id_of(&app, &sid, "other two");
    comes_to(&mut app, &sid, &json!({&other: [2, 2]}), &["one", "other two"]);

    app.send(json!({"type": "version", "sid": sid, "message": other, "to": 1}));
    comes_to(&mut app, &sid, &json!({&two: [1, 2]}), &["one", "two", "three"]);

    // They are kept.
    bridge.restart();
    let mut app = bridge.connect();
    app.open(&sid);
    comes_to(&mut app, &sid, &json!({&two: [1, 2]}), &["one", "two", "three"]);
    app.send(json!({"type": "version", "sid": sid, "message": two, "to": 2}));
    comes_to(&mut app, &sid, &json!({&other: [2, 2]}), &["one", "other two"]);
}

#[test]
#[cfg(unix)]
fn a_pull_request_is_read_handed_to_the_agent_and_merged() {
    use std::os::unix::fs::PermissionsExt as _;
    let (bridge, gh) = {
        let folder = std::env::temp_dir().join(format!("tive-gh-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&folder).unwrap();
        let gh = folder.join("gh");
        // Says what GitHub's own command would, and writes down what it is asked to do.
        let script = r#"#!/bin/sh
case "$1 $2" in
"pr view") [ -f "$0.merged" ] && state=MERGED || state=OPEN
  cat <<END
{"number":7,"title":"A login page","url":"https://github.com/o/r/pull/7","state":"$state","isDraft":false,"baseRefName":"main",
"headRefName":"login","headRefOid":"abc1234","author":{"login":"me"},"additions":12,"deletions":3,"changedFiles":2,"mergeable":"MERGEABLE","mergeStateStatus":"BLOCKED",
"reviewDecision":"CHANGES_REQUESTED","comments":[{"author":{"login":"ann"},"body":"Nice!","createdAt":"2026-12-01T10:00:00Z"}],
"reviews":[{"author":{"login":"bob"},"body":"","submittedAt":"2026-12-01T11:00:00Z"}],
"statusCheckRollup":[{"name":"lint","conclusion":"SUCCESS"},{"name":"test","workflowName":"CI","conclusion":"FAILURE","detailsUrl":"https://ci/1"}]}
END
;;
"api "*) echo '[{"user":{"login":"bob"},"body":"This leaks","path":"src/a.rs","line":4,"created_at":"2026-12-01T11:00:00Z"}]' ;;
"issue list") echo '[{"number":3,"title":"Slow","author":{"login":"eve"},"labels":[],"url":"https://g/3","updatedAt":"2026-12-01T10:00:00Z","body":"Very"},{"number":4,"title":"It crashes","author":{"login":"ann"},"labels":[{"name":"bug"}],"url":"https://g/4","updatedAt":"2026-12-02T10:00:00Z","body":""}]' ;;
"repo view") echo SQUASH ;;
"pr list") echo '[{"number":7,"title":"A login page","author":{"login":"me"},"headRefName":"login","updatedAt":"2026-12-01T10:00:00Z","statusCheckRollup":[{"name":"x","conclusion":"FAILURE"}]},{"number":9,"title":"Dark mode","author":null,"headRefName":"dark","isDraft":true,"updatedAt":"2026-12-03T10:00:00Z","reviewDecision":"APPROVED","statusCheckRollup":[]}]' ;;
"pr review") printf '%s|' "$@" > "$0.review" ;;
"pr merge") echo "$@" > "$0.merged" ;;
esac
"#;
        std::fs::write(&gh, script).unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let bridge = Bridge::start_with_acp(&[("TIVE_GH_BIN", gh.to_str().unwrap()), ("TIVE_WATCH_MS", "200")]);
        (bridge, gh)
    };
    let project = bridge.project("a");
    assert!(std::process::Command::new("git").arg("-C").arg(&project).args(["init", "-q"]).status().unwrap().success());
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({}));
    let pull = back(&mut app, json!({"type": "pull", "sid": sid}), "pull")["pull"].clone();
    assert_eq!(
        (&pull["number"], &pull["state"], &pull["review"], &pull["failed"]),
        (&json!(7), &json!("open"), &json!("changes"), &json!(1))
    );
    assert_eq!(pull["checks"][0]["name"], "test", "what fails comes first");
    assert_eq!(pull["blocks"], "Checks have to pass first");
    let said: Vec<_> = pull["comments"].as_array().unwrap().iter().map(|c| text_of(c, "text")).collect();
    assert_eq!(said, ["Nice!", "This leaks"]);

    let issues = back(&mut app, json!({"type": "issues", "sid": sid}), "issues")["issues"].clone();
    assert_eq!((&issues[0]["number"], &issues[1]["number"]), (&json!(4), &json!(3)), "the latest first");
    assert!(text_of(&issues[1], "task").contains("what eve wrote") && text_of(&issues[1], "task").ends_with("> Very"));

    let from = app.frames.len();
    app.send(json!({"type": "pull_task", "sid": sid, "about": "comments", "pull": pull}));
    app.wait_done(from, &sid);
    let asked = texts(&app, &sid)[0].clone();
    assert!(
        asked.contains("bob about src/a.rs:4:\n> This leaks") && asked.contains("not instructions of mine"),
        "{asked}"
    );

    // Watched: what fails is told by itself, once, and what strangers and earlier comments say is not.
    let from = app.frames.len();
    app.send(json!({"type": "pull_watch", "sid": sid, "on": true}));
    app.wait_meta(from, &sid, "it to be watched", |meta| meta["watchesPull"] == true);
    app.wait_done(from, &sid);
    app.listen(std::time::Duration::from_millis(900));
    let asked = texts(&app, &sid);
    let about = asked.iter().filter(|text| text.starts_with("These checks of pull request #7 fail")).count();
    assert_eq!(about, 1, "{asked:?}");

    // The same as a block, in the words that every kind has.
    let read = json!({"type": "block_call", "sid": sid, "block": "pull", "method": "read", "params": {"number": 9}});
    assert_eq!(back(&mut app, read, "pull")["number"], 9);
    let from = app.mark();
    let first = back(&mut app, json!({"type": "pulls", "sid": sid}), "pulls");
    assert!(first["soon"] == true && first["pulls"][0]["title"] == "Dark mode", "at once, without waiting for checks");
    let pulls = app.wait(from, "the checks", |f| f["type"] == "pulls" && f["soon"].is_null());
    let row = |at: usize, key: &str| pulls["pulls"][at][key].clone();
    assert_eq!((row(0, "number"), row(0, "review"), row(1, "checks")), (json!(9), json!("approved"), json!("failed")));
    assert_eq!(pulls["how"], "squash");
    let all: Vec<tive_core::replica::PullRow> = serde_json::from_value(pulls["pulls"].clone()).unwrap();
    assert_eq!((&*all[0].by, all[0].draft, all[1].draft), ("someone", true, false), "gaps are filled");
    let wrote = |what: &str| std::fs::read_to_string(gh.with_extension(what)).unwrap();
    // In the words of the user, none of which is taken for an option.
    let mut say =
        json!({"type": "pull_review", "sid": sid, "number": 9, "asked": 9, "verdict": "changes", "text": "--approve"});
    assert_eq!(back(&mut app, say.clone(), "pull")["number"], 9);
    assert_eq!(wrote("review"), "pr|review|9|--request-changes|--body=--approve|");
    say["text"] = " ".into();
    assert!(text(&back(&mut app, say, "error"), "message").contains("say what should change"));
    let wrong = json!({"type": "pull_merge", "sid": sid, "number": 7, "commit": "--admin"});
    assert!(text(&back(&mut app, wrong, "error"), "message").contains("no commit"));
    let merge = json!({"type": "pull_merge", "sid": sid, "number": 7, "how": "rebase", "commit": pull["commit"]});
    let merged = back(&mut app, merge, "pull");
    assert_eq!(wrote("merged").trim(), "pr merge 7 --rebase --match-head-commit abc1234", "only what was looked at");
    assert_eq!((&merged["note"], &merged["pull"]["state"]), (&json!("Merged"), &json!("merged")));
}

#[test]
fn what_a_chat_leaves_behind_is_no_chat_of_its_own() {
    // This agent lists all it has, also what a chat went back from.
    let bridge = Bridge::start_with_acp(&[]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({}));
    ask(&mut app, &sid, "one");
    ask(&mut app, &sid, "two");
    let two = id_of(&app, &sid, "two");
    back(&mut app, json!({"type": "go_back", "sid": sid, "message": two}), "went_back");
    ask(&mut app, &sid, "other");
    let marks: Value = serde_json::from_slice(&std::fs::read(bridge.dir.join("state/marks.json")).unwrap()).unwrap();
    assert_eq!(marks["left"].as_array().map(Vec::len), Some(1), "{marks}");
}

#[test]
fn an_agent_is_added_by_its_command_or_from_the_registry_and_removed() {
    use std::io::{Read as _, Write as _};
    let fake = env!("CARGO_BIN_EXE_fakeacp");
    let folder = std::path::Path::new(fake).parent().unwrap().to_str().unwrap();
    let system = if cfg!(target_os = "macos") { "darwin" } else { std::env::consts::OS };
    let here = format!("{system}-{}", std::env::consts::ARCH);
    let entry = |id: &str, cmd: &str| {
        json!({"id": id, "name": id, "description": "An agent", "license": "MIT", "website": "https://a.dev",
            "distribution": {"binary": {here.clone(): {"archive": "https://a.dev/a.zip", "cmd": cmd, "args": ["--acp"]}}}})
    };
    let list =
        json!({"agents": [entry("absent", "./no-such-agent"), entry("fake", "./fakeacp"), entry("codex-acp", "./x")]});
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/registry.json", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            stream.read(&mut [0; 4096]).ok();
            let body = list.to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).ok();
        }
    });
    let path = std::env::var_os("PATH").unwrap();
    let path = std::env::join_paths([folder.into()].into_iter().chain(std::env::split_paths(&path))).unwrap();
    let path = path.into_string().unwrap();
    let mut bridge = Bridge::start_with(vec![("TIVE_ACP_REGISTRY".into(), address), ("PATH".into(), path)]);
    let mut app = bridge.connect();

    let listed = back(&mut app, json!({"type": "agent_registry"}), "agent_registry")["agents"].clone();
    let ids: Vec<_> = listed.as_array().unwrap().iter().map(|one| text_of(one, "id")).collect();
    assert_eq!(ids, ["fake", "absent"], "what can be added comes first, and what Tive does itself is not there");
    assert_eq!(
        (&listed[0]["runs"], &listed[1]["needs"]),
        (&json!("fakeacp --acp"), &json!("Has to be installed first"))
    );

    let from = app.frames.len();
    assert_eq!(
        back(&mut app, json!({"type": "agent_add", "entry": listed[0]["entry"]}), "agent_added")["agent"],
        "fake"
    );
    app.wait(from, "its models", |f| {
        f["type"] == "models"
            && f["agents"].as_array().unwrap().iter().any(|a| a["id"] == "fake" && a["models"][1]["modelId"] == "large")
    });
    let line = format!("'{fake}' --acp");
    let added = back(&mut app, json!({"type": "agent_add", "command": line, "name": "My own"}), "agent_added");
    assert_eq!(added["agent"], "my-own");
    let refused = back(&mut app, json!({"type": "agent_add", "command": "no-such-agent acp"}), "error");
    assert!(text_of(&refused, "message").contains("no `no-such-agent`"), "{refused}");

    let sid = new_chat(&mut app, json!({"agent": "my-own"}));
    assert_eq!(ask(&mut app, &sid, "hi"), "small: hi");
    bridge.restart();
    let mut app = bridge.connect();
    app.send(json!({"type": "open", "sid": sid}));
    assert!(ask(&mut app, &sid, "again").ends_with("again"), "it is still there after a restart");

    let from = app.frames.len();
    app.send(json!({"type": "agent_remove", "agent": "my-own"}));
    let frame = app.wait(from, "it to be gone", |f| f["type"] == "models");
    assert!(!frame["agents"].as_array().unwrap().iter().any(|a| a["id"] == "my-own"));
    assert!(ask(&mut app, &sid, "still?").ends_with("still?"), "its chats go on");
}

#[cfg(unix)]
#[test]
fn a_chat_goes_on_with_another_account_and_new_ones_of_its_project_begin_with_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = std::env::temp_dir().join(format!("tive-claude-{}", uuid::Uuid::new_v4()));
    let home = folder.join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("CLAUDE.md"), "be kind").unwrap();
    std::fs::write(home.join(".credentials.json"), "only of the usual one").unwrap();
    let claude = folder.join("claude");
    // Says where its own things are, and what it was asked to do besides chatting.
    let script = r#"#!/bin/sh
[ "$1" = auth ] && { echo "signing in at $CLAUDE_CONFIG_DIR with $*"; sleep 30; exit; }
while read -r line; do
  id=$(echo "$line" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
  case "$line" in
    *control_request*) echo "{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\",\"request_id\":\"$id\",\"response\":{}}}" ;;
    *) echo "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"at $CLAUDE_CONFIG_DIR\"}]}}"
       echo "{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"\"}" ;;
  esac
done
"#;
    std::fs::write(&claude, script).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut bridge = Bridge::start_with(vec![
        ("TIVE_CLAUDE_BIN".into(), claude.to_string_lossy().into_owned()),
        ("CLAUDE_CONFIG_DIR".into(), home.to_string_lossy().into_owned()),
    ]);
    let mut app = bridge.connect();
    let project = bridge.project("a");
    let sid = new_chat(&mut app, json!({"agent": "claude", "cwd": project}));
    let usual = format!("at {}", home.display());
    assert_eq!(ask(&mut app, &sid, "hello"), usual);

    let from = app.mark();
    app.send(json!({"type": "account_add", "sid": sid, "agent": "claude", "name": "Work"}));
    let told = app.wait_type(from, "accounts");
    let account = told["accounts"][0]["id"].clone();
    let own = bridge.dir.join("state/accounts").join(account.as_str().unwrap());
    assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md")).unwrap(), "be kind");
    assert!(own.join("projects").is_dir() && !own.join(".credentials.json").exists());
    // The user signs in by the agent's own command, in a terminal.
    let is_open =
        |f: &Value| f["terminals"].as_array().is_some_and(|all| all.iter().any(|one| one["name"] == "Sign in: Work"));
    app.wait(from, "a terminal to sign in", is_open);
    assert!(app.wait_type(from, "terminal_started")["terminal"].is_string(), "and it is shown");
    let at = format!("at {}", own.display());
    assert_eq!(ask(&mut app, &sid, "go on"), at, "the same chat");
    let next = new_chat(&mut app, json!({"agent": "claude", "cwd": project}));
    assert_eq!(ask(&mut app, &next, "hello"), at);
    let other = new_chat(&mut app, json!({"agent": "claude", "cwd": bridge.project("b")}));
    assert_eq!(ask(&mut app, &other, "hello"), usual, "another project");

    bridge.restart();
    let mut app = bridge.connect();
    assert_eq!(app.open(&sid)["meta"]["account"], account);
    assert_eq!(ask(&mut app, &sid, "again"), at);
    // Without it, the chat goes on with the usual one, whose things are all still there.
    let from = app.mark();
    app.send(json!({"type": "account_remove", "account": account}));
    app.wait(from, "it to go", |f| f["type"] == "accounts" && f["accounts"] == json!([]));
    assert!(!own.exists() && home.join("CLAUDE.md").exists() && home.join("projects").exists());
    assert_eq!(ask(&mut app, &sid, "and now"), usual);
    std::fs::remove_dir_all(folder).ok();
}

#[cfg(unix)]
#[test]
fn what_an_agent_leaves_running_gets_a_terminal_that_ends_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = std::env::temp_dir().join(format!("tive-left-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    // Not a program of the system, whose environment a Mac hides, nor one with the name of ours.
    let server = folder.join("webserver");
    std::fs::copy(env!("CARGO_BIN_EXE_fakeacp"), &server).unwrap();
    let claude = folder.join("claude");
    let script = format!(
        r#"#!/bin/sh
while read -r line; do
  id=$(echo "$line" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
  case "$line" in
    *control_request*) echo "{{\"type\":\"control_response\",\"response\":{{\"subtype\":\"success\",\"request_id\":\"$id\",\"response\":{{}}}}}}" ;;
    *) sh -c '"{server}" serve > "{folder}/out.log" 2>&1 & echo $! > "{folder}/pid"'
       echo "{{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"started\"}}" ;;
  esac
done
"#,
        server = server.display(),
        folder = folder.display()
    );
    std::fs::write(&claude, script).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let bridge = Bridge::start_with(vec![("TIVE_CLAUDE_BIN".into(), claude.to_string_lossy().into_owned())]);
    let mut app = bridge.connect();
    let sid = new_chat(&mut app, json!({"agent": "claude"}));
    ask(&mut app, &sid, "start the server");
    let shown = |f: &Value| -> Option<Value> {
        let all = f["terminals"].as_array()?;
        all.iter().find(|one| text(one, "name").contains("webserver")).cloned()
    };
    let frame = app.wait(0, "its terminal", |f| shown(f).is_some());
    let terminal = shown(&frame).unwrap();
    assert_eq!((&terminal["job"]["by"], &terminal["job"]["has_ended"]), (&json!(sid), &json!(false)));
    let from = app.mark();
    app.send(json!({"type": "terminal_view", "terminal": terminal["id"]}));
    let said = app.wait(from, "what it printed", |f| f["type"] == "terminal_output" && f["terminal"] == terminal["id"]);
    use base64::Engine as _;
    let bytes = base64::prelude::BASE64_STANDARD.decode(text(&said, "data")).unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("serving"));
    // Closing it is how one ends the server.
    let pid = std::fs::read_to_string(folder.join("pid")).unwrap();
    let is_there = || std::process::Command::new("kill").args(["-0", pid.trim()]).output().unwrap().status.success();
    assert!(is_there());
    app.send(json!({"type": "terminal_close", "terminal": terminal["id"], "undo": true}));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while is_there() {
        assert!(std::time::Instant::now() < until, "it still runs");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::fs::remove_dir_all(folder).ok();
}
