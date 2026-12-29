//! Plays recorded sessions of the real programs, which a fake model drove.

use super::*;
use crate::live::Messages;
use tive_proto::Role;

fn launch(id: &str, access: Access) -> Launch {
    // What is in the recordings is only allowed in a folder that exists.
    std::fs::create_dir_all("/tmp/cap/repo").unwrap();
    Launch {
        kind: kind(id),
        sid: "sid".into(),
        cwd: "/tmp/cap/repo".into(),
        native: None,
        model: None,
        thinking: None,
        access,
        was_answered: false,
        replay: false,
        tools: serde_json::json!([]),
        fork: None,
        guide: String::new(),
    }
}

struct Played {
    messages: Messages,
    events: Vec<Value>,
    written: Vec<Value>,
}

impl Played {
    fn of<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Value> {
        self.events.iter().filter(move |event| event["type"] == kind)
    }

    fn tools(&self) -> Vec<(&str, &str, &str)> {
        let tools = self.messages.all().iter().filter(|m| m.role == Role::Tool);
        tools
            .map(|m| {
                let what = m.tool_command.as_deref().or(m.tool_path.as_deref()).unwrap_or_default();
                (m.tool_name.as_deref().unwrap_or_default(), what, m.tool_diff.as_str())
            })
            .collect()
    }
}

/// Feeds a recording's lines in, answering every question with `answer`.
fn play(recording: &str, launch: Launch, answer: &str) -> Played {
    let mut translator = launch.translator().unwrap();
    let mut out = Out::default();
    let mut played = Played { messages: Messages::default(), events: Vec::new(), written: Vec::new() };
    translator.start(&mut out);
    translator.command(&json!({"type": "get_state", "id": "boot"}), &mut out);
    translator.command(&json!({"type": "prompt", "id": "p", "message": "go"}), &mut out);
    let lines = recording.lines().filter_map(|line| line.strip_prefix("< "));
    for line in lines {
        translator.output(&serde_json::from_str(line).unwrap(), &mut out);
        while !out.events.is_empty() || !out.write.is_empty() {
            played.written.append(&mut out.write);
            for event in std::mem::take(&mut out.events) {
                if event["type"] == "extension_ui_request" && event["method"] == "select" {
                    let reply = json!({"type": "extension_ui_response", "id": event["id"], "value": answer});
                    translator.command(&reply, &mut out);
                }
                played.messages.apply(&event);
                played.events.push(event);
            }
        }
    }
    played
}

/// The recordings number their own calls; ours must come out the same.
fn renumber(recording: &str, from: &[(&str, &str)]) -> String {
    from.iter().fold(recording.to_owned(), |text, (theirs, ours)| text.replace(theirs, ours))
}

const OPENCODE: &str = include_str!("../../tests/recorded/opencode.jsonl");
const CODEX: &str = include_str!("../../tests/recorded/codex.jsonl");
const CLAUDE: &str = include_str!("../../tests/recorded/claude.jsonl");

