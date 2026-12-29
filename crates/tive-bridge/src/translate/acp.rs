//! The Agent Client Protocol: OpenCode, Cursor, Gemini and many more.

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    Access, Launch, Out, Tool, Translate, diff_lines, explain, images, is_ours, keeps_its_state, milliseconds,
    pictures, told, tool_args,
};
use crate::transcript::string;

#[derive(Serialize, Deserialize)]
enum Waiting {
    Initialize,
    Open,
    /// Opening a chat again failed; this is a new one in its place.
    OpenInstead,
    Fork,
    Prompt,
    Change(Value),
    List,
}

#[derive(Serialize, Deserialize)]
pub struct Acp {
    #[serde(skip)]
    launch: Launch,
    session: Option<String>,
    calls: u64,
    waiting: HashMap<u64, Waiting>,
    /// Commands that came before the session was open.
    held: Vec<Value>,
    active: bool,
    /// Said while it worked. The protocol cannot add to a turn, so that one is
    /// ended and it goes on with these.
    next: VecDeque<Value>,
    tools: HashMap<String, Tool>,
    /// Permission requests by dialog id: their JSON-RPC id and options.
    asks: HashMap<String, (Value, Vec<Value>)>,
    /// The latest permission request: its tool, JSON-RPC id and parameters.
    asked: Option<(String, Value, Value)>,
    config: Vec<Value>,
    /// How it says one signs in.
    #[serde(default)]
    ways_in: String,
    can_load: bool,
    can_resume: bool,
    can_list: bool,
    #[serde(default)]
    can_fork: bool,
    /// It takes something to add to its own instructions.
    #[serde(default)]
    can_be_told: bool,
    /// It took on the memory of the chat that this one goes on from.
    #[serde(default)]
    knows: bool,
    /// The agent is telling an old chat again.
    replaying: bool,
    past_prompt: String,
    commands: Vec<String>,
    cancelled: bool,
    /// So that each turn has a plan of its own.
    #[serde(default)]
    turn: String,
}

impl Acp {
    pub fn new(launch: Launch) -> Self {
        Self {
            launch,
            session: None,
            calls: 0,
            waiting: HashMap::new(),
            held: Vec::new(),
            active: false,
            next: VecDeque::new(),
            tools: HashMap::new(),
            asks: HashMap::new(),
            asked: None,
            config: Vec::new(),
            ways_in: String::new(),
            can_load: false,
            can_resume: false,
            can_list: false,
            can_fork: false,
            can_be_told: false,
            knows: false,
            replaying: false,
            past_prompt: String::new(),
            commands: Vec::new(),
            cancelled: false,
            turn: String::new(),
        }
    }

    fn call(&mut self, method: &str, params: Value, waiting: Waiting, out: &mut Out) {
        self.calls += 1;
        self.waiting.insert(self.calls, waiting);
        out.write.push(json!({"jsonrpc": "2.0", "id": self.calls, "method": method, "params": params}));
    }

    fn open(&mut self, out: &mut Out) {
        let cwd = self.launch.cwd.clone();
        // The protocol copies a chat only as a whole.
        let whole = self.launch.fork.as_ref().filter(|fork| self.can_fork && fork.before.is_none());
        if let Some(other) = whole.filter(|_| self.launch.native.is_none()).map(|fork| fork.native.clone()) {
            let params = json!({"sessionId": other, "cwd": cwd, "mcpServers": self.launch.tools});
            return self.call("session/fork", params, Waiting::Fork, out);
        }
        let Some(native) = self.launch.native.clone() else {
            let mut params = json!({"cwd": cwd, "mcpServers": self.launch.tools});
            if self.can_be_told {
                params["_meta"] = json!({"antigravity": {"systemPrompt": {"append": self.launch.guide}}});
            }
            return self.call("session/new", params, Waiting::Open, out);
        };
        let resume = self.can_resume && !self.launch.replay;
        if !resume && !self.can_load {
            return out.fail(format!("{} cannot open earlier chats again.", self.launch.kind.name));
        }
        self.replaying = !resume;
        let method = if resume { "session/resume" } else { "session/load" };
        self.call(
            method,
            json!({"sessionId": native, "cwd": cwd, "mcpServers": self.launch.tools}),
            Waiting::Open,
            out,
        );
    }

