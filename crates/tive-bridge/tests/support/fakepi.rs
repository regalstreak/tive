//! A predictable stand-in for `pi --mode rpc`, for the bridge's tests. It speaks
//! the same JSON lines and writes real session files, so the bridge's reading of
//! them is tested too.
//!
//! Words in the prompt choose the reply:
//! `SLOW` streams for seven seconds, `TOOL` runs a tool, `ASK` opens a dialog and
//! waits for the answer, `CRASH` exits in the middle of the turn.

use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::io::{BufRead as _, Write as _};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use uuid::Uuid;

const BOOT: Duration = Duration::from_millis(150);
const WORD: Duration = Duration::from_millis(4);
const SLOW_WORD: Duration = Duration::from_millis(120);

struct FakePi {
    commands: Receiver<Value>,
    session: Session,
    model: Value,
    thinking: String,
    streaming: bool,
    aborted: bool,
    /// Prompts sent during a turn.
    queue: VecDeque<Value>,
    dialog: Option<String>,
    answer: Option<String>,
}

#[derive(Default)]
struct Session {
    id: String,
    /// Absent with `--no-session`.
    file: Option<PathBuf>,
    name: Option<String>,
    messages: Vec<Value>,
    last_entry: Option<String>,
}

/// What the extension that Tive gives to pi does.
fn asks_first() -> bool {
    std::env::args().any(|arg| arg == "--extension") && std::env::var_os("FAKE_ASKS_NOT").is_none()
}

fn main() {
    let (sender, commands) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match serde_json::from_str(&line) {
                Ok(command) => drop(sender.send(command)),
                Err(_) => out(json!({"type": "response", "command": "parse", "success": false, "error": "bad json"})),
            }
        }
        std::process::exit(0);
    });
    std::thread::spawn(|| {
        std::thread::sleep(BOOT);
        out(json!({"type": "extension_ui_request", "id": Uuid::new_v4().to_string(), "method": "setStatus",
            "statusKey": "fake", "statusText": "ready"}));
        if asks_first() {
            out(json!({"type": "extension_ui_request", "id": Uuid::new_v4().to_string(), "method": "setStatus",
                "statusKey": "tive-asks", "statusText": "on"}));
        }
    });

    let mut pi = FakePi {
        commands,
        session: Session::default(),
        model: models()[0].clone(),
        thinking: option("--thinking").unwrap_or_else(|| "medium".into()),
        streaming: false,
        aborted: false,
        queue: VecDeque::new(),
        dialog: None,
        answer: None,
    };
    if let Some(name) = option("--model") {
        pi.choose_model(name.split_once('/').map_or(&*name, |(_, id)| id));
    }
    pi.open_session();
    while let Ok(command) = pi.commands.recv() {
        pi.handle(command);
    }
}

fn option(name: &str) -> Option<String> {
    std::env::args().skip_while(|arg| arg != name).nth(1)
}

fn models() -> [Value; 3] {
    [("fake-fast", "Fake Fast", false), ("fake-smart", "Fake Smart", true), ("fable-hidden", "Fable Hidden", true)].map(
        |(id, name, reasoning)| {
            json!({"id": id, "name": name, "provider": "fakeprov", "reasoning": reasoning, "input": ["text", "image"]})
        },
    )
}

