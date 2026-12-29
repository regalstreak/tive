//! `claude -p` with JSON both ways, which is how its own SDK drives it.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    Access, Asked, Fork, Launch, Out, Tool, Translate, explain, images, is_ours, keeps_its_state, limit, milliseconds,
    pictures, told, tool_args,
};
use crate::transcript::string;

const ONCE: &str = "Allow once";
const ALWAYS: &str = "Always allow";
const DENY: &str = "Don't allow";

#[derive(Serialize, Deserialize)]
struct Ask {
    input: Value,
    /// Rules that would keep it from asking again.
    suggestions: Value,
    /// Set for questions to the user rather than a permission.
    asked: Option<Asked>,
}

#[derive(Serialize, Deserialize)]
pub struct Claude {
    #[serde(skip)]
    launch: Launch,
    ready: bool,
    held: Vec<Value>,
    calls: u64,
    active: bool,
    model: Option<String>,
    models: Vec<Value>,
    tools: HashMap<String, Tool>,
    asks: HashMap<String, Ask>,
    /// Commands waiting for their control response.
    waiting: HashMap<String, Value>,
    /// Commands in the background, by the tool that started them: name and task.
    background: HashMap<String, (String, String)>,
    /// This message's text already came in pieces.
    streamed: bool,
    /// It took on the memory of the chat that this one goes on from.
    #[serde(default)]
    knows: bool,
    /// It writes or thinks, and no tool is part of that yet.
    #[serde(default)]
    writes: bool,
    /// It was told something that has it break off what it writes, and goes on with that.
    #[serde(default)]
    breaks_off: bool,
}

impl Claude {
    pub fn new(launch: Launch) -> Self {
        Self {
            model: launch.model.clone(),
            knows: launch.claude_fork().is_some(),
            launch,
            ready: false,
            held: Vec::new(),
            calls: 0,
            active: false,
            models: Vec::new(),
            tools: HashMap::new(),
            asks: HashMap::new(),
            waiting: HashMap::new(),
            background: HashMap::new(),
            streamed: false,
            writes: false,
            breaks_off: false,
        }
    }

    fn control(&mut self, request: Value, command: Value, out: &mut Out) {
        self.calls += 1;
        let id = format!("tive_{}", self.calls);
        self.waiting.insert(id.clone(), command);
        out.write.push(json!({"type": "control_request", "request_id": id, "request": request}));
    }

    fn native(&self) -> &str {
        self.launch.native.as_deref().unwrap_or(&self.launch.sid)
    }

    fn model_value(&self) -> Value {
        let id = self.model.as_deref().unwrap_or("default");
        let known = self.models.iter().find(|m| string(m, "value") == Some(id));
        json!({"id": id, "name": known.map(|m| &m["displayName"]), "provider": self.launch.kind.id})
    }

    fn initialized(&mut self, response: &Value, out: &mut Out) {
        self.models = response["models"].as_array().cloned().unwrap_or_default();
        let provider = self.launch.kind.id;
        let models =
            self.models.iter().map(|m| json!({"id": m["value"], "name": m["displayName"], "provider": provider}));
        let mut models: Vec<_> = models.collect();
        if models.is_empty() {
            let names = [("default", "Default"), ("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")];
            models = names.map(|(id, name)| json!({"id": id, "name": name, "provider": provider})).to_vec();
        }
        out.catalog("get_available_models", "models", models);
        let levels = ["low", "medium", "high", "xhigh", "max"].map(Value::from).to_vec();
        out.catalog("get_available_thinking_levels", "levels", levels);
        out.catalog("get_commands", "commands", response["commands"].as_array().cloned().unwrap_or_default());
        self.ready = true;
        if self.launch.was_answered && !self.knows && !is_stored(self.native()) {
            out.forgot(&self.launch);
        }
        if self.launch.replay {
            self.retell(out);
        }
        for command in std::mem::take(&mut self.held) {
            self.command(&command, out);
        }
        self.ask_limits(out);
    }

