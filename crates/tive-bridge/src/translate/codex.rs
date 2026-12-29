//! `codex app-server`.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    Access, Asked, Fork, Launch, Out, Tool, Translate, data_url, diff_lines, explain, images, is_ours, keeps_its_state,
    limit, pictures, told, unwrap_shell,
};
use crate::files::picture_part;
use crate::transcript::string;

#[derive(Serialize, Deserialize)]
enum Waiting {
    Initialize,
    Models,
    Open,
    /// Opening a chat again failed; this is a new one in its place.
    OpenInstead,
    /// The turns of the chat that this one goes on from.
    Turns,
    Fork,
    Turn,
    List,
    /// What still runs once a turn is over.
    Behind,
    Limits,
    /// Before the list of chats.
    LimitsFirst,
    /// Answered only if it fails.
    Command(Value),
}

#[derive(Serialize, Deserialize)]
enum Ask {
    /// For the rest of the chat, or once.
    Permission,
    Questions(Asked),
}

#[derive(Serialize, Deserialize)]
pub struct Codex {
    #[serde(skip)]
    launch: Launch,
    thread: Option<String>,
    turn: Option<String>,
    calls: u64,
    waiting: HashMap<u64, Waiting>,
    held: Vec<Value>,
    models: Vec<Value>,
    model: Option<String>,
    effort: Option<String>,
    active: bool,
    tools: HashMap<String, Tool>,
    asks: HashMap<String, (Value, Ask)>,
    /// Messages whose text already came in pieces.
    streamed: Option<String>,
    /// Commands that go on in the background: the item, and the process.
    #[serde(default)]
    behind: Vec<(String, String)>,
    /// Turns of the chat that this one goes on from: the id, and what was said.
    #[serde(default)]
    turns: Vec<(String, String)>,
    /// It took on the memory of that chat.
    #[serde(default)]
    knows: bool,
}

const ONCE: &str = "Allow once";
const ALWAYS: &str = "Allow for this chat";
const DENY: &str = "Don't allow";

impl Codex {
    pub fn new(launch: Launch) -> Self {
        Self {
            model: launch.model.clone(),
            effort: launch.thinking.clone(),
            launch,
            thread: None,
            turn: None,
            calls: 0,
            waiting: HashMap::new(),
            held: Vec::new(),
            models: Vec::new(),
            active: false,
            tools: HashMap::new(),
            asks: HashMap::new(),
            streamed: None,
            behind: Vec::new(),
            turns: Vec::new(),
            knows: false,
        }
    }

    fn call(&mut self, method: &str, params: Value, waiting: Waiting, out: &mut Out) {
        self.calls += 1;
        self.waiting.insert(self.calls, waiting);
        out.write.push(json!({"id": self.calls, "method": method, "params": params}));
    }

    fn behind_of(&self, item: &Value) -> Option<String> {
        let known = self.behind.iter().find(|(known, _)| *item == **known);
        known.map(|(_, process)| process.clone())
    }

    fn open(&mut self, out: &mut Out) {
        match self.launch.fork.clone().filter(|_| self.launch.native.is_none()) {
            Some(fork) if fork.before.is_some() => self.list_turns(&fork, &Value::Null, out),
            Some(fork) => self.call_fork(&fork, None, out),
            None => self.call_open(Waiting::Open, out),
        }
    }

    /// To find the one after which the other chat is cut.
    fn list_turns(&mut self, fork: &Fork, cursor: &Value, out: &mut Out) {
        let params = json!({"threadId": fork.native, "cursor": cursor, "limit": 100, "sortDirection": "asc",
            "itemsView": "summary"});
        self.call("thread/turns/list", params, Waiting::Turns, out);
    }

    fn turns_listed(&mut self, result: &Value, out: &mut Out) {
        let Some(fork) = self.launch.fork.clone() else { return self.call_open(Waiting::Open, out) };
        for turn in result["data"].as_array().into_iter().flatten() {
            let mut items = turn["items"].as_array().into_iter().flatten();
            let said = items.find(|item| item["type"] == "userMessage").map(|item| {
                let parts = item["content"].as_array().into_iter().flatten().filter_map(|part| string(part, "text"));
                parts.collect::<Vec<_>>().join("\n")
            });
            self.turns.push((string(turn, "id").unwrap_or_default().to_owned(), said.unwrap_or_default()));
        }
        if result["nextCursor"].is_string() {
            return self.list_turns(&fork, &result["nextCursor"], out);
        }
        let turns = std::mem::take(&mut self.turns);
        let first_left_out = fork.find(turns.iter().map(|(_, said)| &**said));
        match first_left_out.and_then(|at| at.checked_sub(1)) {
            Some(last) => self.call_fork(&fork, Some(&turns[last].0), out),
            None => self.call_open(Waiting::Open, out),
        }
    }

