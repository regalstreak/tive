//! Agents that the user added: from the registry of the Agent Client Protocol,
//! or by the command that runs them. Nothing is downloaded by us: a command of
//! `npx` or `uvx` gets its package itself, and others have to be installed.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::RwLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent::find_program;
use crate::transcript::string;
use crate::translate::{KINDS, Kind};

const REGISTRY: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";

/// Those we can do ourselves, and so better.
const OURS: [&str; 9] = [
    "antigravity-acp",
    "claude-acp",
    "codex-acp",
    "cursor",
    "gemini",
    "github-copilot-cli",
    "opencode",
    "opencode-v2",
    "pi-acp",
];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Added {
    id: String,
    name: String,
    command: Vec<String>,
    env: BTreeMap<String, String>,
    /// Its chats are still there, and still its own.
    removed: bool,
}

static ALL: RwLock<Vec<(&'static Kind, Added)>> = RwLock::new(Vec::new());

fn known() -> Vec<(&'static Kind, Added)> {
    ALL.read().unwrap_or_else(|broken| broken.into_inner()).clone()
}

/// All agents there can be: our own, and those that were added.
pub fn kinds() -> Vec<&'static Kind> {
    let added = known().into_iter().filter(|(_, added)| !added.removed).map(|(kind, _)| kind);
    KINDS.iter().chain(added).collect()
}

/// Also one that was removed, whose chats are still here.
pub fn kind(id: &str) -> Option<&'static Kind> {
    known().into_iter().map(|(kind, _)| kind).find(|kind| kind.id == id)
}

/// Whether it can be removed again.
pub fn is_added(id: &str) -> bool {
    known().iter().any(|(_, added)| added.id == id && !added.removed)
}

fn leak(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

/// Whether it was added from the registry, which has it run in another way now.
fn is_old(id: &str, command: &[String]) -> bool {
    known().iter().any(|(_, added)| added.id == id && !added.removed && added.command != command)
}

/// Agents are few, and last as long as the bridge.
fn made(added: &Added) -> Option<&'static Kind> {
    let (program, args) = added.command.split_first()?;
    let args: Vec<_> = args.iter().map(|arg| leak(arg)).collect();
    let env: Vec<_> = added.env.iter().map(|(name, value)| (leak(name), leak(value))).collect();
    let kind = Kind::added(leak(&added.id), leak(&added.name), leak(program), args.leak(), env.leak());
    Some(Box::leak(Box::new(kind)))
}

pub fn load(state: &Path) {
    let stored = std::fs::read(state.join("agents.json")).unwrap_or_default();
    let stored: Vec<Added> = serde_json::from_slice(&stored).unwrap_or_default();
    let all = stored.into_iter().filter_map(|added| Some((made(&added)?, added))).collect();
    *ALL.write().unwrap_or_else(|broken| broken.into_inner()) = all;
}

fn save(state: &Path, all: &[(&'static Kind, Added)]) -> Result<(), String> {
    let stored: Vec<_> = all.iter().map(|(_, added)| added).collect();
    let stored = serde_json::to_vec_pretty(&stored).unwrap_or_default();
    crate::config::write_private(&state.join("agents.json"), &stored).map_err(|error| error.to_string())
}

fn put(state: &Path, added: Added) -> Result<&'static Kind, String> {
    let program = added.command.first().ok_or("say which command runs it")?;
    if find_program(program).is_none() {
        return Err(format!("there is no `{program}` on this computer; install it first"));
    }
    let kind = made(&added).ok_or("say which command runs it")?;
    let mut all = known();
    all.retain(|(_, known)| known.id != added.id);
    all.push((kind, added));
    save(state, &all)?;
    *ALL.write().unwrap_or_else(|broken| broken.into_inner()) = all;
    Ok(kind)
}

pub fn remove(state: &Path, id: &str) -> Result<(), String> {
    let mut all = known();
    let (_, added) = all.iter_mut().find(|(_, added)| added.id == id).ok_or("there is no such agent")?;
    added.removed = true;
    save(state, &all)?;
    *ALL.write().unwrap_or_else(|broken| broken.into_inner()) = all;
    Ok(())
}

/// The words of a line, as a shell would have them. Nothing if it ends in the
/// middle of one, or has more to it than words.
fn words(line: &str) -> Option<Vec<String>> {
    let (mut all, mut word, mut quote, mut is_one) = (Vec::new(), String::new(), None, false);
    for letter in line.trim().chars() {
        match (quote, letter) {
            (Some(open), _) if open == letter => quote = None,
            (Some(_), _) => word.push(letter),
            (None, '"' | '\'') => (quote, is_one) = (Some(letter), true),
            (None, ';' | '&' | '|' | '<' | '>' | '`' | '$' | '\n') => return None,
            (None, _) if letter.is_whitespace() => {
                if !word.is_empty() || std::mem::take(&mut is_one) {
                    all.push(std::mem::take(&mut word));
                }
            }
            (None, _) => word.push(letter),
        }
    }
    if !word.is_empty() || is_one {
        all.push(word);
    }
    quote.is_none().then_some(all).filter(|all| !all.is_empty())
}

pub fn line(command: &[String]) -> String {
    let quoted = |word: &String| if word.contains(char::is_whitespace) { format!("'{word}'") } else { word.clone() };
    command.iter().map(quoted).collect::<Vec<_>>().join(" ")
}

/// One that is not in the registry.
pub fn add_command(state: &Path, typed: &str, name: &str) -> Result<&'static Kind, String> {
    let command = words(typed).ok_or("only a program and what it is given, such as: kimi acp")?;
    let program = Path::new(&command[0]).file_stem().map(|stem| stem.to_string_lossy().into_owned());
    let program = program.unwrap_or_default();
    let name = Some(name.trim()).filter(|name| !name.is_empty()).map_or_else(|| capitalized(&program), str::to_owned);
    let plain = |c: char| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' };
    let base = name.chars().map(plain).collect::<String>().trim_matches('-').to_owned();
    let taken = |id: &String| KINDS.iter().any(|kind| kind.id == id) || is_added(id);
    let ids = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}")));
    let id = ids.into_iter().find(|id| !id.is_empty() && !taken(id)).unwrap_or_default();
    put(state, Added { id, name, command, ..Added::default() })
}

fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// How an entry of the registry is run here, or what it needs first.
fn command_of(entry: &Value) -> Result<Vec<String>, String> {
    let ways = &entry["distribution"];
    let args = |way: &Value| {
        let args = way["args"].as_array().into_iter().flatten();
        args.filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>()
    };
    let package = |way: &Value| string(way, "package").map(str::to_owned);
    if let Some(package) = package(&ways["npx"]) {
        let command = [vec!["npx".into(), "-y".into(), package], args(&ways["npx"])].concat();
        return if find_program("npx").is_some() { Ok(command) } else { Err("Needs Node.js".into()) };
    }
    if let Some(package) = package(&ways["uvx"]) {
        let command = [vec!["uvx".into(), package], args(&ways["uvx"])].concat();
        return if find_program("uvx").is_some() { Ok(command) } else { Err("Needs uv, for Python".into()) };
    }
    let system = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    let here = &ways["binary"][format!("{system}-{}", std::env::consts::ARCH)];
    let program = string(here, "cmd").and_then(|cmd| cmd.rsplit(['/', '\\']).next()).ok_or("Not for this computer")?;
    let program = program.trim_end_matches(".exe").to_owned();
    match find_program(&program) {
        Some(_) => Ok([vec![program], args(here)].concat()),
        None => Err("Has to be installed first".into()),
    }
}

/// What there is to add, for people to choose from.
pub async fn registry() -> Result<Vec<Value>, String> {
    let away = |error: reqwest::Error| format!("the list of agents cannot be read: {error}");
    let http = crate::speech::http().map_err(|error| error.to_string())?;
    let address = std::env::var("TIVE_ACP_REGISTRY").unwrap_or_else(|_| REGISTRY.into());
    let answer = http.get(address).timeout(Duration::from_secs(20)).send().await.map_err(away)?;
    let all: Value = answer.error_for_status().map_err(away)?.json().await.map_err(away)?;
    let all = all["agents"].as_array().cloned().unwrap_or_default();
    let all = all.into_iter().filter(|entry| string(entry, "id").is_some_and(|id| !OURS.contains(&id)));
    let mut listed: Vec<_> = all
        .map(|entry| {
            let command = command_of(&entry);
            let newer = command.as_ref().is_ok_and(|command| is_old(text(&entry, "id"), command));
            let site = string(&entry, "website").or_else(|| string(&entry, "repository"));
            json!({"id": entry["id"], "name": entry["name"], "about": entry["description"], "license": entry["license"],
                "by": entry["authors"][0], "site": site, "runs": command.as_ref().ok().map(|command| line(command)),
                "needs": command.err(), "added": string(&entry, "id").is_some_and(is_added), "newer": newer, "entry": entry})
        })
        .collect();
    // Those that can be added at once come first.
    listed.sort_by_key(|one| (one["needs"].is_string(), text(one, "name").to_lowercase()));
    Ok(listed)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    string(value, key).unwrap_or_default()
}

/// One of the registry, as it was listed to whoever chose it.
pub fn add_listed(state: &Path, entry: &Value) -> Result<&'static Kind, String> {
    let command = command_of(entry)?;
    let ways = &entry["distribution"];
    let env = [&ways["npx"]["env"], &ways["uvx"]["env"]].into_iter().filter_map(Value::as_object).flatten();
    let env = env.filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned()))).collect();
    let id = text(entry, "id").to_owned();
    if id.is_empty() || KINDS.iter().any(|kind| kind.id == id) {
        return Err("that one is here already".into());
    }
    put(state, Added { id, name: text(entry, "name").to_owned(), command, env, removed: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_only_a_program_and_its_words() {
        assert_eq!(words("kimi acp").unwrap(), ["kimi", "acp"]);
        assert_eq!(words(" 'my agent' --name \"a b\" '' ").unwrap(), ["my agent", "--name", "a b", ""]);
        for line in ["", "a; b", "a | b", "a $(b)", "a 'b", "a > b"] {
            assert!(words(line).is_none(), "{line}");
        }
    }

    #[test]
    fn a_package_is_run_by_what_gets_it() {
        let entry = json!({"distribution": {"npx": {"package": "a@1", "args": ["--acp"]}}});
        if find_program("npx").is_some() {
            assert_eq!(line(&command_of(&entry).unwrap()), "npx -y a@1 --acp");
        }
        let nowhere = json!({"distribution": {"binary": {}}});
        assert_eq!(command_of(&nowhere), Err("Not for this computer".into()));
    }
}