    fn opened(&mut self, result: &Value, out: &mut Out) {
        self.end_past_prompt(out);
        self.replaying = false;
        self.session = string(result, "sessionId").map(str::to_owned).or(self.launch.native.clone());
        self.absorb_config(result, out);
        for (option, wanted) in [("model", self.launch.model.clone()), ("thought_level", self.launch.thinking.clone())]
        {
            if let Some(value) = wanted.filter(|value| self.current(option) != Some(value)) {
                self.set(option, &value, json!({"type": "set_quietly"}), out);
            }
        }
        out.end_message();
        for command in std::mem::take(&mut self.held) {
            self.command(&command, out);
        }
    }

    /// Options come as `configOptions`, or in older agents as `models`.
    fn absorb_config(&mut self, result: &Value, out: &mut Out) {
        if let Some(options) = result["configOptions"].as_array() {
            self.config = options.clone();
        } else if let Some(models) = result["models"]["availableModels"].as_array() {
            let options: Vec<_> = models.iter().map(|m| json!({"value": m["modelId"], "name": m["name"]})).collect();
            self.config = vec![json!({"id": "model", "category": "model", "legacy": true,
                "currentValue": result["models"]["currentModelId"], "options": options})];
        } else {
            return;
        }
        let provider = self.launch.kind.id;
        let models = self.options("model").into_iter();
        // "OpenCode Zen/GPT-5" is told apart by its value; the name will do.
        let models = models.map(|(id, name)| json!({"id": id, "name": name, "provider": provider}));
        out.catalog("get_available_models", "models", models.collect());
        let levels = self.options("thought_level").into_iter().map(|(level, _)| level.into());
        out.catalog("get_available_thinking_levels", "levels", levels.collect());
    }

    fn option(&self, category: &str) -> Option<&Value> {
        self.config.iter().find(|option| option["category"] == category)
    }

    /// Value and name of every choice, whether or not they come in groups.
    fn options(&self, category: &str) -> Vec<(String, String)> {
        let listed = self.option(category).and_then(|option| option["options"].as_array()).into_iter().flatten();
        let flat = listed.flat_map(|entry| match entry["options"].as_array() {
            Some(group) => group.iter().collect(),
            None => vec![entry],
        });
        flat.filter_map(|entry| {
            let value = string(entry, "value")?;
            Some((value.to_owned(), string(entry, "name").unwrap_or(value).to_owned()))
        })
        .collect()
    }

    fn current(&self, category: &str) -> Option<&str> {
        string(self.option(category)?, "currentValue")
    }

    fn set(&mut self, category: &str, value: &str, command: Value, out: &mut Out) {
        let Some(option) = self.option(category).cloned() else {
            return out.refuse(&command, "this agent has no such setting");
        };
        let session = self.session.clone();
        if option["legacy"] == true {
            let params = json!({"sessionId": session, "modelId": value});
            return self.call("session/set_model", params, Waiting::Change(command), out);
        }
        let params = json!({"sessionId": session, "configId": option["id"], "value": value});
        self.call("session/set_config_option", params, Waiting::Change(command), out);
    }

    fn state(&self) -> Value {
        let model = self.current("model").map(|id| {
            let name = self.options("model").into_iter().find(|(value, _)| value == id).map(|(_, name)| name);
            json!({"id": id, "name": name, "provider": self.launch.kind.id})
        });
        json!({"native": self.session, "model": model, "thinkingLevel": self.current("thought_level")})
    }

    fn prompt(&mut self, command: &Value, out: &mut Out) {
        let mut content = vec![json!({"type": "text", "text": told(command, self.knows)})];
        content.extend(images(command).cloned());
        self.active = true;
        self.cancelled = false;
        self.turn = uuid::Uuid::new_v4().simple().to_string();
        out.start_turn();
        self.call("session/prompt", json!({"sessionId": self.session, "prompt": content}), Waiting::Prompt, out);
    }

    fn explain(&self, error: &str) -> String {
        let kind = self.launch.kind;
        // Of one that the user added, only it knows how.
        if !kind.login.is_empty() || !super::is_login_error(error) {
            return explain(kind, error);
        }
        match self.ways_in.as_str() {
            "" => format!("{} is not signed in. Its website says how, then try again.", kind.name),
            ways => format!("{} is not signed in. It says: {ways}", kind.name),
        }
    }

