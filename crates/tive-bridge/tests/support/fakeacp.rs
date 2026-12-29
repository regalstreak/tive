//! Stands in for an agent that speaks the Agent Client Protocol. Chats live in
//! memory only, so a new process has forgotten them. One process can hold many.
//!
//! In a prompt, `ASK` runs a command after asking, `EDIT file` edits one after
//! asking, `HANG` never ends by itself, `SILENT` ends without a word and `DIE`
//! exits. `NAME` tells the agent's own name for the chat. `WRITE` writes `wrote.txt`.

use std::collections::HashMap;
use std::io::{BufRead as _, Write as _};

use serde_json::{Value, json};

fn send(value: Value) {
    println!("{value}");
    std::io::stdout().flush().unwrap();
}

fn update(chat: &str, update: Value) {
    send(json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": chat, "update": update}}));
}

fn say(chat: &str, text: &str) {
    update(chat, json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}));
}

fn options(model: &str) -> Value {
    json!([{"id": "model", "category": "model", "type": "select", "currentValue": model,
        "options": [{"value": "small", "name": "Small"}, {"value": "large", "name": "Large"}]}])
}

struct Chat {
    cwd: String,
    model: String,
    prompt: Value,
    asked: &'static str,
}

fn main() {
    // For whoever looks at what goes on without its agent.
    if std::env::args().any(|arg| arg == "serve") {
        println!("serving");
        return std::thread::sleep(std::time::Duration::from_secs(60));
    }
    if std::env::args().any(|arg| arg == "linger") {
        return std::thread::sleep(std::time::Duration::from_secs(3));
    }
    let mut chats: HashMap<String, Chat> = HashMap::new();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let (id, params) = (&message["id"], &message["params"]);
        let answer = |result: Value| send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
        let refuse = |why: &str| send(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -1, "message": why}}));
        // Our questions carry the name of the chat as their id.
        let name = params["sessionId"].as_str().or(id.as_str()).unwrap_or_default().to_owned();
        if message["method"] == "session/new" && std::env::var_os("FAKEACP_SIGNED_OUT").is_none() {
            let name = format!("s{}-{}", std::process::id(), chats.len());
            let cwd = params["cwd"].as_str().unwrap().to_owned();
            answer(json!({"sessionId": name, "configOptions": options("small")}));
            chats.insert(name, Chat { cwd, model: "small".into(), prompt: Value::Null, asked: "" });
            continue;
        }
        let Some(Chat { cwd, model, prompt, asked }) = chats.get_mut(&name) else {
            match message["method"].as_str() {
                Some("initialize") => answer(json!({"protocolVersion": 1, "agentCapabilities": {"loadSession": true}})),
                Some("session/new") => refuse("Authentication required"),
                _ => refuse("session not found"),
            }
            continue;
        };
        let say = |text: &str| say(&name, text);
        match message["method"].as_str() {
            Some("session/set_config_option") => {
                *model = params["value"].as_str().unwrap().to_owned();
                answer(json!({"configOptions": options(model)}));
            }
            Some("session/prompt") => {
                *prompt = id.clone();
                let text = params["prompt"][0]["text"].as_str().unwrap_or_default().to_owned();
                let (kind, tool, input) = match () {
                    () if text.contains("ASK") => ("execute", "bash", json!({"command": "date"})),
                    () if text.contains("EDIT") => {
                        // `EDIT a/file`, or else one in the project.
                        let file = text.split_once("EDIT ").map_or("a.txt", |(_, file)| file);
                        ("edit", "edit", json!({"filePath": file}))
                    }
                    () if text.contains("WRITE") => {
                        // After the bridge has looked at the folder. Git takes its time on Windows and on a busy computer.
                        let looks = if cfg!(windows) { 3000 } else { 1500 };
                        std::thread::sleep(std::time::Duration::from_millis(looks));
                        std::fs::write(format!("{cwd}/wrote.txt"), "by the agent\n").unwrap();
                        say("wrote it");
                        answer(json!({"stopReason": "end_turn"}));
                        continue;
                    }
                    () if text.contains("NAME") => {
                        say(&name);
                        answer(json!({"stopReason": "end_turn"}));
                        continue;
                    }
                    () if text.contains("HANG") => {
                        say("Working on it");
                        continue;
                    }
                    () if text.contains("DIE") => {
                        eprintln!("fakeacp: out of luck");
                        // It leaves something behind that holds its output open.
                        let mut left = std::process::Command::new(std::env::current_exe().unwrap());
                        left.arg("linger").stdin(std::process::Stdio::null()).spawn().unwrap();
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
                *asked = kind;
                update(
                    &name,
                    json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "title": tool, "kind": kind,
                    "status": "pending", "rawInput": input}),
                );
                send(json!({"jsonrpc": "2.0", "id": name, "method": "session/request_permission", "params": {
                    "sessionId": name, "toolCall": {"toolCallId": "t1", "title": tool, "kind": kind, "rawInput": input},
                    "options": [{"optionId": "y", "name": "Allow once", "kind": "allow_once"},
                        {"optionId": "n", "name": "Reject", "kind": "reject_once"}]}}));
            }
            Some("session/cancel") => {
                send(json!({"jsonrpc": "2.0", "id": prompt, "result": {"stopReason": "cancelled"}}));
            }
            None => {
                let allowed = message["result"]["outcome"]["optionId"] == "y";
                update(
                    &name,
                    json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1",
                    "status": if allowed { "completed" } else { "failed" },
                    "content": [{"type": "content", "content": {"type": "text", "text": "ran"}}]}),
                );
                say(if allowed { "allowed" } else { "refused" });
                say(&format!(" {asked}"));
                send(json!({"jsonrpc": "2.0", "id": prompt, "result": {"stopReason": "end_turn"}}));
            }
            _ => refuse("unknown method"),
        }
    }
}
