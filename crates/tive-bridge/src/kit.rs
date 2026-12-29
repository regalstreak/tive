//! The MCP servers and skills of all agents, in one place. Each agent keeps its
//! own, in a file of its own. Claude Code and Codex change theirs by their own
//! commands; the others have plain JSON, which is only written if it could be
//! read whole, with a copy of what it was beside it. Keys and headers of a
//! server never leave this file: apps see its name and where it is.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Map, Value, json};

type Outcome<T> = Result<T, String>;

/// Where an agent keeps its servers, from the home folder, and what they are called there.
struct Place {
    agent: &'static str,
    file: &'static str,
    key: &'static str,
}

const PLACES: &[Place] = &[
    Place { agent: "claude", file: ".claude.json", key: "mcpServers" },
    Place { agent: "codex", file: ".codex/config.toml", key: "mcp_servers" },
    Place { agent: "pi", file: ".pi/agent/mcp.json", key: "mcpServers" },
    Place { agent: "opencode", file: ".config/opencode/opencode.json", key: "mcp" },
    Place { agent: "opencode", file: ".config/opencode/opencode.jsonc", key: "mcp" },
    Place { agent: "cursor", file: ".cursor/mcp.json", key: "mcpServers" },
    Place { agent: "gemini", file: ".gemini/settings.json", key: "mcpServers" },
    Place { agent: "antigravity", file: ".gemini/config/mcp_config.json", key: "mcpServers" },
    Place { agent: "copilot", file: ".copilot/mcp-config.json", key: "mcpServers" },
];

/// And its skills: a folder each, with a `SKILL.md`. Those in the shared one are for several agents.
const SKILLS: &[(&str, &str)] = &[
    ("claude", ".claude/skills"),
    ("codex", ".codex/skills"),
    ("pi", ".pi/agent/skills"),
    ("opencode", ".config/opencode/skills"),
    ("", ".agents/skills"),
];

/// A server, the same whichever agent it is for.
#[derive(Clone, Debug, Default, PartialEq)]
struct Server {
    /// One of these two.
    url: Option<String>,
    command: Vec<String>,
    env: BTreeMap<String, String>,
    headers: BTreeMap<String, String>,
}

fn words(value: &Value) -> BTreeMap<String, String> {
    let all = value.as_object().into_iter().flatten();
    all.filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned()))).collect()
}

