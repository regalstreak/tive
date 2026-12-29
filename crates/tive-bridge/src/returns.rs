//! What comes back after a restart of the computer. Shells do, where they were
//! and below what they had said. Programs only if there is a reason: they were
//! started with `--again`, they said how with `tive again`, they are an agent
//! that can go on in the same conversation, or the user listed them. Twice could
//! do harm, so all others stay ended, and it can be seen beforehand which are which.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What is started again after a restart of the computer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    /// All that may.
    #[default]
    All,
    /// Everything is there with what it had said, and a shell starts once one looks at it.
    Still,
    /// Nothing: the terminals are gone.
    None,
}

/// As the user wants it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Returns {
    pub how: How,
    /// Agents that ran in terminals go on in the same conversation.
    pub agents: bool,
    /// Commands that may start again when they ran in a terminal, word for word.
    pub programs: Vec<String>,
}

impl Default for Returns {
    fn default() -> Self {
        Self { how: How::All, agents: true, programs: Vec::new() }
    }
}

impl Returns {
    /// With what a person changed.
    pub fn read(command: &Value, before: &Self) -> Self {
        let mut returns = before.clone();
        returns.how = serde_json::from_value(command["how"].clone()).unwrap_or(returns.how);
        returns.agents = command["agents"].as_bool().unwrap_or(returns.agents);
        if let Some(programs) = command["programs"].as_array() {
            let lines = programs.iter().filter_map(Value::as_str).map(str::trim).filter(|line| !line.is_empty());
            returns.programs = lines.map(|line| line.chars().take(400).collect()).take(100).collect();
            returns.programs.dedup();
        }
        returns
    }
}

/// How what runs in a shell comes back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Back {
    /// What is typed into the new shell. None if it cannot be told which conversation it was.
    pub command: Option<String>,
    /// `said` by the program itself, or an `agent`.
    pub by: String,
    /// What ran, for the user.
    pub name: String,
}

/// An agent that has a command to go on with a conversation.
struct Known {
    program: &'static str,
    /// Options that are followed by the id of one.
    ids: &'static [&'static str],
    /// How it goes on with a certain one, before its id, and with the last one of a folder.
    resume: &'static str,
    last: &'static str,
    /// Options that it gets again: with a value after them, and without.
    keeps: &'static [&'static str],
    switches: &'static [&'static str],
}

const KNOWN: &[Known] = &[
    Known {
        program: "claude",
        ids: &["--resume", "-r", "--session-id"],
        resume: "--resume",
        last: "--continue",
        keeps: &["--model", "--permission-mode", "--effort", "--settings", "--agent"],
        switches: &["--dangerously-skip-permissions", "--allow-dangerously-skip-permissions"],
    },
    Known {
        program: "codex",
        ids: &["resume"],
        resume: "resume",
        last: "resume --last",
        keeps: &["--model", "-m", "--sandbox", "-s", "--ask-for-approval", "-a", "--profile", "-p"],
        switches: &["--full-auto", "--search", "--dangerously-bypass-approvals-and-sandbox"],
    },
    Known {
        program: "opencode",
        ids: &["--session", "-s"],
        resume: "--session",
        last: "--continue",
        keeps: &["--model", "-m", "--agent"],
        switches: &[],
    },
    Known {
        program: "pi",
        ids: &["--session", "--session-id"],
        resume: "--session",
        last: "--continue",
        keeps: &["--model", "--provider", "--thinking"],
        switches: &[],
    },
];

/// A program in a terminal, as the system lists it.
#[derive(Clone, Debug, PartialEq)]
struct Running {
    pid: String,
    /// How long it has run, in seconds.
    age: u64,
    words: Vec<String>,
}

/// Only what can stand in a command as it is.
fn is_plain(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:@=+[]".contains(c))
}

/// The agent that these are the words of, by its program or by the script that node runs.
fn known(words: &[String]) -> Option<(&'static Known, usize)> {
    let name = |word: &String| {
        let name = word.rsplit('/').next().unwrap_or_default();
        name.trim_end_matches(".js").to_owned()
    };
    let is_runner = words.first().is_some_and(|word| matches!(&*name(word), "node" | "bun" | "deno"));
    let at = usize::from(is_runner);
    let program = name(words.get(at)?);
    KNOWN.iter().find(|known| known.program == program).map(|known| (known, at + 1))
}

