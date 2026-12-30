//! Programs that an agent left running: started in the background of its shell, which has
//! ended since. They have the mark of the chat in their environment (`TIVE_CHAT`), and no
//! parent any more. What runs in a terminal of ours is not among them, nor is the agent.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const CHAT: &str = "TIVE_CHAT=";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Left {
    pub pid: i32,
    /// As it was started.
    pub command: String,
    /// Where its output goes, if that is a file.
    pub output: Option<PathBuf>,
}

/// A process as the system lists it.
#[derive(Debug, PartialEq)]
pub struct Process<'a> {
    pub pid: i32,
    pub parent: i32,
    /// The command, and what is in its environment.
    pub text: &'a str,
}

pub fn processes(listed: &str) -> impl Iterator<Item = Process<'_>> {
    listed.lines().filter_map(|line| {
        let (pid, rest) = line.trim_start().split_once(char::is_whitespace)?;
        let (parent, text) = rest.trim_start().split_once(char::is_whitespace)?;
        Some(Process { pid: pid.parse().ok()?, parent: parent.parse().ok()?, text })
    })
}

/// Whether a command is one that belongs to the agent or to us, rather than to its work.
fn is_ours(command: &str, agent: &str) -> bool {
    let program = command.split_whitespace().next().unwrap_or_default();
    let name = program.rsplit('/').next().unwrap_or_default();
    // Scripts of npm are run by node, with the agent as their first word.
    let first = command.split_whitespace().nth(1).unwrap_or_default().rsplit('/').next().unwrap_or_default();
    [name, first].iter().any(|word| *word == agent || word.starts_with("tive"))
}

#[cfg(target_os = "macos")]
pub mod system {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    fn run(program: &str, args: &[&str]) -> String {
        let ran = Command::new(program).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output();
        ran.map(|ran| String::from_utf8_lossy(&ran.stdout).into_owned()).unwrap_or_default()
    }

    /// All of the user, with their environment behind the command.
    pub fn listed() -> String {
        run("/bin/ps", &["-xEww", "-o", "pid=,ppid=,command="])
    }

    pub fn commands(pids: &[i32]) -> HashMap<i32, String> {
        let pids: Vec<_> = pids.iter().map(i32::to_string).collect();
        let text = run("/bin/ps", &["-ww", "-o", "pid=,command=", "-p", &pids.join(",")]);
        let one = |line: &str| {
            let (pid, command) = line.trim_start().split_once(char::is_whitespace)?;
            Some((pid.parse().ok()?, command.trim().to_owned()))
        };
        text.lines().filter_map(one).collect()
    }

    pub fn output(pid: i32) -> Option<PathBuf> {
        let text = run("/usr/sbin/lsof", &["-a", "-p", &pid.to_string(), "-d", "1", "-F", "tn"]);
        let of = |letter: char| text.lines().find_map(|line| line.strip_prefix(letter));
        (of('t') == Some("REG")).then(|| of('n').map(PathBuf::from)).flatten()
    }

    pub fn is_lost(parent: i32) -> bool {
        parent == 1
    }
}

#[cfg(target_os = "linux")]
pub mod system {
    use std::collections::HashMap;
    use std::path::PathBuf;

    fn text(pid: i32, what: &str) -> String {
        let raw = std::fs::read(format!("/proc/{pid}/{what}")).unwrap_or_default();
        String::from_utf8_lossy(&raw).trim_end_matches('\0').replace('\0', " ")
    }

    fn parent(pid: i32) -> Option<i32> {
        // The name in it can have spaces and brackets.
        text(pid, "stat").rsplit_once(") ")?.1.split(' ').nth(1)?.parse().ok()
    }

    pub fn listed() -> String {
        let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
        let pids = all.filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok());
        let line = |pid: i32| {
            let env = text(pid, "environ").replace('\n', " ");
            Some(format!("{pid} {} {} {env}\n", parent(pid)?, text(pid, "cmdline").replace('\n', " ")))
        };
        pids.filter_map(line).collect()
    }

    pub fn commands(pids: &[i32]) -> HashMap<i32, String> {
        pids.iter().map(|pid| (*pid, text(*pid, "cmdline"))).filter(|(_, command)| !command.is_empty()).collect()
    }

    pub fn output(pid: i32) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{pid}/fd/1")).ok().filter(|path| path.is_file())
    }

    /// The one that takes them in there is mostly that of the user, and not the first.
    pub fn is_lost(parent: i32) -> bool {
        parent == 1 || text(parent, "comm").trim() == "systemd"
    }
}

/// Windows does not tell what is in the environment of others.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub mod system {
    use std::collections::HashMap;
    use std::path::PathBuf;

    pub fn listed() -> String {
        String::new()
    }

    pub fn commands(_: &[i32]) -> HashMap<i32, String> {
        HashMap::new()
    }

    pub fn output(_: i32) -> Option<PathBuf> {
        None
    }

    pub fn is_lost(_: i32) -> bool {
        false
    }
}

/// What a chat left running, whose agent is the program of that name.
pub fn by(sid: &str, agent: &str) -> Vec<Left> {
    let listed = system::listed();
    let mark = format!(" {CHAT}{sid}");
    let is_marked = |text: &str| {
        let has = |mark: &str| {
            text.match_indices(mark)
                .any(|(at, _)| text[at + mark.len()..].chars().next().is_none_or(char::is_whitespace))
        };
        has(&mark) && !text.contains(&format!(" {}=", crate::servers::TERMINAL))
    };
    let marked: Vec<_> = processes(&listed).filter(|one| is_marked(one.text) && system::is_lost(one.parent)).collect();
    if marked.is_empty() {
        return Vec::new();
    }
    let commands: HashMap<_, _> = system::commands(&marked.iter().map(|one| one.pid).collect::<Vec<_>>());
    let left = marked.into_iter().filter_map(|one| {
        let command = commands.get(&one.pid).filter(|command| !is_ours(command, agent))?;
        Some(Left { pid: one.pid, command: command.clone(), output: system::output(one.pid) })
    });
    left.collect()
}

impl Left {
    /// The command without the folder of its program, which can be long.
    pub fn name(&self) -> String {
        let (program, rest) = self.command.split_once(' ').unwrap_or((&self.command, ""));
        let program = program.rsplit('/').next().unwrap_or(program);
        format!("{program} {rest}").trim_end().chars().take(60).collect()
    }
}

/// Whether it still is the one it was: numbers are used again.
pub fn is_there(left: &Left) -> bool {
    system::commands(&[left.pid]).get(&left.pid) == Some(&left.command)
}

/// Ends it, and what it started if it leads a group of its own.
pub fn end(left: &Left) {
    if !is_there(left) {
        return;
    }
    #[cfg(unix)]
    // SAFETY: only sends a signal, to a process that was just seen to be the one.
    unsafe {
        let leads = libc::getpgid(left.pid) == left.pid;
        libc::kill(if leads { -left.pid } else { left.pid }, libc::SIGTERM);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processes_are_read_and_the_agent_is_none_of_them() {
        let all: Vec<_> = processes("    1     0 /sbin/launchd\n  812     1 node server.js A=b\nnonsense\n").collect();
        assert_eq!(all[1], Process { pid: 812, parent: 1, text: "node server.js A=b" });
        assert_eq!(all.len(), 2);
        assert!(is_ours("/x/bin/claude --resume a", "claude") && is_ours("node /x/bin/codex app-server", "codex"));
        assert!(is_ours("/x/.tivecode/bin/tive mcp", "pi") && !is_ours("node server.js", "claude"));
    }
}