    fn ask_limits(&mut self, out: &mut Out) {
        self.control(json!({"subtype": "get_usage"}), json!({"type": "limits"}), out);
    }

    /// Those of a plan. With a key there are none.
    fn limits(said: &Value) -> Vec<Value> {
        let all = said["rate_limits"]["limits"].as_array().into_iter().flatten();
        let all = all.filter_map(|one| {
            let used = one["percent_precise"].as_f64().or(one["percent"].as_f64())? / 100.;
            let of = string(&one["scope"]["model"], "display_name");
            // Of a model that is not used, it is only noise.
            if of.is_some() && used == 0. {
                return None;
            }
            let name = if one["group"] == "weekly" { "Week" } else { "5 hours" };
            let name = of.map_or_else(|| name.to_owned(), |of| format!("{name}, {of}"));
            Some(limit(name, used, string(one, "resets_at").and_then(milliseconds)))
        });
        all.collect()
    }

    /// Resuming does not say what was said, but the file has it, in the same
    /// shapes as the live output.
    fn retell(&mut self, out: &mut Out) {
        let Some(path) = stored_files().find(|path| path.file_stem().is_some_and(|stem| stem == self.native())) else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(path) else { return };
        for line in text.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()) {
            if line["isSidechain"] == true || line["isMeta"] == true {
                continue;
            }
            match string(&line, "type") {
                Some("assistant") => {
                    self.streamed = false;
                    self.assistant(&line["message"], out);
                }
                Some("user") => {
                    line_results(self, &line, out);
                    if let Some(prompt) = typed(&line) {
                        out.end_message();
                        out.event(json!({"type": "past_prompt", "text": prompt}));
                    }
                }
                _ => {}
            }
        }
        out.end_message();
    }

    fn assistant(&mut self, message: &Value, out: &mut Out) {
        for part in message["content"].as_array().into_iter().flatten() {
            match string(part, "type") {
                Some("tool_use") => {
                    let Some(id) = string(part, "id") else { continue };
                    let input = &part["input"];
                    let theirs = string(part, "name").unwrap_or("tool");
                    let name = match theirs {
                        "Bash" => "bash",
                        "Read" => "read",
                        "Edit" | "MultiEdit" | "NotebookEdit" => "edit",
                        "Write" => "write",
                        "Grep" => "grep",
                        "Glob" => "find",
                        "Task" | "Agent" => "agent",
                        "AskUserQuestion" => continue,
                        other => other,
                    };
                    let mut args = tool_args(input);
                    if args.get("command").is_none()
                        && let Some(what) =
                            ["pattern", "query", "url", "description", "skill"].iter().find_map(|k| string(input, k))
                    {
                        args["command"] = what.into();
                    }
                    let tool = Tool { id: id.into(), name: name.into(), args, ..Tool::default() };
                    out.start_tool(&tool);
                    self.tools.insert(id.to_owned(), tool);
                }
                // Without partial messages, or from a command that answers by
                // itself, the text comes only here.
                Some("text") if !self.streamed => {
                    out.say(string(part, "text").unwrap_or_default());
                    out.end_message();
                }
                _ => {}
            }
        }
    }

    fn tool_results(&mut self, line: &Value, out: &mut Out) {
        for part in line["message"]["content"].as_array().into_iter().flatten() {
            let Some(mut tool) = string(part, "tool_use_id").and_then(|id| self.tools.remove(id)) else { continue };
            tool.result = match &part["content"] {
                Value::String(text) => text.clone(),
                Value::Array(parts) => parts.iter().filter_map(|p| string(p, "text")).collect::<Vec<_>>().join("\n"),
                _ => String::new(),
            };
            tool.pictures = pictures(part["content"].as_array().into_iter().flatten());
            let hunks = line["tool_use_result"]["structuredPatch"].as_array().into_iter().flatten();
            let lines = hunks.flat_map(|hunk| hunk["lines"].as_array()).flatten().filter_map(Value::as_str);
            tool.diff = lines.collect::<Vec<_>>().join("\n");
            // It only says there where the output goes.
            const OUTPUT: &str = "Output is being written to: ";
            if let Some((task, name)) = self.background.get(&tool.id)
                && let Some((_, rest)) = tool.result.split_once(OUTPUT)
                && let Some((file, _)) = rest.split_once(".output")
            {
                let file = format!("{file}.output");
                out.event(json!({"type": "task_started", "task": task, "name": name, "file": file}));
            }
            out.end_tool(&tool, part["is_error"] == true);
        }
    }

    fn permission(&mut self, id: &str, request: &Value, out: &mut Out) {
        let input = request["input"].clone();
        let name = string(request, "tool_name").unwrap_or("tool");
        if name == "AskUserQuestion" {
            let asked = Asked::new(&input["questions"]);
            asked.show(id, out);
            let ask = Ask { asked: Some(asked), input: input.clone(), suggestions: Value::Null };
            self.asks.insert(id.to_owned(), ask);
            return;
        }
        let is_read = matches!(name, "Read" | "Grep" | "Glob");
        let is_edit = is_read || matches!(name, "Edit" | "Write" | "MultiEdit" | "NotebookEdit");
        let known = ["file_path", "notebook_path", "path"].iter().find_map(|key| string(&input, key));
        // Searches are in the project unless they say otherwise, also by a pattern.
        let pattern = string(&input, if name == "Glob" { "pattern" } else { "glob" }).filter(|_| is_read);
        let astray = pattern.is_some_and(|pattern| pattern.starts_with(['/', '~']) || pattern.contains(".."));
        let files: Vec<_> = known.or((matches!(name, "Grep" | "Glob")).then_some(".")).into_iter().collect();
        let files = if is_edit && !astray { &files[..] } else { &[] };
        let is_ours = name == "Bash" && string(&input, "command").is_some_and(is_ours);
        if is_ours || self.launch.allows(is_read, files) {
            return self.decide(id, json!({"behavior": "allow", "updatedInput": input}), out);
        }
        let args = tool_args(&input);
        let message = string(&args, "command").or_else(|| string(&args, "path"));
        let message = message.or_else(|| string(request, "description")).unwrap_or(name);
        let title = match name {
            "Bash" => "Run this command?".to_owned(),
            "ExitPlanMode" => "Start on this plan?".to_owned(),
            _ if is_read => "Read this?".to_owned(),
            _ if is_edit => "Change this file?".to_owned(),
            _ => format!("Use {name}?"),
        };
        let message = if name == "ExitPlanMode" { string(&input, "plan").unwrap_or(message) } else { message };
        let suggestions = request["permission_suggestions"].clone();
        // "Always" would be about all files, not this one.
        let is_odd = is_edit && self.launch.access == Access::Edits;
        let can_remember = !is_odd && suggestions.as_array().is_some_and(|list| !list.is_empty());
        let options: &[&str] = if can_remember { &[ONCE, ALWAYS, DENY] } else { &[ONCE, DENY] };
        out.ask(id, &title, message, options);
        self.asks.insert(id.to_owned(), Ask { input, suggestions, asked: None });
    }

    fn decide(&self, id: &str, decision: Value, out: &mut Out) {
        let response = json!({"subtype": "success", "request_id": id, "response": decision});
        out.write.push(json!({"type": "control_response", "response": response}));
    }

    fn answer(&mut self, command: &Value, out: &mut Out) {
        let Some(id) = string(command, "id").map(Asked::id) else { return };
        let Some(mut ask) = self.asks.remove(id) else { return };
        let value = string(command, "value").unwrap_or_default();
        if let Some(asked) = ask.asked.as_mut().filter(|_| !value.is_empty()) {
            asked.answers.push(value.to_owned());
            if !asked.is_answered() {
                asked.show(id, out);
                self.asks.insert(id.to_owned(), ask);
                return;
            }
        }
        let deny = json!({"behavior": "deny", "message": "The user said no to this."});
        let decision = match ask.asked {
            Some(_) if value.is_empty() => deny,
            Some(asked) => {
                let mut input = ask.input;
                input["answers"] =
                    asked.pairs("question").map(|(question, answer)| (question, json!(answer))).collect();
                json!({"behavior": "allow", "updatedInput": input})
            }
            None if value == ONCE => json!({"behavior": "allow", "updatedInput": ask.input}),
            None if value == ALWAYS => {
                json!({"behavior": "allow", "updatedInput": ask.input, "updatedPermissions": ask.suggestions})
            }
            None => deny,
        };
        self.decide(id, decision, out);
    }

    fn result(&mut self, line: &Value, out: &mut Out) {
        let usage = line["modelUsage"].as_object().into_iter().flat_map(|models| models.values());
        let size = usage.filter_map(|model| model["contextWindow"].as_u64()).max();
        out.usage(None, size, line["total_cost_usd"].as_f64());
        self.writes = false;
        let interrupted = string(line, "terminal_reason").is_some_and(|why| why.starts_with("aborted"));
        // It is not done, but on its way to what it was told meanwhile.
        if std::mem::take(&mut self.breaks_off) && interrupted {
            return out.end_message();
        }
        if line["is_error"] == true && !interrupted {
            let errors = line["errors"].as_array().into_iter().flatten().filter_map(Value::as_str);
            let error = string(line, "result").map(str::to_owned).filter(|text| !text.is_empty());
            let error = error.unwrap_or_else(|| errors.collect::<Vec<_>>().join("\n"));
            if !out.spoke && !error.is_empty() {
                out.say(&explain(self.launch.kind, &error));
            }
        } else if !out.spoke
            && let Some(text) = string(line, "result")
        {
            out.say(text);
        }
        for tool in std::mem::take(&mut self.tools).into_values() {
            out.end_tool(&tool, true);
        }
        self.active = false;
        out.settle();
        self.ask_limits(out);
    }
}

