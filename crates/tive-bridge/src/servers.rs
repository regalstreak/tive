//! What serves something on this machine, so that a browser can offer it.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

/// Of the system or of apps that nobody opens in a browser.
const HIDDEN: [&str; 9] =
    ["ControlCe", "rapportd", "tive-brid", "sharingd", "identitys", "Tive", "adb", "qemu-system", "netsimd"];

#[cfg(not(target_os = "linux"))]
fn lsof(arguments: &[&str]) -> String {
    let output = Command::new("lsof").args(arguments).stdin(Stdio::null()).stderr(Stdio::null()).output();
    output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default()
}

#[cfg(any(not(target_os = "linux"), test))]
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

#[cfg(not(target_os = "linux"))]
fn ports_and_folders() -> (BTreeMap<u16, (String, String)>, HashMap<String, String>) {
    let ports = listening(&lsof(&["-nP", "-iTCP", "-sTCP:LISTEN", "-F", "pcn"]));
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
    (ports, folders)
}

/// Port, process and its name, from `ss -ltnpH`, which most Linux systems have
/// rather than `lsof`: `LISTEN 0 511 *:3000 *:* users:(("node",pid=7,fd=21))`.
#[cfg(any(target_os = "linux", test))]
fn listening_by_ss(text: &str) -> BTreeMap<u16, (String, String)> {
    let port = |line: &str| {
        let port = line.split_whitespace().nth(3)?.rsplit(':').next()?.parse().ok()?;
        let (name, rest) = line.split_once("((\"")?.1.split_once('"')?;
        let pid = rest.split_once("pid=")?.1.split(',').next()?;
        Some((port, (pid.to_owned(), name.to_owned())))
    };
    text.lines().filter_map(port).collect()
}

#[cfg(target_os = "linux")]
fn ports_and_folders() -> (BTreeMap<u16, (String, String)>, HashMap<String, String>) {
    let output = Command::new("ss").arg("-ltnpH").stdin(Stdio::null()).stderr(Stdio::null()).output();
    let ports = listening_by_ss(&output.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default());
    let folder = |pid: &String| Some((pid.clone(), std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?));
    let folders = ports.values().filter_map(|(pid, _)| folder(pid));
    let folders = folders.map(|(pid, folder)| (pid, folder.to_string_lossy().into_owned())).collect();
    (ports, folders)
}

/// Those that run in `folder` first.
pub fn list(folder: &Path) -> Value {
    let (mut ports, folders) = ports_and_folders();
    ports.retain(|_, (_, name)| !HIDDEN.iter().any(|hidden| name.starts_with(hidden)));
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
    fn ss_says_the_same_as_lsof() {
        let text = "LISTEN 0 511 *:3000 *:* users:((\"node\",pid=7,fd=21))\nLISTEN 0 5 127.0.0.1:22 0.0.0.0:*\n";
        let ports: Vec<_> = listening_by_ss(text).into_iter().collect();
        assert_eq!(ports, [(3000, ("7".into(), "node".into()))]);
    }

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
