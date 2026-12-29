//! How much memory what runs in a block takes, with everything it started. Each
//! program of ours has in its environment which chat or terminal it belongs to,
//! and what it starts inherits that. Nothing of the environment is kept.

use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cost {
    /// In bytes.
    pub memory: u64,
    pub programs: usize,
}

/// The block that a program belongs to, from its environment: a terminal before the
/// chat that started that. None for a program of another bridge.
fn owner<'a>(environment: impl Iterator<Item = &'a str> + Clone, home: &str) -> Option<&'a str> {
    let of = |name: &str| {
        // It comes after the arguments, which could say anything, so the last one counts.
        let values = environment.clone().filter_map(|one| one.split_once('=')).filter(|(key, _)| *key == name);
        values.last().map(|(_, value)| value).filter(|value| !value.is_empty())
    };
    if of("TIVE_HOME") != Some(home) {
        return None;
    }
    of(crate::servers::TERMINAL).or_else(|| of("TIVE_CHAT")).filter(|id| *id != crate::translate::SHARED)
}

fn add(all: &mut BTreeMap<String, Cost>, id: &str, memory: u64) {
    let cost = all.entry(id.to_owned()).or_default();
    cost.memory += memory;
    cost.programs += 1;
}

/// `ps -Eww -axo pid=,rss=,command=`, where the environment follows the command.
#[cfg(any(not(any(target_os = "linux", windows)), test))]
fn read(text: &str, home: &str) -> BTreeMap<String, Cost> {
    let mut all = BTreeMap::new();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        let (Some(_), Some(size)) = (words.next(), words.next().and_then(|size| size.parse::<u64>().ok())) else {
            continue;
        };
        if let Some(id) = owner(words, home) {
            add(&mut all, id, size << 10);
        }
    }
    all
}

/// By the id of the block.
#[cfg(not(any(target_os = "linux", windows)))]
pub fn all(home: &Path) -> BTreeMap<String, Cost> {
    let asked = std::process::Command::new("ps")
        .args(["-Eww", "-axo", "pid=,rss=,command="])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let said = asked.map(|asked| String::from_utf8_lossy(&asked.stdout).into_owned()).unwrap_or_default();
    read(&said, &home.to_string_lossy())
}

#[cfg(target_os = "linux")]
pub fn all(home: &Path) -> BTreeMap<String, Cost> {
    let mut all = BTreeMap::new();
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let folder = entry.path();
        let Ok(environment) = std::fs::read(folder.join("environ")) else { continue };
        let environment = String::from_utf8_lossy(&environment).into_owned();
        let Some(id) = owner(environment.split('\0'), &home.to_string_lossy()) else { continue };
        let status = std::fs::read_to_string(folder.join("status")).unwrap_or_default();
        let size = status.lines().find_map(|line| line.strip_prefix("VmRSS:")?.split_whitespace().next()?.parse().ok());
        add(&mut all, id, size.unwrap_or(0u64) << 10);
    }
    all
}

#[cfg(windows)]
pub fn all(home: &Path) -> BTreeMap<String, Cost> {
    let mut all = BTreeMap::new();
    for (environment, memory) in crate::windows::programs() {
        if let Some(id) = owner(environment.iter().map(String::as_str), &home.to_string_lossy()) {
            add(&mut all, id, memory);
        }
    }
    all
}

/// `1.4 GB`, or `230 MB`.
pub fn said(bytes: u64) -> String {
    const MB: f64 = 1024. * 1024.;
    let size = bytes as f64 / MB;
    if size >= 1000. { format!("{:.1} GB", size / 1024.) } else { format!("{size:.0} MB") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_program_started_counts_for_its_block() {
        let text = "  1 1024 /bin/zsh -l HOME=/a TIVE_HOME=/s TIVE_TERMINAL=t1 X=y\n\
            2 2048 node server.js TIVE_CHAT=c1 TIVE_HOME=/s TIVE_TERMINAL=t1\n\
            3 512 claude TIVE_CHAT=c1 TIVE_HOME=/s\n\
            4 999 other TIVE_CHAT=c1 TIVE_HOME=/elsewhere\n 5 7 plain\n\
            6 1 fake TIVE_TERMINAL=t9 TIVE_HOME=/s TIVE_TERMINAL=t1\n";
        let all = read(text, "/s");
        assert_eq!(all.keys().collect::<Vec<_>>(), ["c1", "t1"]);
        assert_eq!(all["t1"], Cost { memory: 3073 << 10, programs: 3 });
        assert_eq!(all["c1"].memory, 512 << 10);
        assert_eq!([said(230 << 20), said(1434 << 20)], ["230 MB", "1.4 GB"]);
    }
}