fn line_results(claude: &mut Claude, line: &Value, out: &mut Out) {
    let mut line = line.clone();
    // The file spells this differently.
    if let Some(result) = line.get("toolUseResult").cloned() {
        line["tool_use_result"] = result;
    }
    claude.tool_results(&line, out);
}

/// What the user typed, if this line of a chat's file is that.
fn typed(line: &Value) -> Option<String> {
    let text = match &line["message"]["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| string(p, "text")).collect::<Vec<_>>().join("\n"),
        _ => return None,
    };
    let text = tive_proto::typed(&text).trim();
    // Slash commands and their output are wrapped in tags.
    (!text.is_empty() && !text.starts_with('<')).then(|| text.to_owned())
}

fn projects() -> impl Iterator<Item = std::fs::DirEntry> {
    let home = std::env::home_dir().unwrap_or_default();
    let config = std::env::var_os("CLAUDE_CONFIG_DIR").map_or_else(|| home.join(".claude"), PathBuf::from);
    std::fs::read_dir(config.join("projects")).into_iter().flatten().flatten()
}

/// The last answer to keep of a chat that another goes on from, or nothing in
/// it if all is kept. Nothing at all if it cannot be cut there.
pub fn cut(fork: &Fork) -> Option<Option<String>> {
    let path = stored_files().find(|path| path.file_stem().is_some_and(|stem| *stem == *fork.native))?;
    if fork.before.is_none() {
        return Some(None);
    }
    let (mut prompts, mut last) = (Vec::new(), None);
    for line in BufReader::new(std::fs::File::open(path).ok()?).lines().map_while(Result::ok) {
        let Ok(line) = serde_json::from_str::<Value>(&line) else { continue };
        if line["isSidechain"] == true || line["isMeta"] == true {
            continue;
        }
        match string(&line, "type") {
            Some("assistant") => last = string(&line, "uuid").map(str::to_owned),
            Some("user") => prompts.extend(typed(&line).map(|prompt| (prompt, last.clone()))),
            _ => {}
        }
    }
    let at = fork.find(prompts.iter().map(|(prompt, _)| &**prompt))?;
    prompts[at].1.clone().map(Some)
}