    fn call_fork(&mut self, fork: &Fork, last: Option<&str>, out: &mut Out) {
        let mut params = self.options();
        params["threadId"] = fork.native.clone().into();
        params["excludeTurns"] = true.into();
        if let Some(last) = last {
            params["lastTurnId"] = last.into();
        }
        self.call("thread/fork", params, Waiting::Fork, out);
    }

    fn options(&self) -> Value {
        let (approval, sandbox) = match self.launch.access {
            Access::Full => ("never", "danger-full-access"),
            _ => ("untrusted", "workspace-write"),
        };
        let mut params = json!({"cwd": self.launch.cwd, "approvalPolicy": approval, "sandbox": sandbox,
            "developerInstructions": self.launch.guide});
        if let Some(model) = &self.model {
            params["model"] = model.clone().into();
        }
        params
    }

    fn call_open(&mut self, waiting: Waiting, out: &mut Out) {
        let mut params = self.options();
        let method = match &self.launch.native {
            Some(native) => {
                params["threadId"] = native.clone().into();
                params["excludeTurns"] = (!self.launch.replay).into();
                "thread/resume"
            }
            None => "thread/start",
        };
        self.call(method, params, waiting, out);
    }

    fn opened(&mut self, result: &Value, out: &mut Out) {
        let thread = &result["thread"];
        self.thread = string(thread, "id").map(str::to_owned);
        self.model =
            string(result, "model").or_else(|| string(thread, "model")).map(str::to_owned).or(self.model.take());
        self.effort = self.effort.take().or_else(|| string(result, "reasoningEffort").map(str::to_owned));
        if self.launch.replay {
            for item in
                thread["turns"].as_array().into_iter().flatten().flat_map(|turn| turn["items"].as_array()).flatten()
            {
                if item["type"] == "userMessage" {
                    let parts =
                        item["content"].as_array().into_iter().flatten().filter_map(|part| string(part, "text"));
                    let text = parts.collect::<Vec<_>>().join("\n");
                    out.end_message();
                    out.event(json!({"type": "past_prompt", "text": text}));
                } else {
                    self.item(item, true, out);
                }
            }
            out.end_message();
        }
        self.tell_levels(out);
        for command in std::mem::take(&mut self.held) {
            self.command(&command, out);
        }
        self.ask_limits(out);
    }

    fn ask_limits(&mut self, out: &mut Out) {
        self.call("account/rateLimits/read", json!({}), Waiting::Limits, out);
    }

    fn limits(said: &Value) -> Vec<Value> {
        let both = [&said["rateLimits"]["primary"], &said["rateLimits"]["secondary"]];
        let both = both.into_iter().filter_map(|one| {
            let name = match one["windowDurationMins"].as_u64() {
                Some(10_080) => "Week".to_owned(),
                Some(40_000..) => "Month".to_owned(),
                Some(minutes @ 1_440..) => format!("{} days", minutes / 1_440),
                Some(minutes) => format!("{} hours", (minutes / 60).max(1)),
                None => "Plan".to_owned(),
            };
            let resets = one["resetsAt"].as_i64().map(|seconds| seconds * 1000);
            Some(limit(name, one["usedPercent"].as_f64()? / 100., resets))
        });
        both.collect()
    }

    fn tell_levels(&self, out: &mut Out) {
        let known = self.models.iter().find(|m| self.model.as_deref() == string(m, "id")).or(self.models.first());
        let levels = known.and_then(|model| model["supportedReasoningEfforts"].as_array()).into_iter().flatten();
        let levels = levels.map(|level| level["reasoningEffort"].clone()).collect();
        out.catalog("get_available_thinking_levels", "levels", levels);
    }

    fn model_value(&self) -> Value {
        let Some(id) = &self.model else { return Value::Null };
        let known = self.models.iter().find(|m| string(m, "id") == Some(id));
        json!({"id": id, "name": known.map(|m| &m["displayName"]), "provider": self.launch.kind.id})
    }