fn list(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

impl Server {
    fn read(value: &Value) -> Self {
        let url = ["url", "httpUrl", "serverUrl"].iter().find_map(|key| value[*key].as_str());
        let mut command = match &value["command"] {
            Value::String(one) => vec![one.clone()],
            many => list(many),
        };
        command.extend(list(&value["args"]));
        let env = if value["env"].is_object() { &value["env"] } else { &value["environment"] };
        let headers = if value["headers"].is_object() { &value["headers"] } else { &value["http_headers"] };
        Self { url: url.map(str::to_owned), command, env: words(env), headers: words(headers) }
    }

    /// As the JSON file of an agent has it.
    fn write(&self, agent: &str) -> Value {
        let mut made = Map::new();
        let is_open = agent == "opencode";
        match &self.url {
            Some(url) => {
                let (key, kind) = match agent {
                    "opencode" => ("url", Some("remote")),
                    "gemini" => ("httpUrl", None),
                    "antigravity" => ("serverUrl", None),
                    "copilot" => ("url", Some("http")),
                    _ => ("url", None),
                };
                kind.map(|kind| made.insert("type".into(), kind.into()));
                made.insert(key.into(), url.as_str().into());
            }
            None if is_open => {
                made.insert("type".into(), "local".into());
                made.insert("command".into(), json!(self.command));
            }
            None => {
                if agent == "copilot" {
                    made.insert("type".into(), "local".into());
                }
                made.insert("command".into(), json!(self.command.first()));
                made.insert("args".into(), json!(self.command.get(1..).unwrap_or_default()));
            }
        }
        if agent == "copilot" {
            made.insert("tools".into(), json!(["*"]));
        }
        if !self.env.is_empty() {
            made.insert(if is_open { "environment" } else { "env" }.into(), json!(self.env));
        }
        if !self.headers.is_empty() {
            made.insert("headers".into(), json!(self.headers));
        }
        Value::Object(made)
    }

    /// Where it is, without what may be secret in it.
    fn says(&self) -> String {
        match &self.url {
            Some(url) => {
                let bare = url.split(['?', '#']).next().unwrap_or(url);
                // A name and password before the host.
                match bare.split_once("://") {
                    Some((scheme, rest)) => {
                        let (host, path) = rest.split_once('/').map_or((rest, None), |(host, path)| (host, Some(path)));
                        let host = host.rsplit('@').next().unwrap_or(host);
                        path.map_or(format!("{scheme}://{host}"), |path| format!("{scheme}://{host}/{path}"))
                    }
                    None => bare.to_owned(),
                }
            }
            // What follows may be a key.
            None => {
                self.command.iter().take(2).filter(|word| !word.starts_with('-')).cloned().collect::<Vec<_>>().join(" ")
            }
        }
    }
}

/// What a file holds. None if it is not there.
fn read(path: &Path) -> Outcome<Option<Value>> {
    let Ok(raw) = std::fs::read_to_string(path) else { return Ok(None) };
    let is_toml = path.extension().is_some_and(|end| end == "toml");
    if is_toml {
        return toml::from_str::<Value>(&raw).map(Some).map_err(|error| error.message().to_owned());
    }
    if raw.trim().is_empty() {
        return Ok(Some(json!({})));
    }
    serde_json::from_str(&raw).map(Some).map_err(|_| "it has comments or mistakes, so Tive leaves it alone".into())
}

fn servers_in(home: &Path, place: &Place) -> Outcome<BTreeMap<String, Server>> {
    let held = read(&home.join(place.file))?.unwrap_or_default();
    let all = held[place.key].as_object().into_iter().flatten();
    Ok(all.map(|(name, value)| (name.clone(), Server::read(value))).collect())
}

fn places(agent: &str) -> impl Iterator<Item = &'static Place> {
    PLACES.iter().filter(move |place| place.agent == agent)
}

/// The file of an agent that is there, or else the one it would make.
fn place_of(home: &Path, agent: &str) -> Outcome<&'static Place> {
    let there = places(agent).find(|place| home.join(place.file).exists());
    there.or_else(|| places(agent).next()).ok_or_else(|| "Tive does not know where that agent keeps its servers".into())
}

/// The name of a server, which may end up in a command.
fn checked(name: &str) -> Outcome<&str> {
    let is_fine = !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
    if is_fine { Ok(name) } else { Err("a name is made of letters, digits, - and _".into()) }
}

fn run(home: &Path, program: &Path, args: &[String]) -> Outcome<()> {
    let ended = Command::new(program)
        .args(args)
        .env("HOME", home)
        .current_dir(home)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if ended.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&ended.stderr).trim().to_owned();
    Err(said
        .lines()
        .last()
        .filter(|line| !line.is_empty())
        .unwrap_or("it did not work, and does not say why")
        .to_owned())
}

/// Changes the servers in the JSON of an agent. What it was before is kept beside it.
fn edit(path: &Path, key: &str, change: impl FnOnce(&mut Map<String, Value>)) -> Outcome<()> {
    let mut held = read(path)?.unwrap_or_else(|| json!({}));
    let all = held.as_object_mut().ok_or("its file is not what it should be")?;
    let servers = all.entry(key).or_insert_with(|| json!({}));
    change(servers.as_object_mut().ok_or("its file is not what it should be")?);
    // A link to where someone keeps their settings stays a link.
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    if path.exists() {
        let mut beside = path.clone().into_os_string();
        beside.push(".before-tive");
        std::fs::copy(&path, beside).map_err(|error| error.to_string())?;
    } else if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    }
    let body = serde_json::to_vec_pretty(&held).map_err(|error| error.to_string())?;
    crate::config::write_private(&path, &body).map_err(|error| error.to_string())
}