pub fn is_stored(chat: &str) -> bool {
    projects().any(|folder| folder.path().join(format!("{chat}.jsonl")).is_file())
}

fn stored_files() -> impl Iterator<Item = PathBuf> {
    let files = projects().flat_map(|folder| std::fs::read_dir(folder.path())).flatten().flatten();
    files.map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|e| e == "jsonl"))
}

fn stored_chats() -> Vec<Value> {
    let chat = |path: PathBuf| {
        let changed = path.metadata().ok()?.modified().ok()?;
        let mtime = changed.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
        // The first prompt is near the top; the rest can be long.
        let lines = BufReader::new(std::fs::File::open(&path).ok()?).lines().take(60).map_while(Result::ok);
        let first = lines.filter_map(|line| serde_json::from_str::<Value>(&line).ok()).find_map(|line| {
            let is_prompt = line["type"] == "user" && line["isMeta"] != true && line["isSidechain"] != true;
            Some((line["cwd"].clone(), typed(&line).filter(|_| is_prompt)?))
        });
        let (cwd, title) = first?;
        Some(json!({"native": path.file_stem()?.to_string_lossy(), "cwd": cwd, "title": title, "mtime": mtime}))
    };
    stored_files().filter_map(chat).collect()
}

impl Translate for Claude {
    keeps_its_state!();