/// How an agent goes on: with the conversation it names, the one that is found, or
/// the last of its folder if it is the only one there.
fn goes_on(known: &Known, words: &[String], found: Option<&str>, is_alone: bool) -> Option<String> {
    let after = |option: &&str| {
        let at = words.iter().position(|word| word == option);
        let next = at.and_then(|at| words.get(at + 1)).cloned();
        let joined = words.iter().find_map(|word| word.strip_prefix(option)?.strip_prefix('=')).map(str::to_owned);
        next.or(joined).filter(|value| is_plain(value) && !value.starts_with('-'))
    };
    let named = known.ids.iter().find_map(after);
    let mut line = known.program.to_owned();
    match named.as_deref().or(found).filter(|id| is_plain(id)) {
        Some(id) => line += &format!(" {} {id}", known.resume),
        None if is_alone => line += &format!(" {}", known.last),
        None => return None,
    }
    for option in known.keeps {
        line += &after(option).map(|value| format!(" {option} {value}")).unwrap_or_default();
    }
    for switch in known.switches.iter().filter(|switch| words.iter().any(|word| word == **switch)) {
        line += &format!(" {switch}");
    }
    Some(line)
}

/// `[[days-]hours:]minutes:seconds`, as `ps` says it.
fn seconds(age: &str) -> Option<u64> {
    let (days, rest) = age.split_once('-').unwrap_or(("0", age));
    let clock = rest.split(':').try_fold(0, |all, part| Some(all * 60 + part.parse::<u64>().ok()?))?;
    Some(days.parse::<u64>().ok()? * 24 * 60 * 60 + clock)
}

/// `ps -axo pid=,etime=,command=`: those that are an agent we know.
fn agents(text: &str) -> Vec<Running> {
    let read = |line: &str| {
        let mut words = line.split_whitespace().map(str::to_owned);
        let running = Running { pid: words.next()?, age: seconds(&words.next()?)?, words: words.collect() };
        known(&running.words).map(|_| running)
    };
    text.lines().filter_map(read).collect()
}

/// The conversation that Codex has open, from the file it writes it to.
fn of_codex(files: &str) -> Option<String> {
    let file = files.lines().filter_map(|line| line.strip_prefix('n')).find(|file| file.contains("/rollout-"))?;
    let name = file.rsplit('/').next()?.strip_suffix(".jsonl")?;
    // Its name ends in the id: rollout-2026-01-02T03-04-05-<uuid>.
    name.get(name.len().checked_sub(36)?..).map(str::to_owned)
}

/// The conversation Claude Code wrote to last in a folder since it was started.
fn of_claude(home: &Path, folder: &Path, age: u64) -> Option<String> {
    let slug: String =
        folder.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let files = std::fs::read_dir(home.join(".claude/projects").join(slug)).ok()?;
    let files = files.flatten().filter(|file| file.path().extension().is_some_and(|end| end == "jsonl"));
    let since = std::time::SystemTime::now() - std::time::Duration::from_secs(age + 1);
    let files = files.filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path())));
    // An older one is of another time, and nothing was said in this one yet.
    let newest = files.filter(|(at, _)| *at >= since).max()?;
    Some(newest.1.file_stem()?.to_string_lossy().into_owned())
}