fn add(home: &Path, agent: &str, program: Option<&Path>, name: &str, server: &Server) -> Outcome<()> {
    let place = place_of(home, agent)?;
    if servers_in(home, place)?.contains_key(name) {
        return Err(format!("it has a server called {name} already"));
    }
    let of = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
    match agent {
        "claude" => {
            let program = program.ok_or("it is not installed")?;
            let mut made = server.write(agent);
            made["type"] = if server.url.is_some() { "http" } else { "stdio" }.into();
            let mut args = of(&["mcp", "add-json", "--scope", "user", name]);
            args.push(made.to_string());
            run(home, program, &args)
        }
        "codex" => {
            let program = program.ok_or("it is not installed")?;
            if !server.headers.is_empty() {
                return Err("Codex takes no headers here; add it to its config.toml".into());
            }
            let mut args = of(&["mcp", "add", name]);
            match &server.url {
                Some(url) => args.extend(["--url".to_owned(), url.clone()]),
                None => {
                    args.extend(
                        server.env.iter().flat_map(|(key, value)| ["--env".to_owned(), format!("{key}={value}")]),
                    );
                    args.push("--".into());
                    args.extend(server.command.iter().cloned());
                }
            }
            run(home, program, &args)
        }
        _ => edit(&home.join(place.file), place.key, |all| drop(all.insert(name.to_owned(), server.write(agent)))),
    }
}

fn remove(home: &Path, agent: &str, program: Option<&Path>, name: &str) -> Outcome<()> {
    let place = place_of(home, agent)?;
    if matches!(agent, "claude" | "codex") {
        let program = program.ok_or("it is not installed")?;
        let mut args: Vec<_> = ["mcp", "remove", name].map(str::to_owned).to_vec();
        if agent == "claude" {
            args.extend(["--scope".to_owned(), "user".to_owned()]);
        }
        return run(home, program, &args);
    }
    edit(&home.join(place.file), place.key, |all| drop(all.remove(name)))
}

fn skills(home: &Path) -> Vec<Value> {
    let mut all: BTreeMap<String, (String, Vec<&str>)> = BTreeMap::new();
    for (agent, folder) in SKILLS {
        for entry in std::fs::read_dir(home.join(folder)).into_iter().flatten().flatten() {
            let Ok(text) = std::fs::read_to_string(entry.path().join("SKILL.md")) else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            let about = text.lines().find_map(|line| line.strip_prefix("description:")).unwrap_or_default();
            let about = about.trim().trim_matches(['"', '\'', '>', '|']).trim().chars().take(200).collect();
            let known = all.entry(name).or_insert_with(|| (about, Vec::new()));
            known.1.push(agent);
        }
    }
    let shown = all.into_iter().map(|(name, (about, agents))| {
        let shared = agents.contains(&"");
        let agents: Vec<_> = agents.into_iter().filter(|agent| !agent.is_empty()).collect();
        json!({"name": name, "about": about, "agents": agents, "shared": shared})
    });
    shown.collect()
}

/// Where an agent looks for skills of its own.
fn skill_folder(home: &Path, agent: &str) -> Option<PathBuf> {
    SKILLS.iter().find(|(of, _)| *of == agent && !agent.is_empty()).map(|(_, folder)| home.join(folder))
}

fn link(from: &Path, to: &Path) -> Outcome<()> {
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    }
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(from, to);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_dir(from, to);
    made.map_err(|error| format!("could not link it: {error}"))
}