fn out(event: Value) {
    println!("{event}");
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn text_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn text_block(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

fn user_message(prompt: &Value) -> Value {
    let mut content = vec![text_block(text_of(prompt, "message"))];
    for image in prompt["images"].as_array().into_iter().flatten() {
        content.push(json!({"type": "image", "data": image["data"], "mimeType": image["mimeType"]}));
    }
    json!({"role": "user", "content": content})
}

fn update(event: Value) {
    out(json!({"type": "message_update", "assistantMessageEvent": event}));
}

impl Session {
    /// Appends an entry. `type` comes first, as in pi's files: the bridge only
    /// looks for it near the start of a line.
    fn write(&mut self, kind: &str, fields: Value) {
        let Some(path) = &self.file else { return };
        let id = Uuid::new_v4().simple().to_string()[..8].to_owned();
        let head = json!({"id": id, "parentId": self.last_entry, "timestamp": now()}).to_string();
        let fields = fields.to_string();
        let line = format!("{{\"type\":\"{kind}\",{},{}\n", &head[1..head.len() - 1], &fields[1..]);
        let mut file = OpenOptions::new().create(true).append(true).open(path).expect("session file opens");
        file.write_all(line.as_bytes()).expect("session file is writable");
        self.last_entry = Some(id);
    }
}

impl FakePi {
    fn open_session(&mut self) {
        let session = &mut self.session;
        session.id = option("--session-id").unwrap_or_else(|| Uuid::new_v4().to_string());
        if let Some(path) = option("--session") {
            let body = std::fs::read_to_string(&path).unwrap_or_default();
            session.file = Some(path.into());
            let mut model = None;
            for entry in body.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()) {
                match text_of(&entry, "type") {
                    "session" => session.id = text_of(&entry, "id").to_owned(),
                    "session_name" => session.name = Some(text_of(&entry, "name").to_owned()),
                    "model_change" => model = Some(text_of(&entry, "modelId").to_owned()),
                    "message" => session.messages.push(entry["message"].clone()),
                    _ => {}
                }
                session.last_entry = entry["id"].as_str().map(str::to_owned);
            }
            if let Some(model) = model {
                self.choose_model(&model);
            }
        } else if !std::env::args().any(|arg| arg == "--no-session") {
            let folder = option("--session-dir").or_else(|| std::env::var("PI_SESSIONS_DIR").ok());
            let folder = PathBuf::from(folder.expect("tests choose the sessions folder"));
            session.file = Some(folder.join(format!("{}_{}.jsonl", now().replace([':', '.'], "-"), session.id)));
        }
    }

    /// Like pi, only creates the file once there is something to put in it.
    fn write(&mut self, kind: &str, fields: Value) {
        if let Some(path) = self.session.file.as_ref().filter(|path| !path.exists()) {
            std::fs::create_dir_all(path.parent().expect("session file has a folder")).expect("sessions folder");
            let header = format!(
                "{{\"type\":\"session\",\"version\":3,\"id\":\"{}\",\"cwd\":{}}}\n",
                self.session.id,
                json!(std::env::current_dir().expect("working directory"))
            );
            std::fs::write(path, header).expect("session file is writable");
            self.session
                .write("model_change", json!({"provider": self.model["provider"], "modelId": self.model["id"]}));
        }
        self.session.write(kind, fields);
    }

    fn write_message(&mut self, message: &Value) {
        self.session.messages.push(message.clone());
        self.write("message", json!({"message": message}));
    }

    fn choose_model(&mut self, id: &str) -> bool {
        let found = models().into_iter().find(|model| model["id"] == id);
        found.map(|model| self.model = model).is_some()
    }

    /// Lets time pass while still answering commands, until `done` says so.
    fn wait(&mut self, limit: Option<Duration>, done: impl Fn(&Self) -> bool) {
        let deadline = limit.map(|limit| Instant::now() + limit);
        while !done(self) {
            let left = deadline.map_or(Duration::MAX, |deadline| deadline.saturating_duration_since(Instant::now()));
            match self.commands.recv_timeout(left.min(Duration::from_secs(3600))) {
                Ok(command) => self.handle(command),
                Err(RecvTimeoutError::Timeout) if deadline.is_some() => return,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => std::process::exit(0),
            }
        }
    }

    fn pause(&mut self, time: Duration) {
        self.wait(Some(time), |_| false);
    }

    fn levels(&self) -> &'static [&'static str] {
        if self.model["id"] == "fake-smart" { &["low", "high"] } else { &["off", "low", "medium", "high"] }
    }

    /// Like pi, for the nearest level that the model has.
    fn settle(&mut self) {
        if !self.levels().contains(&self.thinking.as_str()) {
            self.thinking = "high".into();
        }
    }

    fn handle(&mut self, command: Value) {
        let kind = text_of(&command, "type");
        let result = match kind {
            "get_state" => {
                Ok(json!({"model": self.model, "thinkingLevel": self.thinking, "isStreaming": self.streaming,
                "isCompacting": false, "sessionFile": self.session.file, "sessionId": self.session.id,
                "sessionName": self.session.name, "messageCount": self.session.messages.len(),
                "pendingMessageCount": self.queue.len()}))
            }
            "get_messages" => Ok(json!({"messages": self.session.messages})),
            "get_available_models" => Ok(json!({"models": models()})),
            "get_available_thinking_levels" => Ok(json!({"levels": self.levels()})),
            "get_commands" => Ok(json!({"commands":
                [{"name": "compact", "description": "Compact context", "source": "extension"}]})),
            "set_model" => {
                if self.choose_model(text_of(&command, "modelId")) {
                    self.settle();
                    self.write(
                        "model_change",
                        json!({"provider": self.model["provider"], "modelId": self.model["id"]}),
                    );
                    Ok(self.model.clone())
                } else {
                    Err(format!("Model not found: {}", text_of(&command, "modelId")))
                }
            }
            "set_thinking_level" => {
                self.thinking = text_of(&command, "level").to_owned();
                self.settle();
                Ok(Value::Null)
            }
            "set_session_name" => {
                self.session.name = Some(text_of(&command, "name").to_owned());
                self.write("session_name", json!({"name": command["name"]}));
                Ok(Value::Null)
            }
            "prompt" if self.streaming && command["streamingBehavior"].is_null() => {
                Err("Agent is streaming; specify streamingBehavior (steer or followUp)".into())
            }
            "prompt" => Ok(Value::Null),
            "abort" => {
                self.aborted = true;
                self.queue.clear();
                self.dialog = None;
                Ok(Value::Null)
            }
            "extension_ui_response" => {
                if self.dialog.as_deref() == Some(text_of(&command, "id")) {
                    self.dialog = None;
                    self.answer = Some(text_of(&command, "value").to_owned());
                }
                return;
            }
            _ => Err(format!("unknown command {kind}")),
        };
        let mut response = json!({"type": "response", "command": kind, "success": result.is_ok()});
        if !command["id"].is_null() {
            response["id"] = command["id"].clone();
        }
        let accepted = result.is_ok();
        match result {
            Ok(Value::Null) => {}
            Ok(data) => response["data"] = data,
            Err(error) => response["error"] = error.into(),
        }
        out(response);
        if kind == "prompt" && accepted {
            self.queue.push_back(command);
            if !self.streaming {
                self.run();
            }
        }
    }

    /// One agent run: a prompt and everything steered into it.
    fn run(&mut self) {
        self.streaming = true;
        self.aborted = false;
        out(json!({"type": "agent_start"}));
        while let Some(prompt) = self.queue.pop_front() {
            self.write_message(&user_message(&prompt));
            self.turn(&prompt);
            if self.aborted {
                self.queue.clear();
            }
        }
        out(json!({"type": "agent_end", "messages": [], "willRetry": false}));
        out(json!({"type": "agent_settled"}));
        self.streaming = false;
    }

    fn turn(&mut self, prompt: &Value) {
        let text = text_of(prompt, "message");
        let slow = text.contains("SLOW");
        let word = if slow { SLOW_WORD } else { WORD };
        out(json!({"type": "turn_start"}));
        // pi repeats the user's message on the stream.
        let user = user_message(prompt);
        out(json!({"type": "message_start", "message": user}));
        out(json!({"type": "message_end", "message": user}));

        if text.contains("ASK") {
            let id = Uuid::new_v4().to_string();
            out(json!({"type": "extension_ui_request", "id": id, "method": "select", "title": "Pick one",
                "options": ["alpha", "beta"]}));
            self.dialog = Some(id);
            self.wait(None, |pi| pi.dialog.is_none());
            if self.aborted {
                return;
            }
            let picked = format!("picked {}", self.answer.take().unwrap_or_default());
            out(
                json!({"type": "extension_ui_request", "id": Uuid::new_v4().to_string(), "method": "notify", "message": picked}),
            );
        }

        let reply = if slow {
            (1..=60).map(|n| format!("word{n}")).collect::<Vec<_>>().join(" ")
        } else {
            format!("Echo: {text}")
        };
        out(json!({"type": "message_start", "message": self.reply(vec![], "stop")}));
        let said = self.stream(&reply, word);
        if self.aborted {
            return self.finish(self.reply(vec![text_block(&said)], "aborted"));
        }
        if text.contains("CRASH") {
            std::process::exit(3);
        }
        if !text.contains("TOOL") {
            return self.finish(self.reply(vec![text_block(&said)], "stop"));
        }

        let call = format!("call_{}", Uuid::new_v4().simple());
        let args = json!({"command": "echo hi"});
        let tool = json!({"type": "toolCall", "id": call, "name": "bash", "arguments": args});
        update(json!({"type": "toolcall_start", "contentIndex": 1, "id": call, "toolName": "bash"}));
        update(json!({"type": "toolcall_end", "contentIndex": 1, "toolCall": tool}));
        self.finish(self.reply(vec![text_block(&said), tool], "toolUse"));
        let event = |kind: &str| json!({"type": kind, "toolCallId": call, "toolName": "bash", "args": args});
        out(event("tool_execution_start"));
        if asks_first() {
            let id = Uuid::new_v4().to_string();
            let wanted = json!({"tool": "bash", "isOfPi": true, "command": "echo hi"});
            out(json!({"type": "extension_ui_request", "id": id, "method": "select",
                "title": format!("tive-asks {wanted}"), "options": ["Allow once", "Don't allow"]}));
            self.dialog = Some(id);
            self.wait(None, |pi| pi.dialog.is_none());
            if self.aborted {
                return;
            }
            if self.answer.take().as_deref() != Some("Allow once") {
                let mut end = event("tool_execution_end");
                end["result"] = json!({"content": [text_block("The user said no to this.")]});
                end["isError"] = true.into();
                out(end);
                out(json!({"type": "message_start", "message": self.reply(vec![], "stop")}));
                let said = self.stream("It was refused.", word);
                return self.finish(self.reply(vec![text_block(&said)], "stop"));
            }
        }
        self.pause(word * 3);
        let mut partial = event("tool_execution_update");
        partial["partialResult"] = json!({"content": [text_block("h")]});
        out(partial);
        self.pause(word * 3);
        let mut end = event("tool_execution_end");
        end["result"] = json!({"content": [text_block("hi\n")], "details": {}});
        end["isError"] = false.into();
        out(end);
        self.write_message(&json!({"role": "toolResult", "toolCallId": call, "toolName": "bash",
            "content": [text_block("hi\n")], "isError": false}));
        out(json!({"type": "message_start", "message": self.reply(vec![], "stop")}));
        let said = self.stream("The tool said hi.", word);
        self.finish(self.reply(vec![text_block(&said)], "stop"));
    }

    fn reply(&self, content: Vec<Value>, stop: &str) -> Value {
        json!({"role": "assistant", "content": content, "provider": self.model["provider"], "model": self.model["id"],
            "stopReason": stop})
    }

    fn finish(&mut self, message: Value) {
        out(json!({"type": "message_end", "message": message}));
        self.write_message(&message);
        out(json!({"type": "turn_end", "message": message, "toolResults": []}));
    }

    /// Streams word by word and returns how far it got.
    fn stream(&mut self, text: &str, word: Duration) -> String {
        update(json!({"type": "text_start", "contentIndex": 0}));
        let mut said = String::new();
        for delta in text.split_inclusive(' ') {
            if self.aborted {
                break;
            }
            said.push_str(delta);
            update(json!({"type": "text_delta", "contentIndex": 0, "delta": delta}));
            self.pause(word);
        }
        update(json!({"type": "text_end", "contentIndex": 0, "content": said}));
        said
    }
}