/// The agents that run in terminals of ours now, by terminal.
#[cfg(unix)]
pub fn by_terminal() -> HashMap<String, Back> {
    use std::process::{Command, Stdio};
    let run = |program: &str, words: &[&str]| {
        let output = Command::new(program).args(words).stdin(Stdio::null()).stderr(Stdio::null()).output();
        output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default()
    };
    let all = agents(&run("ps", &["-axo", "pid=,etime=,command="]));
    let pids: Vec<_> = all.iter().map(|one| &*one.pid).collect();
    if pids.is_empty() {
        return HashMap::new();
    }
    let marks = crate::servers::marks(&pids);
    let folder = |pid: &str| -> Option<PathBuf> {
        #[cfg(target_os = "linux")]
        return std::fs::read_link(format!("/proc/{pid}/cwd")).ok();
        #[cfg(not(target_os = "linux"))]
        run("lsof", &["-a", "-d", "cwd", "-p", pid, "-F", "n"])
            .lines()
            .find_map(|line| line.strip_prefix('n').map(PathBuf::from))
    };
    let ours: Vec<_> = all.iter().filter_map(|one| Some((one, marks.get(&one.pid)?, folder(&one.pid)))).collect();
    let home = std::env::home_dir().unwrap_or_default();
    let mut found: HashMap<String, Back> = HashMap::new();
    for (one, terminal, at) in &ours {
        let Some((known, from)) = known(&one.words) else { continue };
        let same = |other: &&(&Running, &String, Option<PathBuf>)| {
            other.1 != *terminal
                && other.2 == *at
                && self::known(&other.0.words).is_some_and(|(it, _)| it.program == known.program)
        };
        let is_alone = at.is_some() && !ours.iter().any(|other| same(&other));
        let conversation = match known.program {
            "codex" => of_codex(&run("lsof", &["-p", &one.pid, "-F", "n"])),
            "claude" if is_alone => at.as_ref().and_then(|at| of_claude(&home, at, one.age)),
            _ => None,
        };
        let words = &one.words[from.min(one.words.len())..];
        let mut command = goes_on(known, words, conversation.as_deref(), is_alone);
        let continues = words.iter().any(|word| matches!(&**word, "--continue" | "-c"));
        if known.program == "claude" && is_alone && conversation.is_none() && !continues {
            // Nobody has said anything in it, so there is nothing to go on with but its options.
            command = command.map(|line| line.replace(" --continue", ""));
        }
        // A launcher and its program are both listed, and say the same.
        let is_better = found.get(*terminal).is_none_or(|before| before.command.is_none());
        if is_better {
            found.insert((*terminal).clone(), Back { command, by: "agent".into(), name: known.program.into() });
        }
    }
    found
}

/// Which program belongs to which terminal is not to be had there.
#[cfg(windows)]
pub fn by_terminal() -> HashMap<String, Back> {
    HashMap::new()
}