    fn start(&mut self, out: &mut Out) {
        self.control(json!({"subtype": "initialize", "hooks": null}), json!({"type": "initialize"}), out);
    }

    fn command(&mut self, command: &Value, out: &mut Out) {
        let kind = string(command, "type").unwrap_or_default();
        if !self.ready {
            return self.held.push(command.clone());
        }
        match kind {
            "set_access" => {
                self.launch.access = string(command, "access").and_then(Access::parse).unwrap_or_default();
            }
            "get_state" => {
                let state = json!({"native": self.native(), "model": self.model_value(),
                    "thinkingLevel": self.launch.thinking});
                out.respond(command, state);
            }
            "prompt" => {
                out.respond(command, Value::Null);
                if !std::mem::replace(&mut self.active, true) {
                    out.start_turn();
                }
                let mut content: Vec<_> = images(command)
                    .map(|image| {
                        let source = json!({"type": "base64", "media_type": image["mimeType"], "data": image["data"]});
                        json!({"type": "image", "source": source})
                    })
                    .collect();
                content.push(json!({"type": "text", "text": told(command, self.knows)}));
                let mut line = json!({"type": "user", "message": {"role": "user", "content": content},
                    "parent_tool_use_id": null, "session_id": self.native()});
                // Otherwise it hears of it once it has written all it wanted to. A tool at
                // work would be ended by this, and it hears of it after that anyway.
                if self.writes && self.tools.is_empty() {
                    line["priority"] = "now".into();
                    self.breaks_off = true;
                }
                out.write.push(line);
            }
            "abort" => {
                self.breaks_off = false;
                self.asks.clear();
                self.control(json!({"subtype": "interrupt"}), command.clone(), out);
            }
            "set_model" => {
                let model = string(command, "modelId").unwrap_or("default").to_owned();
                self.control(json!({"subtype": "set_model", "model": model}), command.clone(), out);
                self.model = Some(model);
            }
            "compact" => {
                out.respond(command, Value::Null);
                self.active = true;
                out.event(json!({"type": "compaction_start"}));
                let text = format!("/compact {}", string(command, "customInstructions").unwrap_or_default());
                let content = json!([{"type": "text", "text": text.trim()}]);
                out.write.push(json!({"type": "user", "message": {"role": "user", "content": content},
                    "parent_tool_use_id": null, "session_id": self.native()}));
            }
            "stop_task" => {
                let request = json!({"subtype": "stop_task", "task_id": command["task"]});
                self.control(request, command.clone(), out);
            }
            "list_chats" => out.event(json!({"type": "chats", "chats": stored_chats()})),
            "extension_ui_response" => self.answer(command, out),
            _ => out.respond(command, Value::Null),
        }
    }