    fn input(&self, command: &Value) -> Vec<Value> {
        let text = told(command, self.knows);
        let mut input = vec![json!({"type": "text", "text": text, "text_elements": []})];
        input.extend(images(command).map(|image| json!({"type": "image", "url": data_url(image)})));
        input
    }

    fn end_turn(&mut self, error: Option<&Value>, out: &mut Out) {
        self.active = false;
        self.turn = None;
        self.streamed = None;
        for tool in std::mem::take(&mut self.tools).into_values() {
            out.end_tool(&tool, true);
        }
        if let Some(error) = error {
            let unauthorized = error["codexErrorInfo"] == "unauthorized";
            let message = string(error, "message").unwrap_or("The turn failed.");
            out.end_message();
            out.say(&explain(self.launch.kind, if unauthorized { "unauthorized" } else { message }));
        }
        out.settle();
    }

    fn item(&mut self, item: &Value, done: bool, out: &mut Out) {
        let Some(id) = string(item, "id") else { return };
        let text = |key: &str| string(item, key).unwrap_or_default();
        let mut tool = Tool { id: id.into(), ..Tool::default() };
        match string(item, "type").unwrap_or_default() {
            "agentMessage" | "plan" => {
                if done {
                    if self.streamed.take().is_none_or(|streamed| streamed != id) {
                        out.end_message();
                        out.say(text("text"));
                    }
                    out.end_message();
                }
                return;
            }
            "reasoning" => {
                if done && self.streamed.take().is_none_or(|streamed| streamed != id) {
                    let parts = item["summary"].as_array().into_iter().flatten().filter_map(Value::as_str);
                    out.think(&parts.collect::<Vec<_>>().join("\n\n"));
                }
                return;
            }
            "contextCompaction" => {
                return out.event(json!({"type": if done { "compaction_end" } else { "compaction_start" }}));
            }
            "commandExecution" => {
                tool.name = "bash".into();
                tool.args = json!({"command": unwrap_shell(text("command"))});
                tool.result = text("aggregatedOutput").trim_end().to_owned();
            }
            "fileChange" => {
                let changes: Vec<_> = item["changes"].as_array().into_iter().flatten().collect();
                tool.name = "edit".into();
                let moved = |change: &&Value| change["kind"]["move_path"].as_str().map(str::to_owned);
                let paths = changes.iter().filter_map(|change| change["path"].as_str().map(str::to_owned));
                let paths: Vec<_> = paths.chain(changes.iter().filter_map(moved)).collect();
                tool.args = json!({"path": paths.first(), "paths": paths});
                let diffs = changes.iter().map(|change| {
                    let diff = string(change, "diff").unwrap_or_default();
                    // New and removed files come as their plain content.
                    let sign = match string(&change["kind"], "type") {
                        Some("add") => "+",
                        Some("delete") => "-",
                        _ => return diff_lines(diff),
                    };
                    diff.lines().map(|line| format!("{sign}{line}")).collect::<Vec<_>>().join("\n")
                });
                tool.diff = diffs.collect::<Vec<_>>().join("\n");
            }
            "webSearch" => {
                tool.name = "web search".into();
                tool.args = json!({"command": text("query")});
            }
            "mcpToolCall" | "dynamicToolCall" => {
                tool.name = text("tool").into();
                let parts = [&item["result"]["content"], &item["contentItems"]];
                let parts = parts.into_iter().filter_map(Value::as_array).flatten();
                tool.pictures = pictures(parts.clone());
                tool.result = parts.filter_map(|part| string(part, "text")).collect::<Vec<_>>().join("\n");
            }
            "collabAgentToolCall" => {
                tool.name = "agent".into();
                tool.result = text("prompt").into();
            }
            "imageView" => {
                tool.name = "read".into();
                tool.args = json!({"path": text("path")});
                if done {
                    tool.pictures.extend(picture_part(Path::new(text("path"))));
                }
            }
            "imageGeneration" => {
                tool.name = "generate image".into();
                tool.result = text("revisedPrompt").into();
                let saved = || picture_part(Path::new(string(item, "savedPath")?));
                let inline = Some(text("result")).filter(|data| !data.is_empty());
                let inline = inline.map(|data| json!({"type": "image", "mimeType": "image/png", "data": data}));
                if done {
                    tool.pictures.extend(inline.or_else(saved));
                }
            }
            _ => return,
        }
        if !self.tools.contains_key(id) {
            out.start_tool(&tool);
        }
        if done {
            self.tools.remove(id);
            let failed = matches!(string(item, "status"), Some("failed" | "declined"));
            out.end_tool(&tool, failed);
        } else {
            self.tools.insert(id.to_owned(), tool);
        }
    }