    fn turn_ended(&mut self, result: Result<&Value, String>, out: &mut Out) {
        self.active = false;
        match result {
            Err(error) => {
                out.end_message();
                out.say(&self.explain(&error));
            }
            // Some agents hide what went wrong, such as an expired key.
            Ok(result) if !out.spoke && !self.cancelled => {
                let why = match string(result, "stopReason") {
                    Some("refusal") => "refused to answer.".to_owned(),
                    Some("max_tokens") => "ran out of room before answering.".to_owned(),
                    _ if self.launch.kind.login.is_empty() => {
                        "stopped without an answer. It may not be signed in.".to_owned()
                    }
                    _ => format!(
                        "stopped without an answer. Its sign-in may have expired: try `{}` in a terminal.",
                        self.launch.kind.login
                    ),
                };
                out.say(&format!("{} {why}", self.launch.kind.name));
            }
            Ok(_) => {}
        }
        for tool in std::mem::take(&mut self.tools).into_values() {
            out.end_tool(&tool, true);
        }
        match self.take_next() {
            Some(prompt) => {
                out.end_message();
                self.prompt(&prompt, out);
            }
            None => out.settle(),
        }
    }

    /// All that was said meanwhile, as one.
    fn take_next(&mut self) -> Option<Value> {
        let all = std::mem::take(&mut self.next);
        if all.is_empty() {
            return None;
        }
        let texts: Vec<_> = all.iter().filter_map(|prompt| string(prompt, "message")).collect();
        let images: Vec<_> = all.iter().flat_map(images).cloned().collect();
        Some(json!({"message": texts.join("\n\n"), "images": images}))
    }

    /// Ends the turn. What it had asked is not answered any more.
    fn cancel(&mut self, out: &mut Out) {
        self.cancelled = true;
        for (dialog, (request, _)) in std::mem::take(&mut self.asks) {
            let outcome = json!({"outcome": {"outcome": "cancelled"}});
            out.write.push(json!({"jsonrpc": "2.0", "id": request, "result": outcome}));
            out.event(json!({"type": "dialog_closed", "id": dialog}));
        }
        let params = json!({"sessionId": self.session});
        out.write.push(json!({"jsonrpc": "2.0", "method": "session/cancel", "params": params}));
    }

    fn answer(&mut self, command: &Value, out: &mut Out) {
        let Some((request, options)) = string(command, "id").and_then(|id| self.asks.remove(id)) else { return };
        let chosen = options.iter().find(|option| option["name"] == command["value"]);
        let outcome = match chosen {
            Some(option) => json!({"outcome": "selected", "optionId": option["optionId"]}),
            None => json!({"outcome": "cancelled"}),
        };
        out.write.push(json!({"jsonrpc": "2.0", "id": request, "result": {"outcome": outcome}}));
    }