/// Has exactly these agents use a skill. There is one folder of it, and links to that, so that a
/// change is one for all. The folder itself is never deleted: it moves to one that keeps it.
pub fn set_skill(home: &Path, installed: &[String], name: &str, agents: &[String]) -> Outcome<()> {
    // Dots as well, but not a way to somewhere else.
    let is_fine = !name.starts_with('.') && !name.contains(['/', '\\']) && !name.is_empty();
    if !is_fine {
        return Err("there is no such skill".into());
    }
    let places = SKILLS.iter().filter(|(agent, _)| agent.is_empty() || installed.iter().any(|one| one == agent));
    let places: Vec<_> = places.map(|(agent, folder)| (*agent, home.join(folder).join(name))).collect();
    let is_link = |path: &Path| path.symlink_metadata().is_ok_and(|meta| meta.is_symlink());
    let there = |path: &Path| path.join("SKILL.md").is_file();
    let mut kept = places
        .iter()
        .find(|(_, path)| there(path) && !is_link(path))
        .or_else(|| places.iter().find(|(_, path)| there(path)))
        .map(|(agent, path)| (*agent, crate::config::real(path).unwrap_or_else(|_| path.clone())))
        .ok_or("there is no such skill")?;
    let wants = |agent: &str| agents.iter().any(|one| one == agent);
    let own = |agent: &str| places.iter().find(|(of, _)| *of == agent).map(|(_, path)| path.clone());
    // It lies with one that is not to have it any more.
    let lies_there = own(kept.0).is_some_and(|path| !is_link(&path));
    if lies_there && !kept.0.is_empty() && !wants(kept.0) {
        let next = places.iter().find(|(agent, _)| wants(agent));
        let (agent, path) =
            next.ok_or("nobody else has it, so it would be lost; delete its folder if you want that")?;
        if is_link(path) {
            std::fs::remove_file(path).map_err(|error| error.to_string())?;
        } else if path.exists() {
            return Err(format!("{agent} has another one with this name"));
        }
        std::fs::create_dir_all(path.parent().unwrap_or(path)).map_err(|error| error.to_string())?;
        std::fs::rename(&kept.1, path).map_err(|error| format!("could not move it: {error}"))?;
        kept = (agent, path.clone());
    }
    for (agent, path) in places.iter().filter(|(agent, _)| !agent.is_empty()) {
        // Also one that led to where it was before.
        if is_link(path) && (!wants(agent) || !path.exists()) {
            std::fs::remove_file(path).map_err(|error| error.to_string())?;
        }
        if wants(agent) && !path.exists() {
            link(&kept.1, path)?;
        }
    }
    Ok(())
}

/// What `tive setup` gives agents that were not started here.
pub const OURS: &str = "tive";

/// The folder of our own skill, one for all agents.
fn our_skill(state: &Path) -> PathBuf {
    state.join("skill").join(OURS)
}

/// Which agents have our skill, and whether it is the one of this version.
pub fn setup(home: &Path, installed: &[String], state: &Path, text: &str) -> Vec<Value> {
    let agents = installed.iter().filter_map(|agent| Some((agent, skill_folder(home, agent)?.join(OURS))));
    let told = agents.map(|(agent, path)| {
        let ours = path.symlink_metadata().is_ok_and(|meta| meta.is_symlink())
            && std::fs::read_link(&path).is_ok_and(|to| to == our_skill(state));
        let how = match () {
            () if ours && std::fs::read_to_string(path.join("SKILL.md")).is_ok_and(|has| has == text) => "ready",
            () if ours => "old",
            () if path.symlink_metadata().is_ok() => "other",
            () => "none",
        };
        json!({"agent": agent, "state": how, "path": path})
    });
    told.collect()
}

/// Gives our skill to these agents, or takes it back. One of the user with that name stays.
pub fn set_up(home: &Path, state: &Path, text: &str, agents: &[String], on: bool) -> Outcome<()> {
    let ours = our_skill(state);
    if on {
        std::fs::create_dir_all(&ours).map_err(|error| error.to_string())?;
        crate::config::write_private(&ours.join("SKILL.md"), text.as_bytes()).map_err(|error| error.to_string())?;
    }
    for agent in agents {
        let path =
            skill_folder(home, agent).ok_or(format!("Tive does not know where {agent} keeps its skills"))?.join(OURS);
        let is_ours = std::fs::read_link(&path).is_ok_and(|to| to == ours);
        match (on, is_ours) {
            (true, false) if path.symlink_metadata().is_ok() => {
                return Err(format!("{} is there already, and not from Tive", path.display()));
            }
            (true, false) => link(&ours, &path)?,
            (false, true) => std::fs::remove_file(&path).map_err(|error| error.to_string())?,
            _ => {}
        }
    }
    Ok(())
}