    fn request(&mut self, id: &Value, method: &str, params: &Value, out: &mut Out) {
        let is_edit = method == "item/fileChange/requestApproval";
        let dialog = format!("ask_{id}");
        match method {
            "item/fileChange/requestApproval" | "item/commandExecution/requestApproval" => {
                let item = string(params, "itemId").and_then(|item| self.tools.get(item));
                let paths = item.and_then(|tool| tool.args["paths"].as_array()).filter(|_| is_edit);
                let mut files: Vec<_> = paths.into_iter().flatten().filter_map(Value::as_str).collect();
                // It may ask for a whole folder at once.
                files.extend(string(params, "grantRoot").filter(|_| !files.is_empty()));
                let command = string(params, "command").map(unwrap_shell);
                if self.launch.allows(false, &files) || command.is_some_and(|command| is_ours(&command)) {
                    return out.write.push(json!({"id": id, "result": {"decision": "accept"}}));
                }
                let tool = string(params, "itemId").and_then(|item| self.tools.get(item));
                let known = |key: &str| tool.and_then(|tool| string(&tool.args, key)).unwrap_or_default().to_owned();
                let (title, message) = match string(params, "command") {
                    Some(command) => ("Run this command?", unwrap_shell(command)),
                    None if is_edit => ("Change this file?", known("path")),
                    None => ("Run this command?", known("command")),
                };
                out.ask(&dialog, title, &message, &[ONCE, ALWAYS, DENY]);
                self.asks.insert(dialog, (id.clone(), Ask::Permission));
            }
            "item/tool/requestUserInput" => {
                let asked = Asked::new(&params["questions"]);
                asked.show(&dialog, out);
                self.asks.insert(dialog, (id.clone(), Ask::Questions(asked)));
            }
            _ => out.write.push(json!({"id": id, "error": {"code": -32601, "message": "not supported"}})),
        }
    }

    fn answer(&mut self, command: &Value, out: &mut Out) {
        let Some(dialog) = string(command, "id").map(Asked::id) else { return };
        let Some((request, mut ask)) = self.asks.remove(dialog) else { return };
        let value = string(command, "value").unwrap_or_default();
        if let Ask::Questions(asked) = &mut ask
            && !value.is_empty()
        {
            asked.answers.push(value.to_owned());
            if !asked.is_answered() {
                asked.show(dialog, out);
                self.asks.insert(dialog.to_owned(), (request, ask));
                return;
            }
        }
        let result = match ask {
            Ask::Permission => json!({"decision": match value {
                ONCE => "accept",
                ALWAYS => "acceptForSession",
                DENY => "decline",
                _ => "cancel",
            }}),
            Ask::Questions(asked) => {
                let answers = asked.pairs("id").map(|(id, answer)| (id, json!({"answers": [answer]})));
                json!({"answers": answers.collect::<serde_json::Map<_, _>>()})
            }
        };
        out.write.push(json!({"id": request, "result": result}));
    }
}

impl Translate for Codex {
    keeps_its_state!();

    fn start(&mut self, out: &mut Out) {
        let client = json!({"name": "tive", "title": "Tive", "version": env!("CARGO_PKG_VERSION")});
        let params = json!({"clientInfo": client, "capabilities": {"experimentalApi": true}});
        self.call("initialize", params, Waiting::Initialize, out);
    }