    fn permission(&mut self, id: &Value, params: &Value, out: &mut Out) {
        let call = &params["toolCall"];
        let known = string(call, "toolCallId").and_then(|id| self.tools.get(id));
        let is_read = matches!(string(call, "kind"), Some("read" | "search"));
        let is_edit = is_read || matches!(string(call, "kind"), Some("edit" | "move"));
        let args = tool_args(&call["rawInput"]);
        let parts = [&call["locations"], &call["content"]].into_iter().filter_map(Value::as_array).flatten();
        let mut files: Vec<_> = parts.filter_map(|part| string(part, "path")).collect();
        files.extend(string(&args, "path"));
        files.extend(known.and_then(|tool| string(&tool.args, "path")));
        if !is_edit || string(call, "title") == Some("external_directory") {
            files.clear();
        }
        let options = params["options"].as_array().cloned().unwrap_or_default();
        let is_ours = string(call, "kind") == Some("execute") && string(&args, "command").is_some_and(is_ours);
        if (is_ours || self.launch.allows(is_read, &files))
            && let Some(once) = options.iter().find(|option| option["kind"] == "allow_once")
        {
            let outcome = json!({"outcome": "selected", "optionId": once["optionId"]});
            return out.write.push(json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": outcome}}));
        }
        let detail = |args: &Value| {
            ["command", "path"].iter().find_map(|key| string(args, key)).filter(|t| !t.is_empty()).map(str::to_owned)
        };
        let message = detail(&args).or_else(|| known.and_then(|tool| detail(&tool.args)));
        let message = message.or_else(|| string(call, "title").map(str::to_owned)).unwrap_or_default();
        let title = match (string(call, "kind"), string(call, "title")) {
            (_, Some("external_directory")) => "Use a file outside this folder?",
            (Some("execute"), _) => "Run this command?",
            (Some("edit" | "delete" | "move"), _) => "Change this file?",
            (Some("fetch"), _) => "Fetch this address?",
            _ => "Allow this?",
        };
        // The question can come before the tool says what it will do; `tool` asks
        // again once it does.
        let dialog = format!("ask_{id}");
        let names: Vec<_> = options.iter().filter_map(|option| string(option, "name")).collect();
        out.ask(&dialog, title, &message, &names);
        self.asks.insert(dialog, (id.clone(), options));
        self.asked = string(call, "toolCallId").map(|tool| (tool.to_owned(), id.clone(), params.clone()));
    }

    fn end_past_prompt(&mut self, out: &mut Out) {
        let text = std::mem::take(&mut self.past_prompt);
        if !text.is_empty() {
            out.event(json!({"type": "past_prompt", "text": text}));
        }
    }

    fn update(&mut self, update: &Value, out: &mut Out) {
        let kind = string(update, "sessionUpdate").unwrap_or_default();
        // Resuming tells the chat again, which is already here.
        if self.replaying && !self.launch.replay && !matches!(kind, "available_commands_update" | "usage_update") {
            return;
        }
        if kind != "user_message_chunk" {
            self.end_past_prompt(out);
        }
        let text = || string(&update["content"], "text").unwrap_or_default();
        match kind {
            "user_message_chunk" if self.replaying => {
                out.end_message();
                self.past_prompt.push_str(text());
            }
            "agent_message_chunk" => out.say(text()),
            "agent_thought_chunk" => out.think(text()),
            "tool_call" | "tool_call_update" => self.tool(update, out),
            "available_commands_update" => {
                let commands = update["availableCommands"].as_array().cloned().unwrap_or_default();
                self.commands = commands.iter().filter_map(|c| string(c, "name").map(str::to_owned)).collect();
                out.catalog("get_commands", "commands", commands);
            }
            "usage_update" => {
                let used = update["used"].as_u64().filter(|used| *used > 0);
                out.usage(used, update["size"].as_u64(), update["cost"]["amount"].as_f64());
            }
            "config_option_update" => self.absorb_config(update, out),
            "session_info_update" => {
                if let Some(title) = string(update, "title") {
                    out.event(json!({"type": "session_info_changed", "name": title}));
                }
            }
            "plan" => {
                let entries = update["entries"].as_array().into_iter().flatten();
                let steps = entries.map(|entry| {
                    (string(entry, "content").unwrap_or_default().to_owned(), entry["status"] == "completed")
                });
                out.plan(&self.turn, &steps.collect::<Vec<_>>());
            }
            _ => {}
        }
    }

    fn tool(&mut self, update: &Value, out: &mut Out) {
        let Some(id) = string(update, "toolCallId") else { return };
        // Antigravity keeps its plan with a tool.
        if let Some(steps) = update["rawInput"]["steps"].as_array().filter(|_| update["name"] == "update_steps") {
            let steps = steps
                .iter()
                .map(|step| (string(step, "title").unwrap_or_default().to_owned(), step["status"] == "done"));
            if update["sessionUpdate"] == "tool_call" {
                out.plan(&self.turn, &steps.collect::<Vec<_>>());
            }
            return;
        }
        let is_new = !self.tools.contains_key(id);
        let tool = self.tools.entry(id.to_owned()).or_insert_with(|| Tool { id: id.into(), ..Tool::default() });
        let before = (tool.name.clone(), tool.args.clone());
        if is_new {
            let title = string(update, "title").unwrap_or("tool");
            tool.name = match string(update, "kind") {
                Some("execute") => "bash".into(),
                Some("read") => "read".into(),
                Some("edit") => "edit".into(),
                Some("search") => "grep".into(),
                _ => title.to_owned(),
            };
        }
        let mut args = tool_args(&update["rawInput"]);
        if args.get("path").is_none()
            && let Some(path) = string(&update["locations"][0], "path")
        {
            args["path"] = path.into();
        }
        // Later updates may leave out what earlier ones said.
        for (key, value) in tool.args.as_object().cloned().unwrap_or_default() {
            if args.get(&key).is_none() {
                args[&key] = value;
            }
        }
        // Without arguments of a kind we know, the title says what it does.
        if tool.name == "bash" && args.get("command").is_none() && !is_new {
            args["command"] = update["title"].clone();
        }
        tool.args = args;
        let parts = update["content"].as_array().into_iter().flatten();
        let (mut texts, mut shown) = (Vec::new(), Vec::new());
        for part in parts {
            match string(part, "type") {
                Some("content") => {
                    texts.extend(string(&part["content"], "text"));
                    shown.extend(pictures([&part["content"]]));
                }
                Some("diff") => {
                    let side = |key: &str, sign: &str| {
                        let text = string(part, key).unwrap_or_default();
                        text.lines().map(|line| format!("{sign}{line}")).collect::<Vec<_>>()
                    };
                    tool.diff = [side("oldText", "-"), side("newText", "+")].concat().join("\n");
                    tool.args["path"] = part["path"].clone();
                }
                _ => {}
            }
        }
        if !shown.is_empty() {
            tool.pictures = shown;
        }
        // OpenCode has the real patch, with its context.
        let patch = [&update["rawOutput"]["metadata"]["diff"], &update["rawOutput"]["diff"]];
        if let Some(patch) = patch.into_iter().find_map(Value::as_str).filter(|p| !p.is_empty()) {
            tool.diff = diff_lines(patch);
        }
        if !texts.is_empty() {
            tool.result = texts.join("\n");
        }
        let tool = tool.clone();
        match string(update, "status") {
            Some(status @ ("completed" | "failed")) => {
                if is_new {
                    out.start_tool(&tool);
                }
                self.tools.remove(id);
                out.end_tool(&tool, status == "failed");
            }
            _ if is_new || before != (tool.name.clone(), tool.args.clone()) => {
                out.start_tool(&tool);
                if let Some((_, request, params)) = self.asked.take_if(|(asked, ..)| asked == id)
                    && self.asks.contains_key(&format!("ask_{request}"))
                {
                    self.permission(&request, &params, out);
                }
            }
            _ if !texts.is_empty() => out.update_tool(&tool),
            _ => {}
        }
    }
}

impl Translate for Acp {
    keeps_its_state!();