/// When an agent runs a command by itself, for which of those, and how it stands then.
type Hooks = [(&'static str, Option<&'static str>, &'static str)];

/// Its settings, in which `hooks` are, and those we add. Codex and Claude Code write them alike.
const HOOKED: [(&str, &str, &Hooks); 2] = [
    (
        "claude",
        ".claude/settings.json",
        &[
            ("UserPromptSubmit", None, "working"),
            // Not that it has been idle for a while, as that is no more than being done.
            ("Notification", Some("permission_prompt|elicitation_dialog"), "waiting"),
            // It was allowed, and goes on.
            ("PostToolUse", None, "working"),
            ("Stop", None, "done"),
            ("SessionEnd", None, "none"),
        ],
    ),
    (
        "codex",
        ".codex/hooks.json",
        &[
            ("UserPromptSubmit", None, "working"),
            ("PermissionRequest", None, "waiting"),
            ("PostToolUse", None, "working"),
            ("Stop", None, "done"),
            ("Interrupt", None, "done"),
            ("SessionEnd", None, "none"),
        ],
    ),
];

/// Those that load a program of ours instead: the file they find it in, and what it is.
const LOADED: [(&str, &str, &str); 2] = [
    ("pi", ".pi/agent/extensions/tive-says.js", concat!(include_str!("says/common.js"), include_str!("says/pi.js"))),
    (
        "opencode",
        ".config/opencode/plugins/tive-says.js",
        concat!(include_str!("says/common.js"), include_str!("says/opencode.js")),
    ),
];

pub fn can_have_hooks(agent: &str) -> bool {
    HOOKED.iter().any(|(one, ..)| *one == agent) || loaded(Path::new(""), agent).is_some()
}

fn loaded(home: &Path, agent: &str) -> Option<(PathBuf, &'static str)> {
    LOADED.iter().find(|(one, ..)| *one == agent).map(|(_, file, text)| (home.join(file), *text))
}

/// Whether we wrote it, in this version or another.
fn is_ours(file: &Path) -> bool {
    std::fs::read_to_string(file).is_ok_and(|text| text.starts_with("// From Tive: "))
}

fn set_loaded(file: &Path, text: &str, program: &Path, on: bool) -> Outcome<()> {
    let is_there = file.symlink_metadata().is_ok();
    if is_there && !is_ours(file) {
        return if on { Err(format!("{} is there already, and not from Tive", file.display())) } else { Ok(()) };
    }
    let done = if on {
        let program = json!(program.to_string_lossy()).to_string();
        let text = text.replacen("const TIVE = \"\";", &format!("const TIVE = {program};"), 1);
        file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(file, text))
    } else if is_there {
        std::fs::remove_file(file)
    } else {
        Ok(())
    };
    done.map_err(|error| format!("{}: {error}", file.display()))
}

fn hooked(home: &Path, agent: &str) -> Outcome<(PathBuf, &'static Hooks)> {
    let (_, file, hooks) = HOOKED.iter().find(|(one, ..)| *one == agent).ok_or("it has no hooks from us")?;
    Ok((home.join(file), hooks))
}

/// It says nothing, never fails, and does nothing outside a terminal of Tive: what a hook prints
/// can end up in front of the model.
fn hook(program: &Path, stand: &str) -> Outcome<String> {
    let program = shlex::try_quote(&program.to_string_lossy()).map_err(|_| "its folder has an odd name")?.into_owned();
    Ok(format!("[ -z \"$TIVE_TERMINAL\" ] || {program} say {stand} >/dev/null 2>&1 || true"))
}

fn is_our_hook(one: &Value) -> bool {
    let commands = one["hooks"].as_array().into_iter().flatten().filter_map(|hook| hook["command"].as_str());
    commands.into_iter().any(|line| line.starts_with("[ -z \"$TIVE_TERMINAL\" ]"))
}

/// Whether an agent says in terminals how it stands.
pub fn has_hooks(home: &Path, agent: &str) -> bool {
    if let Some((file, _)) = loaded(home, agent) {
        return is_ours(&file);
    }
    let Ok((file, hooks)) = hooked(home, agent) else { return false };
    let held = read(&file).ok().flatten().unwrap_or_default();
    hooks.iter().all(|(event, ..)| held["hooks"][*event].as_array().is_some_and(|all| all.iter().any(is_our_hook)))
}

/// Has it do so, or no longer. Other hooks stay as they are.
pub fn set_hooks(home: &Path, agent: &str, program: &Path, on: bool) -> Outcome<()> {
    if let Some((file, text)) = loaded(home, agent) {
        return set_loaded(&file, text, program, on);
    }
    let (file, hooks) = hooked(home, agent)?;
    let mut ours = Vec::new();
    for (event, only, stand) in hooks {
        let mut one = json!({"hooks": [{"type": "command", "command": hook(program, stand)?, "timeout": 5}]});
        if let Some(only) = only {
            one["matcher"] = (*only).into();
        }
        ours.push((*event, one));
    }
    if !on && !file.exists() {
        return Ok(());
    }
    let held = read(&file)?.unwrap_or_default();
    // Something else than we know: better none than half of it.
    let is_known = |value: &Value| value.is_null() || value.is_array();
    if hooks.iter().any(|(event, ..)| !is_known(&held["hooks"][*event])) {
        return Err("the hooks in its settings are not what they should be".into());
    }
    edit(&file, "hooks", |all| {
        for (event, one) in ours {
            let list = all.entry(event).or_insert_with(|| json!([]));
            let Some(list) = list.as_array_mut() else { continue };
            list.retain(|one| !is_our_hook(one));
            if on {
                list.push(one);
            }
            if list.is_empty() {
                all.remove(event);
            }
        }
    })
}

/// Everything, for the apps. `agents` are those installed here.
pub fn wire(home: &Path, agents: &[&str]) -> Value {
    let mut all: BTreeMap<String, (String, Vec<&str>)> = BTreeMap::new();
    let mut problems = Map::new();
    let mut can = Vec::new();
    for agent in agents {
        let Ok(place) = place_of(home, agent) else { continue };
        match servers_in(home, place) {
            Ok(servers) => {
                can.push(*agent);
                for (name, server) in servers {
                    all.entry(name).or_insert_with(|| (server.says(), Vec::new())).1.push(agent);
                }
            }
            Err(why) => drop(problems.insert((*agent).to_owned(), format!("~/{}: {why}", place.file).into())),
        }
    }
    let servers = all.into_iter().map(|(name, (says, agents))| json!({"name": name, "says": says, "agents": agents}));
    json!({"type": "kit", "servers": servers.collect::<Vec<_>>(), "skills": skills(home), "can": can,
        "canSkills": agents.iter().filter(|agent| skill_folder(home, agent).is_some()).collect::<Vec<_>>(), "problems": problems})
}

/// Gives a server to agents or takes it from them, so that exactly `agents` have it. `at` is where a
/// new one is: an address, or a command. One that another agent has is given as it has it.
/// Says for each agent for which it did not work why.
pub fn set(
    home: &Path,
    programs: &BTreeMap<String, PathBuf>,
    name: &str,
    at: Option<&str>,
    agents: &[String],
) -> Outcome<Map<String, Value>> {
    let name = checked(name)?;
    let mut has = BTreeMap::new();
    for agent in programs.keys() {
        let known = place_of(home, agent).and_then(|place| servers_in(home, place)).unwrap_or_default();
        if let Some(server) = known.get(name) {
            has.insert(agent.clone(), server.clone());
        }
    }
    let server = match at.map(str::trim).filter(|at| !at.is_empty()) {
        Some(url) if url.starts_with("http://") || url.starts_with("https://") => {
            Server { url: Some(url.to_owned()), ..Server::default() }
        }
        Some(command) => {
            let command = shlex::split(command).ok_or("a quote in that command does not end")?;
            Server { command, ..Server::default() }
        }
        None => has.values().next().cloned().unwrap_or_default(),
    };
    let mut failed = Map::new();
    for (agent, program) in programs {
        let result = match (agents.contains(agent), has.contains_key(agent)) {
            (true, false) if server == Server::default() => {
                return Err("say where it is: an address or a command".into());
            }
            (true, false) => add(home, agent, Some(program), name, &server),
            (false, true) => remove(home, agent, Some(program), name),
            _ => Ok(()),
        };
        if let Err(why) = result {
            failed.insert(agent.clone(), why.into());
        }
    }
    Ok(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> PathBuf {
        let home = std::env::temp_dir().join(format!("tive-kit-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
        home
    }

    fn programs(agents: &[&str]) -> BTreeMap<String, PathBuf> {
        agents.iter().map(|agent| ((*agent).to_owned(), PathBuf::from("/nowhere"))).collect()
    }

    #[test]
    fn a_server_goes_from_one_agent_to_others_with_its_keys_and_back_out() {
        let home = home();
        let pi = home.join(".pi/agent/mcp.json");
        let before = r#"{"other": 1, "mcpServers": {"notes": {"url": "https://me:pw@n.dev/mcp?key=s3cret", "headers": {"X-Key": "s3cret"}}}}"#;
        std::fs::write(&pi, before).unwrap();
        let agents = programs(&["pi", "cursor", "opencode", "gemini"]);
        let wanted = ["pi", "cursor", "opencode"].map(str::to_owned);
        assert!(set(&home, &agents, "notes", None, &wanted).unwrap().is_empty());
        let read = |file: &str| read(&home.join(file)).unwrap().unwrap();
        assert_eq!(read(".cursor/mcp.json")["mcpServers"]["notes"]["headers"]["X-Key"], "s3cret");
        let open = read(".config/opencode/opencode.json")["mcp"]["notes"].clone();
        assert_eq!((&open["type"], &open["headers"]["X-Key"]), (&json!("remote"), &json!("s3cret")));
        // Apps hear where it is, and no secrets.
        let wire = wire(&home, &["pi", "cursor", "opencode", "gemini"]);
        assert_eq!(wire["servers"][0]["says"], "https://n.dev/mcp");
        assert_eq!(wire["servers"][0]["agents"], json!(["pi", "cursor", "opencode"]));
        assert!(!wire.to_string().contains("s3cret") && !wire.to_string().contains("pw@"));
        assert!(set(&home, &agents, "notes", None, &["cursor".into()]).unwrap().is_empty());
        let left = read(".pi/agent/mcp.json");
        assert_eq!((&left["other"], left["mcpServers"].as_object().unwrap().len()), (&json!(1), 0));
        assert_eq!(std::fs::read_to_string(home.join(".pi/agent/mcp.json.before-tive")).unwrap(), before);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_new_one_is_an_address_or_a_command_and_what_cannot_be_read_is_left_alone() {
        let home = home();
        let commented = "{ // mine\n \"mcpServers\": {} }";
        std::fs::write(home.join(".pi/agent/mcp.json"), commented).unwrap();
        let agents = programs(&["pi", "cursor"]);
        let failed = set(&home, &agents, "files", Some("npx -y 'a b' /tmp"), &["pi".into(), "cursor".into()]).unwrap();
        assert!(failed["pi"].as_str().unwrap().contains("leaves it alone") && !failed.contains_key("cursor"));
        assert_eq!(std::fs::read_to_string(home.join(".pi/agent/mcp.json")).unwrap(), commented);
        let made = read(&home.join(".cursor/mcp.json")).unwrap().unwrap()["mcpServers"]["files"].clone();
        assert_eq!(made, json!({"command": "npx", "args": ["-y", "a b", "/tmp"]}));
        assert!(set(&home, &agents, "--scope", Some("https://a.dev"), &["cursor".into()]).is_err());
        assert!(set(&home, &agents, "new", None, &["cursor".into()]).is_err());
        assert!(wire(&home, &["pi"])["problems"]["pi"].is_string());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn hooks_come_and_go_beside_those_of_the_user() {
        let home = home();
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        let before = json!({"model": "opus", "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "beep"}]}]}});
        let file = home.join(".claude/settings.json");
        std::fs::write(&file, before.to_string()).unwrap();
        // Says what it was called with, instead of `tive`.
        let program = home.join("a tive");
        std::fs::write(
            &program,
            format!("#!/bin/sh\necho \"$@\" >> '{}'\necho noise\nexit 3\n", home.join("said").display()),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        for _ in 0..2 {
            set_hooks(&home, "claude", &program, true).unwrap();
            set_hooks(&home, "codex", &program, true).unwrap();
        }
        let held = read(&file).unwrap().unwrap();
        assert!(has_hooks(&home, "claude") && has_hooks(&home, "codex") && held["model"] == "opus");
        assert_eq!(held["hooks"]["Stop"].as_array().unwrap().len(), 2, "twice is once, and beside the other");
        let line = held["hooks"]["Notification"][0]["hooks"][0]["command"].as_str().unwrap();
        for terminal in ["", "t1"] {
            let ran = Command::new("/bin/sh").args(["-c", line]).env("TIVE_TERMINAL", terminal).output().unwrap();
            assert!(ran.status.success() && ran.stdout.is_empty(), "it is silent and never fails");
        }
        assert_eq!(std::fs::read_to_string(home.join("said")).unwrap(), "say waiting\n", "only in a terminal of Tive");
        set_hooks(&home, "claude", &program, false).unwrap();
        assert_eq!(read(&file).unwrap().unwrap(), before);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn agents_that_load_programs_get_ours_and_keep_their_own() {
        let home = home();
        let program = Path::new("/a \"folder\"/tive");
        for agent in ["pi", "opencode"] {
            let (file, _) = loaded(&home, agent).unwrap();
            for _ in 0..2 {
                set_hooks(&home, agent, program, true).unwrap();
            }
            let text = std::fs::read_to_string(&file).unwrap();
            assert!(has_hooks(&home, agent) && text.contains(r#"const TIVE = "/a \"folder\"/tive";"#), "{text}");
            set_hooks(&home, agent, program, false).unwrap();
            assert!(!file.exists() && !has_hooks(&home, agent));
            // One of the user with that name stays.
            std::fs::write(&file, "mine").unwrap();
            assert!(set_hooks(&home, agent, program, true).is_err());
            set_hooks(&home, agent, program, false).unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
        }
        std::fs::remove_dir_all(home).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_skill_is_one_folder_that_agents_share_and_never_lose() {
        let home = home();
        let own = |agent: &str| skill_folder(&home, agent).unwrap().join("review");
        std::fs::create_dir_all(own("claude")).unwrap();
        std::fs::write(own("claude").join("SKILL.md"), "one").unwrap();
        let installed = ["claude", "codex", "pi"].map(str::to_owned);
        let give = |agents: &[&str]| {
            set_skill(&home, &installed, "review", &agents.iter().map(|one| (*one).to_owned()).collect::<Vec<_>>())
        };
        let read = |agent: &str| std::fs::read_to_string(own(agent).join("SKILL.md")).ok();
        give(&["claude", "codex", "pi"]).unwrap();
        std::fs::write(own("pi").join("SKILL.md"), "two").unwrap();
        assert_eq!((read("claude").as_deref(), read("codex").as_deref()), (Some("two"), Some("two")));
        // The one that had it goes without, and the others keep it.
        give(&["codex", "pi"]).unwrap();
        assert_eq!((read("claude"), read("codex").as_deref(), read("pi").as_deref()), (None, Some("two"), Some("two")));
        assert!(own("codex").symlink_metadata().unwrap().is_dir());
        assert!(give(&[]).unwrap_err().contains("would be lost") && read("codex").is_some());
        for name in ["../x", "", ".x", "a/b", "none"] {
            assert!(set_skill(&home, &installed, name, &installed).is_err(), "{name}");
        }
        // Ours leaves one of the user alone.
        let state = home.join("state");
        std::fs::create_dir_all(skill_folder(&home, "pi").unwrap().join(OURS)).unwrap();
        assert!(set_up(&home, &state, "v1", &installed, true).unwrap_err().contains("not from Tive"));
        let how = |text: &str| {
            setup(&home, &installed, &state, text).iter().map(|one| one["state"].clone()).collect::<Vec<_>>()
        };
        assert_eq!(
            (how("v1"), how("v2")[0].clone()),
            (vec![json!("ready"), json!("ready"), json!("other")], json!("old"))
        );
        set_up(&home, &state, "v1", &installed, false).unwrap();
        assert_eq!(how("v1"), [json!("none"), json!("none"), json!("other")]);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn skills_are_listed_once_with_who_has_them() {
        let home = home();
        for folder in [".claude/skills/review", ".codex/skills/review", ".agents/skills/plan"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
            std::fs::write(home.join(folder).join("SKILL.md"), "---\nname: x\ndescription: Looks at code\n---\n")
                .unwrap();
        }
        let all = skills(&home);
        assert_eq!(
            all[1],
            json!({"name": "review", "about": "Looks at code", "agents": ["claude", "codex"], "shared": false})
        );
        assert_eq!((&all[0]["name"], &all[0]["shared"]), (&json!("plan"), &json!(true)));
        std::fs::remove_dir_all(home).unwrap();
    }
}
