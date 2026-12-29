//! What serves something on this machine, so that a browser can offer it.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

/// Of the system or of apps that nobody opens in a browser.
const HIDDEN: [&str; 12] = [
    "tive-",
    "svchost",
    "System",
    "lsass",
    "ControlCe",
    "rapportd",
    "sharingd",
    "identitys",
    "Tive",
    "adb",
    "qemu-system",
    "netsimd",
];

#[cfg(not(any(target_os = "linux", windows)))]
fn lsof(arguments: &[&str]) -> String {
    let output = Command::new("lsof").args(arguments).stdin(Stdio::null()).stderr(Stdio::null()).output();
    output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default()
}

#[cfg(any(not(any(target_os = "linux", windows)), test))]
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

#[cfg(not(any(target_os = "linux", windows)))]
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

/// Port and process, from `netstat -ano -p TCP`, whose words depend on the language:
/// `  TCP    0.0.0.0:3000    0.0.0.0:0    LISTENING    7`.
#[cfg(any(windows, test))]
fn listening_by_netstat(text: &str) -> BTreeMap<u16, String> {
    let port = |line: &str| {
        let parts: Vec<_> = line.split_whitespace().collect();
        let [_, here, there, _, pid] = parts[..] else { return None };
        // Only what listens has nobody at the other end.
        let is_open = there.ends_with(":0");
        Some((here.rsplit(':').next()?.parse().ok()?, pid.to_owned())).filter(|_| is_open)
    };
    text.lines().filter_map(port).collect()
}

/// Process and its name, from `tasklist /FO CSV /NH`: `"node.exe","7","Console",..`.
#[cfg(any(windows, test))]
fn names_by_tasklist(text: &str) -> HashMap<String, String> {
    let name = |line: &str| {
        let mut parts = line.trim().trim_matches('"').split("\",\"");
        let name = parts.next()?.trim_end_matches(".exe").to_owned();
        Some((parts.next()?.to_owned(), name))
    };
    text.lines().filter_map(name).collect()
}

/// In which folder a process runs is not to be had there.
#[cfg(windows)]
fn ports_and_folders() -> (BTreeMap<u16, (String, String)>, HashMap<String, String>) {
    let run = |program: &str, arguments: &[&str]| {
        let mut command = Command::new(program);
        // Without a window that flashes up.
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let output = command.args(arguments).stdin(Stdio::null()).stderr(Stdio::null()).output();
        output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default()
    };
    let names = names_by_tasklist(&run("tasklist", &["/FO", "CSV", "/NH"]));
    let ports = listening_by_netstat(&run("netstat", &["-ano", "-p", "TCP"])).into_iter();
    let ports = ports.filter_map(|(port, pid)| {
        let name = names.get(&pid)?.clone();
        // What Windows itself listens with is nothing to look at.
        let is_system = port < 1024 && port != 80 && port != 443 || port >= 49152;
        (!is_system).then_some((port, (pid, name)))
    });
    let ports: BTreeMap<_, _> = ports.collect();
    let folder = |(pid, _): &(String, String)| Some((pid.clone(), crate::windows::folder(pid.parse().ok()?)?));
    let folders = ports.values().filter_map(folder).collect();
    (ports, folders)
}

/// What every program in a terminal of ours has in its environment: which one that is.
/// Whether macOS lets us, and with us all agents and terminals, read what it protects:
/// Desktop, Documents, Downloads, other disks. None elsewhere, where nothing is held back.
/// Looking at this one file tells it without a question to the user.
pub fn may_read_all() -> Option<bool> {
    let protected = std::env::home_dir()?.join("Library/Application Support/com.apple.TCC/TCC.db");
    cfg!(target_os = "macos").then(|| std::fs::File::open(protected).is_ok())
}

pub const TERMINAL: &str = "TIVE_TERMINAL";

/// The mark in the environment of processes, by process.
#[cfg(not(any(target_os = "linux", windows)))]
pub fn marks(pids: &[&str]) -> HashMap<String, String> {
    let mut asked = Command::new("ps");
    asked.args(["-Eww", "-o", "pid=,command=", "-p", &pids.join(",")]);
    let output = asked.stdin(Stdio::null()).stderr(Stdio::null()).output();
    let text = output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default();
    let mark = |line: &str| {
        let mut words = line.split_whitespace();
        let pid = words.next()?.to_owned();
        let id = words.find_map(|word| word.strip_prefix(TERMINAL)?.strip_prefix('='))?;
        Some((pid, id.to_owned()))
    };
    text.lines().filter_map(mark).collect()
}

#[cfg(target_os = "linux")]
pub fn marks(pids: &[&str]) -> HashMap<String, String> {
    let mark = |pid: &&str| {
        let held = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
        let held =
            held.split(|byte| *byte == 0).find_map(|one| one.strip_prefix(TERMINAL.as_bytes())?.strip_prefix(b"="));
        Some(((*pid).to_owned(), String::from_utf8_lossy(held?).into_owned()))
    };
    pids.iter().filter_map(mark).collect()
}

#[cfg(windows)]
pub fn marks(pids: &[&str]) -> HashMap<String, String> {
    let mark = |pid: &&str| {
        let environment = crate::windows::environment(pid.parse().ok()?)?;
        let id = environment.iter().find_map(|one| one.strip_prefix(TERMINAL)?.strip_prefix('='))?;
        Some(((*pid).to_owned(), id.to_owned()))
    };
    pids.iter().filter_map(mark).collect()
}

/// The ports that programs in our terminals listen on, by terminal.
pub fn by_terminal() -> HashMap<String, Vec<u16>> {
    let (ports, _) = ports_and_folders();
    let pids: Vec<_> = ports.values().map(|(pid, _)| &**pid).collect();
    let marks = if pids.is_empty() { HashMap::new() } else { marks(&pids) };
    let mut found: HashMap<String, Vec<u16>> = HashMap::new();
    for (port, (pid, _)) in &ports {
        if let Some(id) = marks.get(pid) {
            found.entry(id.clone()).or_default().push(*port);
        }
    }
    found
}

/// Those that run in `folder` first.
pub fn list(folder: &Path) -> Value {
    let (mut ports, folders) = ports_and_folders();
    ports.retain(|_, (_, name)| !HIDDEN.iter().any(|hidden| name.starts_with(hidden)));
    let folder = crate::config::real(&folder).unwrap_or_else(|_| folder.to_owned());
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
    fn windows_says_it_in_two_parts() {
        let text = "\r\nActive Connections\r\n\r\n  Proto  Local Address  Foreign Address  State  PID\r\n\
            \x20 TCP    0.0.0.0:3000    0.0.0.0:0    ABH\u{d6}REN    7\r\n  TCP    127.0.0.1:51000    127.0.0.1:3000    ESTABLISHED    9\r\n";
        assert_eq!(listening_by_netstat(text).into_iter().collect::<Vec<_>>(), [(3000, "7".into())]);
        let names = names_by_tasklist("\"node.exe\",\"7\",\"Console\",\"1\",\"40,000 K\"\r\n");
        assert_eq!(names["7"], "node");
    }

    #[test]
    #[cfg_attr(windows, ignore = "not tried there yet")]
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
