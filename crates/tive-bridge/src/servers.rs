//! What serves something on this machine, so that a browser can offer it.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

/// Of the system or of apps that nobody opens in a browser.
const HIDDEN: [&str; 9] =
    ["ControlCe", "rapportd", "tive-brid", "sharingd", "identitys", "Tive", "adb", "qemu-system", "netsimd"];

fn lsof(arguments: &[&str]) -> String {
    let output = Command::new("lsof").args(arguments).stdin(Stdio::null()).stderr(Stdio::null()).output();
    output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default()
}

/// Port, process and its name, from `lsof -F pcn`: a letter and a value a line.
fn listening(text: &str) -> BTreeMap<u16, (String, String)> {
    let (mut pid, mut name) = ("", "");
    let mut ports = BTreeMap::new();
    for line in text.lines().filter(|line| line.is_char_boundary(1)) {
        match line.split_at(1) {
            ("p", value) => pid = value,
            ("c", value) => name = value,
            ("n", value) => {
                if let Some(port) = value.rsplit(':').next().and_then(|port| port.parse().ok()) {
                    ports.entry(port).or_insert_with(|| (pid.to_owned(), name.to_owned()));
                }
            }
            _ => {}
        }
    }
    ports
}

/// Those that run in `folder` first.
pub fn list(folder: &Path) -> Value {
    let mut ports = listening(&lsof(&["-nP", "-iTCP", "-sTCP:LISTEN", "-F", "pcn"]));
    ports.retain(|_, (_, name)| !HIDDEN.iter().any(|hidden| name.starts_with(hidden)));
    let pids: Vec<_> = ports.values().map(|(pid, _)| &**pid).collect();
    let mut folders = HashMap::new();
    if !pids.is_empty() {
        let text = lsof(&["-a", "-d", "cwd", "-p", &pids.join(","), "-F", "pn"]);
        let mut pid = "";
        for line in text.lines().filter(|line| line.is_char_boundary(1)) {
            match line.split_at(1) {
                ("p", value) => pid = value,
                ("n", value) => drop(folders.insert(pid.to_owned(), value.to_owned())),
                _ => {}
            }
        }
    }
    let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
    let mut servers: Vec<_> = ports
        .into_iter()
        .map(|(port, (pid, name))| {
            (!folders.get(&pid).is_some_and(|at| Path::new(at).starts_with(&folder)), port, name)
        })
        .collect();
    servers.sort();
    let servers = servers.into_iter().map(|(other, port, name)| json!({"port": port, "name": name, "ours": !other}));
    json!({"type": "servers", "servers": servers.collect::<Vec<_>>()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_in_the_folder_is_found() {
        let text = "p12\ncnode\nf20\nn*:3000\nn[::1]:3001\np13\ncpython\nn127.0.0.1:8000\n";
        let ports: Vec<_> = listening(text).into_iter().map(|(port, (_, name))| (port, name)).collect();
        assert_eq!(ports, [(3000, "node".into()), (3001, "node".into()), (8000, "python".into())]);

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let found = list(&std::env::current_dir().unwrap());
        let mut found = found["servers"].as_array().unwrap().iter();
        assert!(found.any(|server| server["port"] == port && server["ours"] == true));
    }
}
