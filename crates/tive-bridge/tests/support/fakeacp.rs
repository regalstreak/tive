//! Stands in for an agent that speaks the Agent Client Protocol. Chats live in
//! memory only, so a new process has forgotten them.
//!
//! In a prompt, `ASK` runs a command after asking, `EDIT file` edits one after
//! asking, `HANG` never ends by itself, `SILENT` ends without a word and `DIE`
//! exits. `WRITE` writes `wrote.txt`.

use std::io::{BufRead as _, Write as _};

use serde_json::{Value, json};

fn send(value: Value) {
    println!("{value}");
    std::io::stdout().flush().unwrap();
}

fn update(update: Value) {
    send(json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update": update}}));
}

fn say(text: &str) {
    update(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}));
}

fn options(model: &str) -> Value {
    json!([{"id": "model", "category": "model", "type": "select", "currentValue": model,
        "options": [{"value": "small", "name": "Small"}, {"value": "large", "name": "Large"}]}])
}

fn main() {
    let mut model = "small".to_owned();
    let mut prompt = Value::Null;
    let mut asked = "";
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let (id, params) = (&message["id"], &message["params"]);
        let answer = |result: Value| send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
        let refuse = |why: &str| send(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -1, "message": why}}));
        match message["method"].as_str() {
            Some("initialize") => answer(json!({"protocolVersion": 1, "agentCapabilities": {"loadSession": true}})),
            Some("session/new") if std::env::var_os("FAKEACP_SIGNED_OUT").is_some() => {
                refuse("Authentication required")
            }
            Some("session/new") => answer(json!({"sessionId": "s1", "configOptions": options(&model)})),
            Some("session/load") => refuse("session not found"),
            Some("session/set_config_option") => {
                model = params["value"].as_str().unwrap().to_owned();
                answer(json!({"configOptions": options(&model)}));
            }
            Some("session/prompt") => {
                prompt = id.clone();
                let text = params["prompt"][0]["text"].as_str().unwrap_or_default().to_owned();
                let (kind, name, input) = match () {
                    () if text.contains("ASK") => ("execute", "bash", json!({"command": "date"})),
                    () if text.contains("EDIT") => {
                        // `EDIT a/file`, or else one in the project.
                        let file = text.split_once("EDIT ").map_or("a.txt", |(_, file)| file);
                        ("edit", "edit", json!({"filePath": file}))
                    }
                    () if text.contains("WRITE") => {
                        // After the bridge has looked at the folder.
                        std::thread::sleep(std::time::Duration::from_millis(400));
                        std::fs::write("wrote.txt", "by the agent\n").unwrap();
                        say("wrote it");
                        answer(json!({"stopReason": "end_turn"}));
                        continue;
                    }
                    () if text.contains("HANG") => {
                        say("Working on it");
                        continue;
                    }
                    () if text.contains("DIE") => {
                        eprintln!("fakeacp: out of luck");
                        std::process::exit(3);
                    }
                    () => {
                        if !text.contains("SILENT") {
                            say(&format!("{model}: "));
                            say(&text);
                        }
                        answer(json!({"stopReason": "end_turn"}));
                        continue;
                    }
                };
                asked = kind;
                update(json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "title": name, "kind": kind,
                    "status": "pending", "rawInput": input}));
                send(json!({"jsonrpc": "2.0", "id": 7, "method": "session/request_permission", "params": {
                    "sessionId": "s1", "toolCall": {"toolCallId": "t1", "title": name, "kind": kind, "rawInput": input},
                    "options": [{"optionId": "y", "name": "Allow once", "kind": "allow_once"},
                        {"optionId": "n", "name": "Reject", "kind": "reject_once"}]}}));
            }
            Some("session/cancel") => {
                send(json!({"jsonrpc": "2.0", "id": prompt, "result": {"stopReason": "cancelled"}}));
            }
            None if *id == 7 => {
                let allowed = message["result"]["outcome"]["optionId"] == "y";
                update(json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1",
                    "status": if allowed { "completed" } else { "failed" },
                    "content": [{"type": "content", "content": {"type": "text", "text": "ran"}}]}));
                say(if allowed { "allowed" } else { "refused" });
                say(&format!(" {asked}"));
                send(json!({"jsonrpc": "2.0", "id": prompt, "result": {"stopReason": "end_turn"}}));
            }
            _ => refuse("unknown method"),
        }
    }
}