    fn command(&mut self, command: &Value, out: &mut Out) {
        let kind = string(command, "type").unwrap_or_default();
        let Some(thread) = self.thread.clone() else { return self.held.push(command.clone()) };
        match kind {
            "set_access" => {
                self.launch.access = string(command, "access").and_then(Access::parse).unwrap_or_default();
            }
            "get_state" => out
                .respond(command, json!({"native": thread, "model": self.model_value(), "thinkingLevel": self.effort})),
            "prompt" => {
                out.respond(command, Value::Null);
                let input = self.input(command);
                if let Some(turn) = self.turn.clone().filter(|_| self.active) {
                    let params = json!({"threadId": thread, "input": input, "expectedTurnId": turn});
                    return self.call("turn/steer", params, Waiting::Command(command.clone()), out);
                }
                self.active = true;
                out.start_turn();
                let mut params = json!({"threadId": thread, "input": input});
                if let Some(model) = &self.model {
                    params["model"] = model.clone().into();
                }
                if let Some(effort) = &self.effort {
                    params["effort"] = effort.clone().into();
                }
                self.call("turn/start", params, Waiting::Turn, out);
            }
            "abort" => {
                self.asks.clear();
                if let Some(turn) = self.turn.clone() {
                    let params = json!({"threadId": thread, "turnId": turn});
                    self.call("turn/interrupt", params, Waiting::Command(command.clone()), out);
                }
            }
            // Both go along with the next turn.
            "set_model" => {
                self.model = string(command, "modelId").map(str::to_owned);
                out.respond(command, self.model_value());
                self.tell_levels(out);
            }
            "set_thinking_level" => {
                self.effort = string(command, "level").map(str::to_owned);
                out.respond(command, Value::Null);
            }
            "compact" => {
                out.respond(command, Value::Null);
                let params = json!({"threadId": thread});
                self.call("thread/compact/start", params, Waiting::Command(command.clone()), out);
            }
            "set_session_name" => {
                let params = json!({"threadId": thread, "name": command["name"]});
                self.call("thread/name/set", params, Waiting::Command(command.clone()), out);
            }
            "stop_task" => {
                let params = json!({"threadId": thread, "processId": command["task"]});
                self.call("thread/backgroundTerminals/terminate", params, Waiting::Command(Value::Null), out);
            }
            // Whoever wants to know what is here also learns of the plan, and first.
            "list_chats" => self.call("account/rateLimits/read", json!({}), Waiting::LimitsFirst, out),
            "extension_ui_response" => self.answer(command, out),
            _ => out.respond(command, Value::Null),
        }
    }