    fn start(&mut self, out: &mut Out) {
        let params = json!({"protocolVersion": 1,
            "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
            "clientInfo": {"name": "tive", "title": "Tive", "version": env!("CARGO_PKG_VERSION")}});
        self.call("initialize", params, Waiting::Initialize, out);
    }

    fn command(&mut self, command: &Value, out: &mut Out) {
        let kind = string(command, "type").unwrap_or_default();
        if self.session.is_none() {
            return self.held.push(command.clone());
        }
        match kind {
            "set_access" => {
                self.launch.access = string(command, "access").and_then(Access::parse).unwrap_or_default();
            }
            "get_state" => out.respond(command, self.state()),
            "prompt" => {
                out.respond(command, Value::Null);
                if self.active {
                    self.next.push_back(command.clone());
                    if !self.cancelled {
                        self.cancel(out);
                    }
                } else {
                    self.prompt(command, out);
                }
            }
            "abort" => {
                self.next.clear();
                self.cancel(out);
            }
            "set_model" => self.set("model", string(command, "modelId").unwrap_or_default(), command.clone(), out),
            "set_thinking_level" => {
                self.set("thought_level", string(command, "level").unwrap_or_default(), command.clone(), out);
            }
            "compact" => match ["compact", "summarize", "compress"]
                .iter()
                .find(|c| self.commands.iter().any(|n| n == *c))
            {
                Some(name) if !self.active => {
                    out.respond(command, Value::Null);
                    self.prompt(&json!({"message": format!("/{name}")}), out);
                }
                _ => out.refuse(command, &format!("{} does this by itself when it needs to", self.launch.kind.name)),
            },
            "list_chats" if self.can_list => self.call("session/list", json!({}), Waiting::List, out),
            "list_chats" => out.event(json!({"type": "chats"})),
            "extension_ui_response" => self.answer(command, out),
            _ => out.respond(command, Value::Null),
        }
    }

