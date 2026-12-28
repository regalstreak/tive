//! Updates of the agents, each by its own command. Chats that run keep the
//! version they started with; the next message of a new one uses the new one.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Msg, State, string, text_of, translate};

/// A download on a slow line takes a while.
const LONGEST: Duration = Duration::from_secs(8 * 60);

/// What each has to update itself. Those not in here are updated as they were installed.
fn updater(agent: &str) -> Option<&'static [&'static str]> {
    Some(match agent {
        "claude" | "codex" | "cursor" | "antigravity" | "copilot" => &["update"],
        "opencode" => &["upgrade"],
        "pi" => &["update", "self"],
        _ => return None,
    })
}

async fn run(program: &Path, args: &[&str], longest: Duration) -> Result<String, String> {
    let mut command = tokio::process::Command::new(program);
    command.args(args).stdin(Stdio::null()).kill_on_drop(true).env_remove("PI_TOKEN").env_remove("TIVECODE_LIVE_TOKEN");
    // Nobody is there to answer.
    command.env("CI", "1").env("NO_COLOR", "1");
    let Ok(ended) = tokio::time::timeout(longest, command.output()).await else {
        return Err("it took too long".into());
    };
    let ended = ended.map_err(|error| error.to_string())?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
    if ended.status.success() {
        return Ok(text(&ended.stdout));
    }
    let said = [text(&ended.stderr), text(&ended.stdout)].into_iter().find(|said| !said.is_empty());
    let last = said.as_deref().and_then(|said| said.lines().rfind(|line| !line.trim().is_empty())).map(str::to_owned);
    Err(last.unwrap_or_else(|| "it failed, and does not say why".into()))
}

/// The number in what `--version` says.
fn version(said: &str) -> Option<String> {
    let is_number = |word: &&str| word.starts_with(|c: char| c.is_ascii_digit()) && word.contains('.');
    let words =
        said.split(|c: char| c.is_whitespace() || c == '(' || c == ',').map(|word| word.trim_start_matches('v'));
    words.into_iter().find(is_number).map(str::to_owned)
}

async fn update(program: PathBuf, args: &'static [&'static str]) -> Value {
    let short = Duration::from_secs(20);
    let ask = async |program: &Path| run(program, &["--version"], short).await.ok().as_deref().and_then(version);
    let before = ask(&program).await;
    if let Err(why) = run(&program, args, LONGEST).await {
        return json!({"state": "failed", "version": before, "note": why});
    }
    let after = ask(&program).await;
    let state = if before == after { "current" } else { "updated" };
    json!({"state": state, "version": after, "before": before})
}

impl State {
    /// `agents_update {agents?}`: all of them, or these. How it goes is told to all devices.
    pub(super) fn update_command(&mut self, conn: u64, command: &Value) -> bool {
        if text_of(command, "type") != "agents_update" {
            return false;
        }
        let wanted: Vec<_> = command["agents"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let known = self.programs.iter().filter(|(id, _)| wanted.is_empty() || wanted.contains(id));
        let known: Vec<_> = known.map(|(id, program)| (*id, program.clone())).collect();
        if known.is_empty() {
            let why = json!({"type": "error", "cmd": "agents_update", "id": command["id"], "message": "that agent is not installed"});
            self.send(conn, &why);
            return true;
        }
        for (agent, program) in known {
            if self.updates.get(agent).is_some_and(|update| update["state"] == "running") {
                continue;
            }
            let Some(args) = updater(agent) else {
                self.updates.insert(agent, json!({"state": "by hand", "note": "Update it as you installed it"}));
                continue;
            };
            self.updates.insert(agent, json!({"state": "running"}));
            let hub = self.hub.clone();
            tokio::spawn(async move {
                let ended = update(program, args).await;
                hub.send(Msg::Updated { agent, ended });
            });
        }
        self.broadcast(&self.updates_wire());
        true
    }

    pub(super) fn updated(&mut self, agent: &'static str, ended: Value) {
        if ended["state"] == "updated" {
            // What it offers may be new as well.
            self.to_probe.push(agent);
            self.probe_next();
        }
        crate::log!("update of {agent}: {ended}");
        self.updates.insert(agent, ended);
        self.broadcast(&self.updates_wire());
    }

    pub(super) fn updates_wire(&self) -> Value {
        let all = self.updates.iter().map(|(agent, update)| {
            let mut one = update.clone();
            (one["agent"], one["name"]) = ((*agent).into(), translate::kind(agent).name.into());
            one["says"] = match text_of(update, "state") {
                "running" => "Updating…".into(),
                "updated" => format!("Updated to {}", string(update, "version").unwrap_or("the latest")).into(),
                "current" => "Up to date".into(),
                _ => string(update, "note").unwrap_or_default().into(),
            };
            one
        });
        json!({"type": "agents_update", "updates": all.collect::<Vec<_>>()})
    }
}

#[cfg(test)]
mod tests {
    use super::version;

    #[test]
    fn versions_are_found_in_what_agents_say() {
        assert_eq!(version("2.1.358 (Claude Code)").as_deref(), Some("2.1.358"));
        assert_eq!(version("codex-cli 0.169.0").as_deref(), Some("0.169.0"));
        assert_eq!(version("tool v1.2.3, built today").as_deref(), Some("1.2.3"));
        assert_eq!(version("no idea"), None);
    }
}