    fn output(&mut self, line: &Value, out: &mut Out) {
        // What agents started by this one say is theirs, not part of the chat.
        let nested = line["parent_tool_use_id"].is_string();
        match string(line, "type").unwrap_or_default() {
            "control_response" => {
                let response = &line["response"];
                let Some(command) = string(response, "request_id").and_then(|id| self.waiting.remove(id)) else {
                    return;
                };
                let failed = response["subtype"] == "error";
                let error = string(response, "error").unwrap_or("unknown error");
                match string(&command, "type").unwrap_or_default() {
                    "initialize" if failed => out.fail(explain(self.launch.kind, error)),
                    "initialize" => self.initialized(&response["response"], out),
                    "abort" => {}
                    "limits" if failed => {}
                    "limits" => out.limits(
                        Self::limits(&response["response"]),
                        string(&response["response"], "subscription_type"),
                    ),
                    _ if failed => out.refuse(&command, error),
                    "set_model" => out.respond(&command, self.model_value()),
                    _ => out.respond(&command, Value::Null),
                }
            }
            "control_request" => {
                let Some(id) = string(line, "request_id") else { return };
                if line["request"]["subtype"] == "can_use_tool" {
                    self.permission(id, &line["request"], out);
                } else {
                    let response = json!({"subtype": "error", "request_id": id, "error": "not supported"});
                    out.write.push(json!({"type": "control_response", "response": response}));
                }
            }
            "control_cancel_request" => {
                let Some(id) = string(line, "request_id") else { return };
                self.asks.remove(id);
                out.event(json!({"type": "dialog_closed", "id": id}));
            }
            "system" => match string(line, "subtype") {
                Some("init") if self.model.is_none() => {
                    self.model = string(line, "model").map(str::to_owned);
                    out.event(json!({"type": "state_changed", "data": {"model": self.model_value()}}));
                }
                Some("task_started") if line["is_backgrounded"] == true && line["task_type"] == "local_bash" => {
                    if let (Some(tool), Some(task)) = (string(line, "tool_use_id"), string(line, "task_id")) {
                        let name = string(line, "description").unwrap_or("Background task");
                        self.background.insert(tool.to_owned(), (task.to_owned(), name.to_owned()));
                    }
                }
                Some("task_notification") => {
                    let ended = |(task, _): &(String, String)| line["task_id"] == **task;
                    if self.background.values().any(ended) {
                        self.background.retain(|_, one| !ended(one));
                        out.event(json!({"type": "task_ended", "task": line["task_id"], "how": line["status"]}));
                    }
                }
                Some("compact_boundary") => out.event(json!({"type": "compaction_end"})),
                _ => {}
            },
            "stream_event" if !nested => {
                let event = &line["event"];
                match string(event, "type") {
                    Some("message_start") => {
                        self.streamed = false;
                        self.writes = true;
                        // It went on by itself with a message that was waiting.
                        if !std::mem::replace(&mut self.active, true) {
                            out.start_turn();
                        }
                        let usage = &event["message"]["usage"];
                        let parts = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"];
                        let used: u64 = parts.iter().filter_map(|key| usage[*key].as_u64()).sum();
                        out.usage(Some(used).filter(|used| *used > 0), None, None);
                    }
                    Some("content_block_delta") => {
                        let delta = &event["delta"];
                        if let Some(text) = string(delta, "text") {
                            self.streamed = true;
                            out.say(text);
                        } else if let Some(text) = string(delta, "thinking") {
                            out.think(text);
                        }
                    }
                    Some("content_block_start") if event["content_block"]["type"] == "tool_use" => self.writes = false,
                    Some("message_stop") => {
                        self.writes = false;
                        out.end_message();
                    }
                    _ => {}
                }
            }
            "assistant" if !nested => self.assistant(&line["message"], out),
            "user" if !nested => self.tool_results(line, out),
            "result" => self.result(line, out),
            _ => {}
        }
    }
}