    fn output(&mut self, line: &Value, out: &mut Out) {
        let params = &line["params"];
        if let Some(method) = string(line, "method") {
            if let Some(id) = line.get("id") {
                return self.request(id, method, params, out);
            }
            // Agents that this one started talk in threads of their own.
            if string(params, "threadId").is_some_and(|thread| Some(thread) != self.thread.as_deref()) {
                return;
            }
            let delta = string(params, "delta").unwrap_or_default();
            match method {
                "turn/started" => {
                    self.turn = string(&params["turn"], "id").map(str::to_owned);
                    if !std::mem::replace(&mut self.active, true) {
                        out.start_turn();
                    }
                }
                "turn/completed" => {
                    let error = Some(&params["turn"]["error"]).filter(|error| error.is_object());
                    self.end_turn(error, out);
                    // Whatever it started and did not wait for.
                    let params = json!({"threadId": self.thread});
                    self.call("thread/backgroundTerminals/list", params, Waiting::Behind, out);
                    self.ask_limits(out);
                }
                "item/completed" if self.behind_of(&params["item"]["id"]).is_some() => {
                    let id = params["item"]["id"].as_str().unwrap_or_default().to_owned();
                    let Some(process) = self.behind_of(&params["item"]["id"]) else { return };
                    self.behind.retain(|(item, _)| *item != id);
                    let how = if params["item"]["exitCode"] == 0 { "completed" } else { "failed" };
                    out.event(json!({"type": "task_ended", "task": process, "how": how}));
                }
                "turn/plan/updated" => {
                    let steps =
                        params["plan"].as_array().into_iter().flatten().map(|one| {
                            (string(one, "step").unwrap_or_default().to_owned(), one["status"] == "completed")
                        });
                    out.plan(string(params, "turnId").unwrap_or_default(), &steps.collect::<Vec<_>>());
                }
                "item/started" => self.item(&params["item"], false, out),
                "item/completed" => self.item(&params["item"], true, out),
                "item/agentMessage/delta" | "item/plan/delta" => {
                    self.streamed = string(params, "itemId").map(str::to_owned);
                    out.say(delta);
                }
                "item/reasoning/summaryTextDelta" => {
                    self.streamed = string(params, "itemId").map(str::to_owned);
                    out.think(delta);
                }
                "item/reasoning/summaryPartAdded" if params["summaryIndex"].as_u64() > Some(0) => out.think("\n\n"),
                "item/commandExecution/outputDelta" if self.behind_of(&params["itemId"]).is_some() => {
                    let task = self.behind_of(&params["itemId"]);
                    out.event(json!({"type": "task_output", "task": task, "text": delta}));
                }
                "item/commandExecution/outputDelta" => {
                    if let Some(tool) = string(params, "itemId").and_then(|id| self.tools.get_mut(id)) {
                        tool.result.push_str(delta);
                        out.update_tool(tool);
                    }
                }
                "thread/tokenUsage/updated" => {
                    let usage = &params["tokenUsage"];
                    out.usage(usage["last"]["totalTokens"].as_u64(), usage["modelContextWindow"].as_u64(), None);
                }
                "thread/name/updated" => {
                    if let Some(name) = string(params, "threadName") {
                        out.event(json!({"type": "session_info_changed", "name": name}));
                    }
                }
                _ => {}
            }
            return;
        }
        let Some(waiting) = line["id"].as_u64().and_then(|id| self.waiting.remove(&id)) else { return };
        let error = line.get("error").map(|e| string(e, "message").unwrap_or("unknown error").to_owned());
        let result = &line["result"];
        match (waiting, error) {
            (Waiting::Initialize, None) => {
                out.write.push(json!({"method": "initialized"}));
                self.call("model/list", json!({}), Waiting::Models, out);
            }
            (Waiting::Models, _) => {
                let listed = result["data"].as_array().cloned().unwrap_or_default();
                self.models = listed.into_iter().filter(|model| model["hidden"] != true).collect();
                let models = self.models.iter();
                let models = models.map(|m| {
                    json!({"id": m["id"], "name": m["displayName"], "provider": self.launch.kind.id,
                        "input": m["inputModalities"]})
                });
                out.catalog("get_available_models", "models", models.collect());
                self.open(out);
            }
            (Waiting::Open, Some(error)) if self.launch.native.is_some() && !super::is_login_error(&error) => {
                // It only keeps a chat in which something was said.
                self.launch.native = None;
                self.call_open(Waiting::OpenInstead, out);
            }
            (Waiting::Open, None) => self.opened(result, out),
            (Waiting::Turns, None) => self.turns_listed(result, out),
            (Waiting::Fork, None) => {
                self.knows = true;
                self.opened(result, out);
            }
            // Then it starts afresh, and is told what was said.
            (Waiting::Turns | Waiting::Fork, Some(_)) => self.call_open(Waiting::Open, out),
            (Waiting::OpenInstead, None) => {
                self.opened(result, out);
                out.forgot(&self.launch);
            }
            (Waiting::Initialize | Waiting::Open | Waiting::OpenInstead, Some(error)) => {
                out.fail(explain(self.launch.kind, &error))
            }
            (Waiting::List, _) => {
                let chats = result["data"].as_array().into_iter().flatten().map(|thread| {
                    let title = string(thread, "name").or_else(|| string(thread, "preview"));
                    json!({"native": thread["id"], "cwd": thread["cwd"], "title": title,
                        "mtime": thread["updatedAt"].as_i64().map(|seconds| seconds * 1000)})
                });
                out.event(json!({"type": "chats", "chats": chats.collect::<Vec<_>>()}));
            }
            (Waiting::Behind, _) => {
                for one in result["data"].as_array().into_iter().flatten() {
                    let text = |key: &str| string(one, key).unwrap_or_default().to_owned();
                    let (item, process) = (text("itemId"), text("processId"));
                    if self.behind.iter().any(|(known, _)| *known == item) {
                        continue;
                    }
                    let said = self.tools.get(&item).map(|tool| tool.result.clone()).unwrap_or_default();
                    let name = unwrap_shell(&text("command"));
                    out.event(json!({"type": "task_started", "task": process, "name": name, "text": said}));
                    self.behind.push((item, process));
                }
            }
            (Waiting::Limits, None) => {
                out.limits(Self::limits(result), string(&result["rateLimits"], "planType"));
            }
            (Waiting::Limits, Some(_)) => {}
            (Waiting::LimitsFirst, error) => {
                if error.is_none() {
                    out.limits(Self::limits(result), string(&result["rateLimits"], "planType"));
                }
                self.call("thread/list", json!({"limit": 100}), Waiting::List, out);
            }
            (Waiting::Turn, None) => {
                self.turn = string(&result["turn"], "id").map(str::to_owned).or(self.turn.take());
            }
            (Waiting::Turn, Some(error)) => self.end_turn(Some(&json!({"message": error})), out),
            (Waiting::Command(command), Some(error)) if command["type"] != "abort" => out.refuse(&command, &error),
            (Waiting::Command(_), _) => {}
        }
    }
}
