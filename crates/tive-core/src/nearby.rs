//! Computers that could be added: those the user gave a name in the settings of
//! ssh, and those of their Tailscale network. Only looked at, when someone asks.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::ssh::Place;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Near {
    /// What `ssh` takes.
    pub address: String,
    pub name: String,
    /// `ssh` or `tailscale`.
    pub from: &'static str,
    /// None if nobody knows.
    pub is_on: Option<bool>,
}

/// The settings of the `ssh` that is used here.
fn settings() -> PathBuf {
    let given = std::env::var("TIVE_SSH").unwrap_or_default();
    let mut words = given.split_whitespace().skip_while(|word| *word != "-F").skip(1);
    let usual = || std::env::home_dir().unwrap_or_default().join(".ssh/config");
    words.next().map_or_else(usual, PathBuf::from)
}

/// The names in it, and in the files that it takes in. Patterns are no computers.
fn named(settings: &Path, depth: usize) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(settings) else { return Vec::new() };
    let mut names = Vec::new();
    for line in text.lines().map(str::trim) {
        let mut words = line.split([' ', '\t', '=']).filter(|word| !word.is_empty());
        let key = words.next().unwrap_or_default().to_lowercase();
        if key == "host" {
            let is_name = |word: &&str| !word.contains(['*', '?', '!', '"']);
            names.extend(words.filter(is_name).map(str::to_owned));
        } else if key == "include" && depth < 4 {
            for file in words {
                let home = std::env::home_dir().unwrap_or_default();
                let file = match file.strip_prefix("~/") {
                    Some(rest) => home.join(rest),
                    None => settings.parent().unwrap_or(settings).join(file),
                };
                names.extend(matching(&file).iter().flat_map(|file| named(file, depth + 1)));
            }
        }
    }
    names
}

/// `config.d/*` is all files of that folder; more is not understood.
fn matching(file: &Path) -> Vec<PathBuf> {
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let Some((start, end)) = name.split_once('*') else { return vec![file.to_owned()] };
    let all = file.parent().and_then(|folder| std::fs::read_dir(folder).ok()).into_iter().flatten().flatten();
    let fits = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        path.is_file() && !name.starts_with('.') && name.starts_with(start) && name.ends_with(end)
    };
    let mut all: Vec<_> = all.map(|entry| entry.path()).filter(fits).collect();
    all.sort();
    all
}

/// The others of a network, from what `tailscale status --json` says. Phones have no `ssh`.
fn in_network(status: &Value) -> Vec<Near> {
    let peers = status["Peer"].as_object().into_iter().flat_map(|peers| peers.values());
    let mut all: Vec<_> = peers
        .filter(|peer| !["iOS", "android", "tvOS"].contains(&peer["OS"].as_str().unwrap_or_default()))
        .filter(|peer| peer["ShareeNode"] != true)
        .filter_map(|peer| {
            let address = peer["DNSName"].as_str()?.trim_end_matches('.').to_owned();
            let name = address.split('.').next()?.to_owned();
            Some(Near { address, name, from: "tailscale", is_on: peer["Online"].as_bool() })
        })
        .filter(|near| !near.name.is_empty())
        .collect();
    all.sort_by(|a, b| (b.is_on, &a.name).cmp(&(a.is_on, &b.name)));
    all
}

fn tailscale() -> Vec<Near> {
    let app = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";
    for program in ["tailscale", app] {
        let mut command = Command::new(program);
        // The app of the Mac is its command as well, if it is told so.
        command.args(["status", "--json"]).env("TAILSCALE_BE_CLI", "1").stdin(std::process::Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        if let Ok(ran) = command.output() {
            return in_network(&serde_json::from_slice(&ran.stdout).unwrap_or_default());
        }
    }
    Vec::new()
}

/// All of them, each once, but for services such as GitHub that are no computers of one's own.
pub fn all() -> Vec<Near> {
    let mut all: Vec<Near> = Vec::new();
    let services = ["github.com", "gitlab.com", "bitbucket.org", "ssh.dev.azure.com", "codeberg.org"];
    let ours = named(&settings(), 0).into_iter().filter(|name| !services.contains(&&*name.to_lowercase()));
    let ours = ours.map(|name| Near { address: name.clone(), name, from: "ssh", is_on: None });
    for near in ours.chain(tailscale()) {
        if Place::parse(&near.address).is_some() && !all.iter().any(|one| one.name == near.name) {
            all.push(near);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn names_are_read_from_the_settings_of_ssh() {
        let folder = std::env::temp_dir().join(format!("tive-near-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(folder.join("more.d")).unwrap();
        std::fs::write(folder.join("more.d/a.conf"), "Host inner\n  User x\n").unwrap();
        let text = "Include more.d/*.conf\nHost mini build-1\n  HostName 10.0.0.7\nhost=pi\nHost *.example.com !x *\n#Host no\n";
        std::fs::write(folder.join("config"), text).unwrap();
        assert_eq!(named(&folder.join("config"), 0), ["inner", "mini", "build-1", "pi"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_network_has_computers_and_phones() {
        let peer = |name: &str, os: &str, on: bool| json!({"DNSName": format!("{name}.tail1.ts.net."), "OS": os, "Online": on});
        let status = json!({"Peer": {"a": peer("old", "linux", false), "b": peer("pixel", "android", true),
            "c": peer("mini", "macOS", true), "d": {"OS": "linux"}}});
        let found: Vec<_> = in_network(&status).into_iter().map(|near| (near.address, near.is_on)).collect();
        assert_eq!(found, [("mini.tail1.ts.net".into(), Some(true)), ("old.tail1.ts.net".into(), Some(false))]);
        assert!(in_network(&Value::Null).is_empty());
    }
}