/// What will become of a terminal.
#[derive(Clone, Debug, PartialEq)]
pub enum Fate {
    /// A new shell where it was, once someone looks at it.
    Shell(&'static str),
    /// This, typed into a new shell, and why.
    Types(String, &'static str),
    /// The command it was made for.
    Runs(String),
    /// Only what it had said.
    Text(&'static str),
    Gone(&'static str),
}

/// What there is to know of a terminal for that.
pub struct Was<'a> {
    /// Its own command, whether it has ended, and whether it was started with `--again`.
    pub job: Option<(&'a str, bool, bool)>,
    /// Only shows what an agent does in the background.
    pub follows: bool,
    pub back: Option<&'a Back>,
    /// What the shell says it runs now.
    pub runs: Option<&'a str>,
    pub is_trusted: bool,
}

pub fn fate(was: &Was, returns: &Returns) -> Fate {
    if was.follows {
        return Fate::Gone("it belongs to an agent, and ends with it");
    }
    if returns.how == How::None {
        return Fate::Gone("you want to start empty");
    }
    let still = returns.how == How::Still;
    if let Some((command, has_ended, again)) = was.job {
        return match () {
            () if has_ended => Fate::Text("it has ended already"),
            () if !again => Fate::Text("it was not started with --again, and twice could do harm"),
            () if !was.is_trusted => Fate::Text("its folder is not trusted"),
            () if still => Fate::Text("you want nothing to start by itself"),
            () => Fate::Runs(command.to_owned()),
        };
    }
    let listed = was.runs.and_then(|runs| returns.programs.iter().find(|line| line.trim() == runs.trim()));
    let (command, why) = match (was.back, listed) {
        (Some(back), _) if back.by == "said" => (back.command.clone(), "it said so itself"),
        (_, Some(line)) => (Some(line.clone()), "it is in your list"),
        (Some(_), None) if !returns.agents => return Fate::Shell("you do not want agents to go on by themselves"),
        (Some(back), None) => match &back.command {
            Some(command) => (Some(command.clone()), "it goes on in the same conversation"),
            None => {
                return Fate::Shell(
                    "several of the same agent ran in that folder, so which conversation it had is not known",
                );
            }
        },
        (None, None) if was.runs.is_some() => return Fate::Shell("what runs in it is not in your list"),
        (None, None) => return Fate::Shell("nothing runs in it"),
    };
    match command {
        Some(_) if still => Fate::Shell("you want nothing to start by itself"),
        Some(_) if !was.is_trusted => Fate::Shell("its folder is not trusted"),
        Some(command) => Fate::Types(command, why),
        None => Fate::Shell("nothing runs in it"),
    }
}

impl Fate {
    pub fn wire(&self) -> Value {
        match self {
            Fate::Shell(why) => json!({"comes": "shell", "why": why}),
            Fate::Types(command, why) => json!({"comes": "program", "command": command, "why": why}),
            Fate::Runs(command) => {
                json!({"comes": "program", "command": command, "why": "it was started with --again"})
            }
            Fate::Text(why) => json!({"comes": "text", "why": why}),
            Fate::Gone(why) => json!({"comes": "gone", "why": why}),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    fn on(line: &str, found: Option<&str>, is_alone: bool) -> Option<String> {
        let words = words(line);
        let (known, from) = known(&words)?;
        goes_on(known, &words[from..], found, is_alone)
    }

    #[test]
    fn an_agent_goes_on_with_its_conversation_and_its_options() {
        assert_eq!(
            on("claude --model opus fix the bug", Some("abc"), true).as_deref(),
            Some("claude --resume abc --model opus")
        );
        assert_eq!(
            on("/opt/bin/claude --resume=x-1 --dangerously-skip-permissions", None, false).as_deref(),
            Some("claude --resume x-1 --dangerously-skip-permissions")
        );
        assert_eq!(
            on("node /usr/lib/bin/codex resume 12-ab -m gpt", None, false).as_deref(),
            Some("codex resume 12-ab -m gpt")
        );
        assert_eq!(on("pi", None, true).as_deref(), Some("pi --continue"));
        // Nobody can tell which of two it was.
        assert_eq!(on("opencode", None, false), None);
        assert_eq!(on("vim claude", None, true), None);
        // What could be more than a word is left out.
        assert_eq!(on("claude --model $(rm) --resume a;b", None, true).as_deref(), Some("claude --continue"));
    }

    #[test]
    fn the_files_of_agents_say_which_conversation_it_is() {
        let id = "01234567-89ab-cdef-0123-456789abcdef";
        let files =
            format!("p1\nn/dev/ttys1\nn/Users/a/.codex/sessions/2026/01/02/rollout-2026-01-02T03-04-05-{id}.jsonl\n");
        assert_eq!(of_codex(&files).as_deref(), Some(id));
        assert_eq!(agents("  12 01:02 claude\n 13 03:04 /bin/zsh -l\n 14 2-01:00:01 node /x/pi\n").len(), 2);
        assert_eq!([seconds("01:02"), seconds("2-01:00:01"), seconds("x")], [Some(62), Some(176_401), None]);
    }

    #[test]
    fn only_what_has_a_reason_starts_again() {
        let returns = Returns { programs: vec!["npm run dev".into()], ..Returns::default() };
        let was = |runs| Was { job: None, follows: false, back: None, runs, is_trusted: true };
        assert_eq!(fate(&was(Some("npm run dev")), &returns), Fate::Types("npm run dev".into(), "it is in your list"));
        // Whatever is printed can claim to be a command, so only the very same one counts.
        assert!(matches!(fate(&was(Some("npm run dev; rm -rf x")), &returns), Fate::Shell(_)));
        assert!(matches!(fate(&was(None), &returns), Fate::Shell(_)));
        let foreign = Was { is_trusted: false, ..was(Some("npm run dev")) };
        assert_eq!(fate(&foreign, &returns), Fate::Shell("its folder is not trusted"));
        let still = Returns { how: How::Still, ..returns.clone() };
        assert!(matches!(fate(&was(Some("npm run dev")), &still), Fate::Shell(_)));
        let job = |again| Was { job: Some(("make", false, again)), ..was(None) };
        assert_eq!(fate(&job(true), &returns), Fate::Runs("make".into()));
        assert!(matches!(fate(&job(false), &returns), Fate::Text(_)));
        let back = Back { command: Some("claude --resume a".into()), by: "agent".into(), name: "claude".into() };
        let agent = Was { back: Some(&back), ..was(Some("claude")) };
        assert!(matches!(fate(&agent, &returns), Fate::Types(..)));
        assert!(matches!(fate(&agent, &Returns { agents: false, ..returns }), Fate::Shell(_)));
        assert!(matches!(fate(&agent, &Returns { how: How::None, ..Returns::default() }), Fate::Gone(_)));
    }
}