fn opencode() -> String {
    // The recording also set a model, as its third call.
    let kept = OPENCODE.lines().filter(|line| !line.contains(r#""id":3,"result""#));
    renumber(&kept.collect::<Vec<_>>().join("\n"), &[(r#""id":4,"result""#, r#""id":3,"result""#)])
}

fn check(played: &Played) {
    assert_eq!(played.of("agent_start").count(), 1);
    assert_eq!(played.of("agent_settled").count(), 1);
    let said = played.messages.all().iter().rfind(|m| m.role == Role::Assistant).unwrap();
    assert_eq!(said.text, "It has **3** lines.");
    assert!(played.messages.all().iter().all(|m| !m.is_streaming), "{:?}", played.messages.all());
    let command = played.messages.all().iter().find(|m| m.tool_name.as_deref() == Some("bash")).unwrap();
    assert_eq!(command.tool_result.trim(), "3 notes.txt");
}

#[test]
fn opencode_edits_asks_and_answers() {
    let played = play(&opencode(), launch("opencode", Access::Edits), "Allow once");
    check(&played);
    let path = "/tmp/cap/repo/notes.txt";
    let edit = " alpha\n beta\n+gamma";
    assert_eq!(played.tools(), [("read", path, ""), ("edit", path, edit), ("bash", "wc -l notes.txt", "")]);
    let asked: Vec<_> = played.of("extension_ui_request").map(|e| (e["title"].clone(), e["message"].clone())).collect();
    assert_eq!(asked.last().unwrap(), &("Run this command?".into(), "wc -l notes.txt".into()));
    let usage = played.of("usage").last().unwrap();
    assert_eq!((&usage["used"], &usage["size"]), (&json!(1200), &json!(100000)));
    assert_eq!(played.messages.all()[0].thinking, "I should read it first.");
}

#[test]
fn full_access_never_asks() {
    for (id, recording) in [("opencode", opencode()), ("codex", CODEX.into()), ("claude", CLAUDE.into())] {
        let played = play(&recording, launch(id, Access::Full), "");
        assert_eq!(played.of("extension_ui_request").count(), 0, "{id}");
    }
}

#[test]
fn codex_edits_asks_and_answers() {
    let played = play(CODEX, launch("codex", Access::Edits), "Allow once");
    check(&played);
    let edit = " beta\n+gamma";
    assert_eq!(played.tools(), [("edit", "/tmp/cap/repo/notes.txt", edit), ("bash", "wc -l notes.txt", "")]);
    // The file change went through without a question.
    let asked: Vec<_> = played.of("extension_ui_request").map(|e| e["message"].clone()).collect();
    assert_eq!(asked, ["wc -l notes.txt"]);
    assert!(played.written.contains(&json!({"id": 0, "result": {"decision": "accept"}})));
    assert!(played.written.contains(&json!({"id": 1, "result": {"decision": "accept"}})));
}

#[test]
fn codex_asks_about_edits_when_told_to() {
    let played = play(CODEX, launch("codex", Access::Ask), "Don't allow");
    let asked: Vec<_> = played.of("extension_ui_request").map(|e| e["title"].clone()).collect();
    assert_eq!(asked, ["Change this file?", "Run this command?"]);
    assert!(played.written.contains(&json!({"id": 0, "result": {"decision": "decline"}})));
}

#[test]
fn claude_edits_asks_and_answers() {
    let recording = renumber(CLAUDE, &[(r#""request_id":"i1""#, r#""request_id":"tive_1""#)]);
    let played = play(&recording, launch("claude", Access::Edits), "Allow once");
    check(&played);
    let path = "/tmp/cap/repo/notes.txt";
    let command = "wc -l notes.txt; touch /tmp/cap/touched";
    let edit = " alpha\n beta\n+gamma";
    assert_eq!(played.tools(), [("read", path, ""), ("edit", path, edit), ("bash", command, "")]);
    let reply = played.written.iter().find(|line| line["type"] == "control_response").unwrap();
    assert_eq!(reply["response"]["response"]["behavior"], "allow");
    assert_eq!(reply["response"]["response"]["updatedInput"]["command"], command);
    let usage = played.of("usage").last().unwrap();
    assert_eq!((&usage["size"], &usage["cost"]), (&json!(1_000_000), &json!(0.0224)));
}

#[test]
fn an_agent_that_is_not_signed_in_says_how_to() {
    let mut translator = launch("cursor", Access::Edits).translator().unwrap();
    let mut out = Out::default();
    translator.start(&mut out);
    translator.output(&json!({"id": 1, "result": {"agentCapabilities": {}}}), &mut out);
    let error = json!({"code": -32000, "message": "Authentication required"});
    translator.output(&json!({"id": 2, "error": error}), &mut out);
    let failed = out.events.last().unwrap();
    assert_eq!(failed["type"], "agent_failed");
    assert!(failed["error"].as_str().unwrap().contains("cursor-agent login"), "{failed}");
}

#[test]
fn a_turn_that_ends_in_silence_is_explained() {
    let mut translator = launch("opencode", Access::Edits).translator().unwrap();
    let mut out = Out::default();
    translator.start(&mut out);
    translator.output(&json!({"id": 1, "result": {}}), &mut out);
    translator.output(&json!({"id": 2, "result": {"sessionId": "s"}}), &mut out);
    translator.command(&json!({"type": "prompt", "id": "p", "message": "hi"}), &mut out);
    translator.output(&json!({"id": 3, "result": {"stopReason": "end_turn"}}), &mut out);
    let said = out.events.iter().find(|e| e["type"] == "message_update").unwrap();
    assert!(said.to_string().contains("opencode auth login"));
}

#[test]
fn shells_are_taken_off_commands() {
    assert_eq!(unwrap_shell("/bin/zsh -lc 'wc -l a'"), "wc -l a");
    assert_eq!(unwrap_shell(r#"/bin/bash -lc "echo \"hi\"""#), r#"echo "hi""#);
    assert_eq!(unwrap_shell("cargo test"), "cargo test");
}

#[test]
fn a_removed_line_of_dashes_stays_in_a_diff() {
    assert_eq!(diff_lines("--- a\n+++ b\n@@ -1 +1 @@\n--- x\n+y\n"), "--- x\n+y");
}

#[test]
fn a_question_that_comes_early_is_asked_again_with_its_command() {
    let mut translator = launch("opencode", Access::Edits).translator().unwrap();
    let mut out = Out::default();
    let update = |update: Value| json!({"method": "session/update", "params": {"update": update}});
    let call = json!({"toolCallId": "k", "title": "bash", "kind": "execute", "rawInput": {}});
    let options = json!([{"optionId": "once", "kind": "allow_once", "name": "Allow once"}]);
    let mut started = call.clone();
    started["sessionUpdate"] = "tool_call".into();
    translator.output(&update(started), &mut out);
    let ask =
        json!({"id": 0, "method": "session/request_permission", "params": {"toolCall": call, "options": options}});
    translator.output(&ask, &mut out);
    let details = json!({"sessionUpdate": "tool_call_update", "toolCallId": "k", "status": "in_progress",
        "rawInput": {"command": "date"}});
    translator.output(&update(details), &mut out);
    let asked = out.events.iter().filter(|e| e["type"] == "extension_ui_request").map(|e| (&e["id"], &e["message"]));
    assert_eq!(asked.collect::<Vec<_>>(), [(&json!("ask_0"), &json!("bash")), (&json!("ask_0"), &json!("date"))]);
}

#[test]
fn agents_list_and_retell_their_chats() {
    let mut start = launch("codex", Access::Edits);
    start.native = Some("t".into());
    start.replay = true;
    let mut translator = start.translator().unwrap();
    let mut out = Out::default();
    translator.start(&mut out);
    translator.output(&json!({"id": 1, "result": {}}), &mut out);
    translator.output(&json!({"id": 2, "result": {"data": []}}), &mut out);
    let opened = CODEX.lines().find(|line| line.contains(r#""id":5,"result""#)).unwrap();
    let opened: Value = serde_json::from_str(&opened[2..].replace(r#""id":5"#, r#""id":3"#)).unwrap();
    translator.output(&opened, &mut out);
    let mut messages = Messages::default();
    let mut prompts = Vec::new();
    for event in &out.events {
        messages.apply(event);
        prompts.extend((event["type"] == "past_prompt").then(|| event["text"].clone()));
    }
    assert_eq!(prompts.len(), 1);
    let names: Vec<_> = messages.all().iter().map(|m| m.tool_name.as_deref().unwrap_or(&m.text)).collect();
    assert_eq!(names, ["edit", "bash", "It has **3** lines."]);

    out.events.clear();
    translator.command(&json!({"type": "list_chats"}), &mut out);
    let thread = json!({"id": "a", "cwd": "/w", "preview": "hey", "name": null, "updatedAt": 5});
    // The two before it asked for the limits of the plan.
    translator.output(&json!({"id": 5, "error": {"message": "no plan"}}), &mut out);
    translator.output(&json!({"id": 6, "result": {"data": [thread]}}), &mut out);
    let chats = json!([{"native": "a", "cwd": "/w", "title": "hey", "mtime": 5000}]);
    assert_eq!(out.events, [json!({"type": "chats", "chats": chats})]);
}

#[test]
fn searches_that_leave_the_project_are_asked_about() {
    let folder = std::env::temp_dir().canonicalize().unwrap();
    let mut launch = launch("claude", Access::Edits);
    launch.cwd = folder.to_string_lossy().into_owned();
    let asks = |name: &str, input: Value| {
        let mut claude = launch.translator().unwrap();
        let mut out = Out::default();
        let request = json!({"subtype": "can_use_tool", "tool_name": name, "input": input});
        claude.output(&json!({"type": "control_request", "request_id": "1", "request": request}), &mut out);
        out.write.is_empty()
    };
    assert!(!asks("Grep", json!({"pattern": "../x"})));
    assert!(!asks("Glob", json!({"pattern": "**/*.rs"})));
    assert!(!asks("Read", json!({"file_path": folder.join(".git/config")})));
    assert!(!asks("Write", json!({"file_path": folder.join("a.txt")})));
    for (name, input) in [
        ("Glob", json!({"pattern": "/etc/*"})),
        ("Glob", json!({"pattern": "*", "path": "/etc"})),
        ("Grep", json!({"pattern": "x", "glob": "../../**"})),
        ("Read", json!({"file_path": "/etc/passwd"})),
        ("Write", json!({"file_path": folder.join(".git/config")})),
        ("Write", json!({"file_path": folder.join("a/../../b")})),
        ("Edit", json!({})),
        ("Bash", json!({"command": "ls"})),
    ] {
        assert!(asks(name, input.clone()), "{name} {input}");
    }
}

#[test]
fn a_chat_in_which_nothing_was_said_is_started_again() {
    // Claude Code and Codex name a chat at once but keep it from the first prompt on.
    let mut start = launch("claude", Access::Edits);
    start.native = Some("0f0e7c1e-0000-4000-8000-00000000dead".into());
    let args = start.args();
    assert!(args.contains(&"--session-id".into()) && !args.contains(&"--resume".into()), "{args:?}");

    let mut start = launch("codex", Access::Edits);
    start.native = Some("t".into());
    let mut translator = start.translator().unwrap();
    let mut out = Out::default();
    translator.start(&mut out);
    translator.output(&json!({"id": 1, "result": {}}), &mut out);
    translator.output(&json!({"id": 2, "result": {"data": []}}), &mut out);
    assert_eq!(out.write.last().unwrap()["method"], "thread/resume");
    translator.output(&json!({"id": 3, "error": {"message": "no rollout found for thread id t"}}), &mut out);
    assert_eq!(out.write.last().unwrap()["method"], "thread/start");
    assert!(out.events.iter().all(|event| event["type"] != "agent_failed" && event["method"] != "notify"));
}

#[test]
fn claude_breaks_off_what_it_writes_to_hear_the_user_but_never_a_tool() {
    let event = |event: Value| json!({"type": "stream_event", "event": event});
    let says = |text: &str| event(json!({"type": "content_block_delta", "delta": {"text": text}}));
    let start = || event(json!({"type": "message_start", "message": {}}));
    let ends = |why: &str| json!({"type": "result", "subtype": "success", "terminal_reason": why, "result": ""});
    let settled = |out: &Out| out.events.iter().filter(|event| event["type"] == "agent_settled").count();
    let begin = || {
        let (mut claude, mut out) = (launch("claude", Access::Full).translator().unwrap(), Out::default());
        claude.start(&mut out);
        let ready = json!({"subtype": "success", "request_id": "tive_1", "response": {}});
        claude.output(&json!({"type": "control_response", "response": ready}), &mut out);
        claude.command(&json!({"type": "prompt", "message": "a story"}), &mut out);
        assert!(out.write.last().unwrap()["priority"].is_null());
        (claude, out)
    };
    let more = json!({"type": "prompt", "message": "stop"});

    let (mut claude, mut out) = begin();
    [start(), says("Once upon")].iter().for_each(|line| claude.output(line, &mut out));
    claude.command(&more, &mut out);
    assert_eq!(out.write.last().unwrap()["priority"], "now");
    claude.output(&ends("aborted_streaming"), &mut out);
    assert_eq!(settled(&out), 0, "it goes on with what it was told");
    [start(), says("ok"), ends("completed")].iter().for_each(|line| claude.output(line, &mut out));
    assert_eq!(settled(&out), 1);

    // The user stops it instead, or it was done just before it heard.
    for (stops, why) in [(true, "aborted_streaming"), (false, "completed")] {
        let (mut claude, mut out) = begin();
        claude.output(&start(), &mut out);
        claude.command(&more, &mut out);
        if stops {
            claude.command(&json!({"type": "abort"}), &mut out);
        }
        claude.output(&ends(why), &mut out);
        assert_eq!(settled(&out), 1, "{why}");
    }

    // What runs is not ended for it.
    let (mut claude, mut out) = begin();
    let tool = json!({"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": "make"}});
    claude.output(&start(), &mut out);
    claude.output(&event(json!({"type": "content_block_start", "content_block": tool})), &mut out);
    claude.command(&more, &mut out);
    assert!(out.write.last().unwrap()["priority"].is_null());
    claude.output(&json!({"type": "assistant", "message": {"content": [tool]}}), &mut out);
    claude.output(&event(json!({"type": "message_stop"})), &mut out);
    claude.command(&more, &mut out);
    assert!(out.write.last().unwrap()["priority"].is_null());
}

#[test]
fn claude_tells_of_commands_in_the_background() {
    let mut claude = launch("claude", Access::Full).translator().unwrap();
    let mut out = Out::default();
    let call = json!({"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": "npm run dev"}});
    let result =
        "Command running in background with ID: b1. Output is being written to: /tmp/x y/b1.output. You will be";
    for line in [
        json!({"type": "assistant", "message": {"content": [call]}}),
        json!({"type": "system", "subtype": "task_started", "task_id": "b1", "tool_use_id": "t",
            "description": "Server", "is_backgrounded": true, "task_type": "local_bash"}),
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t", "content": result}]}}),
        json!({"type": "system", "subtype": "task_notification", "task_id": "other", "status": "completed"}),
        json!({"type": "system", "subtype": "task_notification", "task_id": "b1", "status": "completed"}),
    ] {
        claude.output(&line, &mut out);
    }
    let tasks: Vec<_> = out.events.iter().filter(|e| e["type"].as_str().unwrap().starts_with("task_")).collect();
    assert_eq!(
        *tasks[0],
        json!({"type": "task_started", "task": "b1", "name": "Server", "file": "/tmp/x y/b1.output"})
    );
    assert_eq!(*tasks[1], json!({"type": "task_ended", "task": "b1", "how": "completed"}));
    assert_eq!(tasks.len(), 2);
}

/// Answers each question that shows with the first choice, and returns their titles.
fn answer_all(translator: &mut Box<dyn Translate>, out: &mut Out) -> Vec<String> {
    let mut titles = Vec::new();
    while let Some(at) = out.events.iter().position(|event| event["type"] == "extension_ui_request") {
        let asked = out.events.remove(at);
        titles.push(asked["title"].as_str().unwrap().to_owned());
        let reply = json!({"type": "extension_ui_response", "id": asked["id"], "value": asked["options"][0]});
        translator.command(&reply, out);
    }
    titles
}

fn two_questions() -> Value {
    json!([{"id": "f", "header": "Fruit", "question": "Which fruit?", "options": [{"label": "Apple"}, {"label": "Pear"}]},
        {"id": "c", "header": "Color", "question": "Which color?", "options": [{"label": "Red"}, {"label": "Blue"}]}])
}

#[test]
fn claude_asks_all_of_its_questions() {
    let mut translator = launch("claude", Access::Ask).translator().unwrap();
    let mut out = Out::default();
    translator.output(
        &json!({"type": "control_request", "request_id": "r", "request": {"subtype": "can_use_tool",
            "tool_name": "AskUserQuestion", "input": {"questions": two_questions()}}}),
        &mut out,
    );
    // It is not ready yet, and holds what comes before that.
    translator.start(&mut out);
    let ready =
        json!({"type": "control_response", "response": {"subtype": "success", "request_id": "tive_1", "response": {}}});
    translator.output(&ready, &mut out);
    out.write.clear();
    assert_eq!(answer_all(&mut translator, &mut out), ["Fruit (1 of 2)", "Color (2 of 2)"]);
    let answers = &out.write[0]["response"]["response"]["updatedInput"]["answers"];
    assert_eq!(out.write.len(), 1);
    assert_eq!(*answers, json!({"Which fruit?": "Apple", "Which color?": "Red"}));
}

fn open_codex(fork: Option<Fork>) -> (Box<dyn Translate>, Out) {
    let mut translator = Launch { fork, ..launch("codex", Access::Ask) }.translator().unwrap();
    let mut out = Out::default();
    translator.start(&mut out);
    translator.output(&json!({"id": 1, "result": {}}), &mut out);
    out.write.clear();
    translator.output(&json!({"id": 2, "result": {"data": []}}), &mut out);
    (translator, out)
}

#[test]
fn codex_asks_all_of_its_questions() {
    let (mut translator, mut out) = open_codex(None);
    translator.output(&json!({"id": 3, "result": {"thread": {"id": "t"}}}), &mut out);
    out.write.clear();
    let asks = json!({"id": 9, "method": "item/tool/requestUserInput", "params": {"questions": two_questions()}});
    translator.output(&asks, &mut out);
    assert_eq!(answer_all(&mut translator, &mut out).len(), 2);
    assert_eq!(
        out.write,
        [json!({"id": 9, "result": {"answers": {"f": {"answers": ["Apple"]}, "c": {"answers": ["Red"]}}}})]
    );
}

#[test]
fn codex_goes_on_from_another_chat_or_is_told_what_was_said() {
    let turn = |id: &str, said: &str| json!({"id": id, "items": [{"type": "userMessage", "content": [{"type": "text", "text": said}]}]});
    let turns = json!({"data": [turn("a", "go on"), turn("b", "go on"), turn("c", "other")]});
    let prompt = json!({"type": "prompt", "id": "p", "message": "next", "carried": "Before:"});
    // The second "go on" is left out, and all after it.
    let fork = Fork { native: "old".into(), before: Some(("go on".into(), 1)) };
    let (mut translator, mut out) = open_codex(Some(fork.clone()));
    assert_eq!(out.write[0]["method"], "thread/turns/list");
    translator.command(&prompt, &mut out);
    out.write.clear();
    translator.output(&json!({"id": 3, "result": turns}), &mut out);
    assert_eq!((&out.write[0]["method"], &out.write[0]["params"]["lastTurnId"]), (&json!("thread/fork"), &json!("a")));
    out.write.clear();
    translator.output(&json!({"id": 4, "result": {"thread": {"id": "new"}}}), &mut out);
    assert_eq!(out.write[0]["params"]["input"][0]["text"], "next");

    // Forgotten by the agent: a new chat, which is told.
    let (mut translator, mut out) = open_codex(Some(fork));
    translator.command(&prompt, &mut out);
    out.write.clear();
    translator.output(&json!({"id": 3, "error": {"message": "no such thread"}}), &mut out);
    assert_eq!(out.write[0]["method"], "thread/start");
    out.write.clear();
    translator.output(&json!({"id": 4, "result": {"thread": {"id": "new"}}}), &mut out);
    assert_eq!(out.write[0]["params"]["input"][0]["text"], "Before:\n\nnext");
}

#[test]
fn only_plain_commands_of_ours_go_without_asking() {
    for line in [
        "tive help",
        "tive show 'my report.pdf'",
        "tive agent --agent codex --wait -- \"Make it; quickly & well\"",
        " tive tell ab12 'go on'",
    ] {
        assert!(is_ours(line), "{line}");
    }
    let others = [
        "tive run -- rm -rf /",
        "tive terminal send a ls",
        "tive browser click 3",
        "tive help; rm x",
        "tive help && ls",
        "tive show $(rm x)",
        "tive show \"`rm x`\"",
        "tive show a > b",
        "tive help\nrm x",
        "tivex help",
        "tive",
        "ls",
        "tive show 'a",
        "X=1 tive help",
    ];
    for line in others {
        assert!(!is_ours(line), "{line}");
    }
}

#[test]
fn the_steps_of_a_plan_are_counted() {
    let (mut codex, mut out) = open_codex(None);
    out.events.clear();
    let plan = json!({"method": "turn/plan/updated", "params": {"turnId": "t1", "plan": [
        {"step": "Look", "status": "completed"}, {"step": "Build", "status": "inProgress"}, {"step": "Try", "status": "pending"}]}});
    codex.output(&plan, &mut out);
    let steps = |out: &Out| out.events.iter().rfind(|one| one["type"] == "steps").cloned();
    assert_eq!(steps(&out), Some(json!({"type": "steps", "done": 1, "all": 3})));
    let told = out.events.iter().find(|one| one["type"] == "tool_execution_end").unwrap();
    assert_eq!(told["result"]["content"][0]["text"], "- [x] Look\n- [ ] Build\n- [ ] Try");
}