    fn output(&mut self, line: &Value, out: &mut Out) {
        if let Some(method) = string(line, "method") {
            let params = &line["params"];
            match (method, line.get("id")) {
                ("session/update", _) => self.update(&params["update"], out),
                ("session/request_permission", Some(id)) => self.permission(id, params, out),
                (_, Some(id)) => {
                    let error = json!({"code": -32601, "message": "not supported"});
                    out.write.push(json!({"jsonrpc": "2.0", "id": id, "error": error}));
                }
                _ => {}
            }
            return;
        }
        let Some(waiting) = line["id"].as_u64().and_then(|id| self.waiting.remove(&id)) else { return };
        let error = line.get("error").map(|error| {
            let detail = string(&error["data"], "message").or_else(|| string(&error["data"], "details"));
            detail.or_else(|| string(error, "message")).unwrap_or("unknown error").to_owned()
        });
        let result = &line["result"];
        match (waiting, error) {
            (Waiting::Initialize, None) => {
                let ways = result["authMethods"].as_array().into_iter().flatten();
                let ways = ways.filter_map(|way| string(way, "description").or_else(|| string(way, "name")));
                self.ways_in = ways.take(3).collect::<Vec<_>>().join(", or ");
                let can = &result["agentCapabilities"];
                self.can_load = can["loadSession"] == true;
                self.can_resume = can["sessionCapabilities"]["resume"].is_object();
                self.can_list = can["sessionCapabilities"]["list"].is_object();
                self.can_fork = can["sessionCapabilities"]["fork"].is_object();
                self.can_be_told = can["_meta"]["antigravity"]["systemPrompt"]["append"] == true;
                let sees = can["promptCapabilities"]["image"] == true;
                out.event(json!({"type": "can", "pictures": sees, "resume": self.can_load || self.can_resume}));
                self.open(out);
            }
            (Waiting::Open, Some(error)) if self.launch.native.is_some() && !super::is_login_error(&error) => {
                // The agent has forgotten the chat. Better a new start with the
                // old messages above it than a chat that cannot go on.
                self.replaying = false;
                let params = json!({"cwd": self.launch.cwd, "mcpServers": self.launch.tools});
                self.call("session/new", params, Waiting::OpenInstead, out);
            }
            (Waiting::Initialize | Waiting::Open | Waiting::OpenInstead, Some(error)) => {
                out.fail(self.explain(&error));
            }
            (Waiting::Open, None) => self.opened(result, out),
            (Waiting::Fork, None) => {
                self.knows = true;
                self.opened(result, out);
            }
            // Then it starts afresh, and is told what was said.
            (Waiting::Fork, Some(_)) => {
                let params = json!({"cwd": self.launch.cwd, "mcpServers": self.launch.tools});
                self.call("session/new", params, Waiting::Open, out);
            }
            (Waiting::OpenInstead, None) => {
                self.opened(result, out);
                out.forgot(&self.launch);
            }
            (Waiting::List, _) => {
                let chats = result["sessions"].as_array().into_iter().flatten().map(|chat| {
                    json!({"native": chat["sessionId"], "cwd": chat["cwd"], "title": chat["title"],
                        "mtime": string(chat, "updatedAt").and_then(milliseconds)})
                });
                out.event(json!({"type": "chats", "chats": chats.collect::<Vec<_>>()}));
            }
            (Waiting::Prompt, Some(error)) => self.turn_ended(Err(error), out),
            (Waiting::Prompt, None) => self.turn_ended(Ok(result), out),
            (Waiting::Change(command), Some(error)) => {
                if command["type"] != "set_quietly" {
                    out.refuse(&command, &error);
                }
            }
            (Waiting::Change(command), None) => {
                self.absorb_config(result, out);
                if command["type"] == "set_quietly" {
                    out.event(json!({"type": "state_changed", "data": self.state()}));
                } else {
                    let model = json!({"id": command["modelId"], "provider": self.launch.kind.id,
                        "name": self.state()["model"]["name"]});
                    let data = if command["type"] == "set_model" { model } else { Value::Null };
                    out.respond(&command, data);
                }
            }
        }
    }
}
