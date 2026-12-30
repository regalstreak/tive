//! Whether a yes comes from the user. The token lets every program of the user in, agents too, as they can
//! read the file it is in. So for what only the user may say, it counts which program is at the other end of
//! the connection: an app, a `tive` that a person typed, or something that an agent started.
//!
//! This stops an agent that helps itself, and pages that talk one into it. It is no wall: all of them run as the
//! same user, and `SECURITY.md` says what gets around it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::left::{Process, processes};

/// For tests: `any` lets every program say yes. Else, with `;` between them: `below=PID`, where looking for
/// agents ends, and names of programs that count as the app.
const TESTS: &str = "TIVE_HANDS";
const APPS: [&str; 6] = ["Tive", "Tive.exe", "tive-app", "tive-app.exe", "tivecode", "tivecode.exe"];
const COMMANDS: [&str; 4] = ["tive-bridge", "tive-bridge.exe", "tive", "tive.exe"];
/// As they are called when the user starts them without us.
const AGENTS: [&str; 8] = ["claude", "codex", "opencode", "cursor-agent", "gemini", "copilot", "agy", "pi"];

/// Who is at the other end.
#[derive(Clone, Debug, PartialEq)]
pub enum Hands {
    /// An app with a window, for whoever sits there, or somebody on another computer by `ssh`.
    App,
    /// A `tive` that no agent started.
    Person,
    /// Started by an agent, and in which chat of ours, if that is known.
    Agent(Option<String>),
    /// An app that is told by its environment which keys to press.
    Driven,
    /// Some other program with the token, an agent that the user started without us, or one that could not
    /// be found.
    Other,
}

/// What it takes for a command to be done.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Needs {
    /// A yes to a question, or more than was allowed before: the user, in an app.
    App,
    /// Who comes in and what is set up: also a person who types it.
    Person,
    /// What an app does for the hand at the mouse. An agent has other ways for it, which ask.
    NoAgent,
    /// It is asked about in the chat of an agent, so that has to be the one it is.
    ItsChat,
}

/// None for all that needs nothing.
pub fn needs(command: &Value) -> Option<Needs> {
    let is_full = |access: &Value| access == "full";
    Some(match command["type"].as_str()? {
        "ui_response" | "notice_answer" | "secret_give" | "set_access" | "opener_set" => Needs::App,
        "plugin_set" if command["allowed"] == true || command["on"] == true => Needs::App,
        "new" if is_full(&command["access"]) => Needs::App,
        "pair" | "device_rights" | "remove_device" | "guest_add" | "guest_remove" => Needs::Person,
        "settings_set" | "returns_set" | "costs_set" | "kit_set" | "skill_set" => Needs::Person,
        "account_add" | "account_login" | "account_remove" | "account_use" => Needs::Person,
        "agent_add" | "agent_remove" => Needs::Person,
        "setup" if command["on"].is_boolean() => Needs::Person,
        "chat_take" if is_full(&command["chat"]["access"]) => Needs::Person,
        "terminal_input" | "page_input" | "page_point" => Needs::NoAgent,
        "terminal_type" | "terminal_again" | "terminal_new" | "block_tell" | "block_open" | "block_call"
        | "tab_use" | "action" | "browser" | "computer_ask" | "start_beside" => Needs::ItsChat,
        "secret_ask" | "secret_request" | "secret_forget" => Needs::ItsChat,
        "plugin_call" | "plugin_share" | "plugin_add" | "plugin_get" | "plugin_update" | "plugin_back"
        | "plugin_remove" | "plugin_list" | "plugin_undo" => Needs::ItsChat,
        _ => return None,
    })
}

impl Hands {
    /// Why not, if it may not say this.
    pub fn refuses(&self, needs: Needs) -> Option<&'static str> {
        let is_fine = match needs {
            Needs::App => *self == Self::App,
            Needs::Person => matches!(self, Self::App | Self::Person),
            Needs::NoAgent => !matches!(self, Self::Agent(_)),
            Needs::ItsChat => true,
        };
        if is_fine {
            return None;
        }
        Some(match self {
            Self::Agent(_) if needs == Needs::NoAgent => "an agent does this with `tive`, which asks the user first",
            Self::Agent(_) => {
                "only the user says that, and this comes from a program that an agent started. If it is the \
                 app: quit it, and open it yourself"
            }
            Self::Driven => "only the user says that, and this app is driven by a script",
            _ if needs == Needs::App => "only the user says that, in the app or on a phone",
            _ => "only the user says that, in the app or with `tive` in a terminal of their own",
        })
    }

    fn rank(&self) -> u8 {
        match self {
            Self::App => 0,
            Self::Person => 1,
            Self::Other => 2,
            Self::Driven => 3,
            Self::Agent(_) => 4,
        }
    }
}

/// How the tests have it judged.
#[derive(Default)]
struct Tests {
    any: bool,
    below: Option<i32>,
    apps: Vec<String>,
}

impl Tests {
    fn read(said: &str) -> Self {
        let mut tests = Self::default();
        for word in said.split(';').filter(|word| !word.is_empty()) {
            match word.strip_prefix("below=") {
                Some(pid) => tests.below = pid.parse().ok(),
                None if word == "any" => tests.any = true,
                None => tests.apps.push(word.to_owned()),
            }
        }
        tests
    }
}

/// Who has the other end of a connection from this port to ours.
pub fn of(port: u16, ours: u16, state: &Path) -> Hands {
    let tests = Tests::read(&std::env::var(TESTS).unwrap_or_default());
    if tests.any {
        return Hands::App;
    }
    let holders: Vec<_> = system::holders(port, ours).into_iter().map(|pid| (pid, system::program(pid))).collect();
    let listed = system::listed();
    let all: HashMap<_, _> = processes(&listed).map(|one| (one.pid, one)).collect();
    judge(&holders, &Around { all: &all, state, tests: &tests, program: &system::program })
}

/// What is known of the computer, to judge by.
struct Around<'a> {
    all: &'a HashMap<i32, Process<'a>>,
    state: &'a Path,
    tests: &'a Tests,
    program: &'a dyn Fn(i32) -> Option<PathBuf>,
}

/// Every one that has it counts: one that is fine could have got it from one that is not.
fn judge(holders: &[(i32, Option<PathBuf>)], around: &Around) -> Hands {
    let each = holders.iter().map(|(pid, program)| one(*pid, program.as_deref(), around));
    each.max_by_key(Hands::rank).unwrap_or(Hands::Other)
}

fn one(pid: i32, program: Option<&Path>, around: &Around) -> Hands {
    let Around { all, state, tests, .. } = *around;
    let name = program.and_then(Path::file_name).and_then(|name| name.to_str()).unwrap_or_default();
    let is_app = APPS.contains(&name) || tests.apps.iter().any(|app| app == name);
    let Some(own) = all.get(&pid) else { return Hands::Other };
    let marked = |one: &Process| {
        let chat = variable(one.text, "TIVE_CHAT").filter(|chat| *chat != crate::translate::SHARED);
        let is_ours = variable(one.text, "TIVE_HOME").is_some_and(|home| Path::new(home) == state);
        chat.filter(|_| is_ours).map(str::to_owned)
    };
    let is_marked = |one: &Process| tests.below != Some(one.pid) && variable(one.text, "TIVE_CHAT").is_some();
    // The nearest agent above it that still runs.
    let mut above = own.parent;
    let mut agent = None;
    for _ in 0..if tests.below == Some(pid) { 0 } else { 64 } {
        let Some(one) = all.get(&above).filter(|one| tests.below != Some(one.pid) && !is_root(one, around.program))
        else {
            break;
        };
        if is_marked(one) {
            agent = Some(Hands::Agent(marked(one)));
            break;
        }
        // One that the user started has no chat to ask in, and does as it did. A yes is not for it either.
        if is_agent(one.text) {
            agent = Some(Hands::Other);
            break;
        }
        above = one.parent;
    }
    if is_app {
        // Whoever opened it, it is the user who has it in hand: an agent that installs a new one opens it as well.
        // One that is nowhere where apps are is only believed without the mark of an agent.
        return match agent {
            _ if variable(own.text, "TIVE_KEYS").is_some() => Hands::Driven,
            Some(agent) => agent,
            None if is_marked(own) && !program.is_some_and(is_installed) => Hands::Agent(marked(own)),
            None => Hands::App,
        };
    }
    if is_marked(own) {
        return Hands::Agent(marked(own));
    }
    match agent {
        Some(agent) => agent,
        None if COMMANDS.contains(&name) => Hands::Person,
        None => Hands::Other,
    }
}

/// From the environment, which follows the command; what comes last counts.
fn variable<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let at = text.rmatch_indices(name).map(|(at, _)| at).find(|at| {
        let is_start = text[..*at].chars().next_back().is_none_or(char::is_whitespace);
        is_start && text[at + name.len()..].starts_with('=')
    })?;
    text[at + name.len() + 1..].split(char::is_whitespace).next().filter(|value| !value.is_empty())
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace().take(2).take_while(|word| !word.contains('=')).map(|word| {
        let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
        name.strip_suffix(".exe").unwrap_or(name)
    })
}

/// Its name, or that of the script that something like node runs.
fn is_agent(text: &str) -> bool {
    words(text).any(|word| AGENTS.contains(&word))
}

/// A bridge, what holds the terminals, or whoever lets others in by `ssh`. Who started that says nothing about
/// what comes from it. What a program calls itself is easily said, so it goes by its file.
fn is_root(one: &Process, program: &dyn Fn(i32) -> Option<PathBuf>) -> bool {
    let mut said = words(one.text);
    let first = said.next().unwrap_or_default().trim_end_matches(':');
    let is_one = match first {
        "tive-bridge" => said.next().is_none_or(|word| word == "hold"),
        "tive-holder" => true,
        _ => first.starts_with("sshd"),
    };
    let file = || program(one.pid).and_then(|path| Some(path.file_stem()?.to_str()?.to_owned()));
    is_one && file().is_some_and(|file| file.starts_with("sshd") || ["tive-bridge", "tive-holder"].contains(&&*file))
}

/// Where programs are installed.
fn is_installed(program: &Path) -> bool {
    let home = std::env::home_dir().unwrap_or_default();
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let mut places = vec![PathBuf::from("/Applications"), "/opt".into(), "/usr".into(), home.join("Applications")];
    places.extend(["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(std::env::var_os).map(PathBuf::from));
    places.extend(local.map(|local| local.join("Programs")));
    places.iter().any(|place| place.is_absolute() && program.starts_with(place))
}

#[cfg(target_os = "macos")]
mod system {
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    pub use crate::left::system::listed;

    fn lsof(args: &[&str]) -> String {
        let ran = Command::new("/usr/sbin/lsof").args(args).stdin(Stdio::null()).stderr(Stdio::null()).output();
        ran.map(|ran| String::from_utf8_lossy(&ran.stdout).into_owned()).unwrap_or_default()
    }

    pub fn holders(port: u16, ours: u16) -> Vec<i32> {
        let end = format!(":{port}->127.0.0.1:{ours}");
        let (mut pid, mut found) = (0, Vec::new());
        for line in lsof(&["-nP", &format!("-iTCP:{port}"), "-F", "pn"]).lines() {
            if let Some(next) = line.strip_prefix('p') {
                pid = next.parse().unwrap_or(0);
            } else if line.ends_with(&end) && !found.contains(&pid) {
                found.push(pid);
            }
        }
        found
    }

    /// Not what it calls itself, but the file it was started from, also if that was replaced since.
    pub fn program(pid: i32) -> Option<PathBuf> {
        let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: It writes no more than it is told, and says how much that was.
        let size = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
        if size > 0 {
            path.truncate(size as usize);
            return String::from_utf8(path).ok().map(PathBuf::from);
        }
        let text = lsof(&["-a", "-p", &pid.to_string(), "-d", "txt", "-F", "n"]);
        text.lines().find_map(|line| line.strip_prefix('n')).map(PathBuf::from)
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::path::PathBuf;

    pub use crate::left::system::listed;

    /// The number of the socket, by both of its ports.
    pub fn socket(table: &str, port: u16, ours: u16) -> Option<&str> {
        table.lines().skip(1).find_map(|line| {
            let mut words = line.split_whitespace().skip(1);
            let (from, to) = (words.next()?, words.next()?);
            let is = |end: &str, port: u16| end.rsplit(':').next() == Some(&format!("{port:04X}"));
            (is(from, port) && is(to, ours)).then(|| words.nth(6)).flatten()
        })
    }

    pub fn holders(port: u16, ours: u16) -> Vec<i32> {
        let table = std::fs::read_to_string("/proc/net/tcp").unwrap_or_default();
        let Some(socket) = socket(&table, port, ours).filter(|socket| *socket != "0") else { return Vec::new() };
        let link = PathBuf::from(format!("socket:[{socket}]"));
        let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
        let has = |pid: &i32| {
            let open = std::fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten();
            open.into_iter().any(|one| std::fs::read_link(one.path()).is_ok_and(|to| to == link))
        };
        all.filter_map(|entry| entry.file_name().to_str()?.parse().ok()).filter(has).collect()
    }

    pub fn program(pid: i32) -> Option<PathBuf> {
        let path = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        // Replaced since, as by an update.
        let path = path.to_str()?;
        Some(path.strip_suffix(" (deleted)").unwrap_or(path).into())
    }
}

#[cfg(windows)]
mod system {
    use std::path::PathBuf;

    pub fn holders(port: u16, ours: u16) -> Vec<i32> {
        crate::windows::connected(port, ours).into_iter().filter_map(|pid| pid.try_into().ok()).collect()
    }

    pub fn program(pid: i32) -> Option<PathBuf> {
        crate::windows::program(pid.try_into().ok()?)
    }

    /// As on the others: number, parent, command and environment. Only its name is known of a command.
    pub fn listed() -> String {
        let line = |(pid, parent, name): (u32, u32, String)| {
            let set = crate::windows::environment(pid).unwrap_or_default();
            let set: Vec<_> =
                set.iter().filter(|one| one.starts_with("TIVE_")).map(|one| one.replace('\n', " ")).collect();
            format!("{pid} {parent} {name} {}\n", set.join(" "))
        };
        crate::windows::parents().into_iter().map(line).collect()
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod system {
    use std::path::PathBuf;

    pub fn holders(_: u16, _: u16) -> Vec<i32> {
        Vec::new()
    }
    pub fn program(_: i32) -> Option<PathBuf> {
        None
    }
    pub fn listed() -> String {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const LISTED: &str = "\
        10 1 /Users/a/.tivecode/bin/tive-bridge PATH=/bin HOME=/Users/a\n\
        11 1 /Users/a/.tivecode/bin/tive-holder hold /Users/a/.tivecode TIVE_CHAT=old TIVE_HOME=/s\n\
        20 10 claude --print TIVE_HOME=/s TIVE_CHAT=c1 HOME=/Users/a\n\
        21 20 /bin/zsh -c curl TIVE_HOME=/s TIVE_CHAT=c1\n\
        22 21 python3 x.py PATH=/bin\n\
        23 20 tive list PATH=/bin\n\
        30 11 -zsh TIVE_TERMINAL=t1\n\
        31 30 tive pair TIVE_TERMINAL=t1\n\
        32 30 node /opt/bin/codex\n\
        33 32 tive pair\n\
        40 1 /Applications/Tive.app/Contents/MacOS/Tive TIVE_CHAT=c1 TIVE_HOME=/s\n\
        41 1 /tmp/Tive TIVE_CHAT=c9 TIVE_HOME=/other\n\
        42 1 /Applications/Tive.app/Contents/MacOS/Tive TIVE_KEYS=enter\n\
        43 21 /tmp/Tive PATH=/bin\n\
        44 1 /home/a/tive/tivecode PATH=/bin\n\
        50 1 python3 mine.py\n\
        60 21 tive-holder hold /s\n\
        61 60 tive pair\n\
        70 21 sshd: ann@notty\n\
        71 70 tive reach\n";

    fn judged(holders: &[(i32, &str)]) -> Hands {
        let all: HashMap<_, _> = processes(LISTED).map(|one| (one.pid, one)).collect();
        let holders: Vec<_> = holders.iter().map(|(pid, program)| (*pid, Some(PathBuf::from(program)))).collect();
        // Here a program is what it says it is, but for one.
        let program = |pid: i32| match pid {
            60 => Some(PathBuf::from("/bin/bash")),
            _ => Some(PathBuf::from(all.get(&pid)?.text.split(' ').next()?.trim_end_matches(':'))),
        };
        let around = Around { all: &all, state: Path::new("/s"), tests: &Tests::default(), program: &program };
        judge(&holders, &around)
    }

    #[test]
    fn it_is_known_who_has_the_other_end() {
        let app = "/Applications/Tive.app/Contents/MacOS/Tive";
        let of_ours = Hands::Agent(Some("c1".into()));
        // Where programs are on this system.
        let installed = match std::env::var("LOCALAPPDATA") {
            Ok(local) if cfg!(windows) => format!(r"{local}\Programs\Tive\Tive.exe"),
            _ => app.to_owned(),
        };
        assert_eq!(judged(&[(40, &installed)]), Hands::App, "an agent opened it, but the user has it in hand");
        assert_eq!(judged(&[(44, "/home/a/tive/tivecode")]), Hands::App);
        assert_eq!(judged(&[(42, app)]), Hands::Driven);
        assert_eq!(judged(&[(41, "/tmp/Tive")]), Hands::Agent(None), "of another bridge, and called like the app");
        assert_eq!(judged(&[(43, "/tmp/Tive")]), of_ours);
        assert_eq!(judged(&[(22, "/usr/bin/python3")]), of_ours, "without the mark, but below one that has it");
        assert_eq!(judged(&[(23, "/x/tive-bridge")]), of_ours);
        assert_eq!(judged(&[(31, "/x/tive-bridge")]), Hands::Person, "in a terminal of ours, whoever started that");
        assert_eq!(judged(&[(33, "/x/tive-bridge")]), Hands::Other, "of an agent that the user started");
        assert_eq!(judged(&[(50, "/usr/bin/python3")]), Hands::Other);
        assert_eq!(judged(&[(61, "/x/tive-bridge")]), of_ours, "below a shell that calls itself something of ours");
        assert_eq!(judged(&[(71, "/x/tive-bridge")]), Hands::Person, "somebody who came by ssh");
        // Given on from one to the other, and one that nobody finds.
        assert_eq!(judged(&[(40, &installed), (22, "/usr/bin/python3")]), of_ours);
        assert_eq!(judged(&[]), Hands::Other);
        assert_eq!(judged(&[(99, app)]), Hands::Other);
    }

    #[test]
    fn a_yes_takes_the_user() {
        let who = [Hands::App, Hands::Person, Hands::Other, Hands::Driven, Hands::Agent(None)];
        let may = |command: Value| {
            let needs = needs(&command);
            who.iter().map(|who| needs.is_none_or(|needs| who.refuses(needs).is_none())).collect::<Vec<_>>()
        };
        let app = [true, false, false, false, false];
        assert_eq!(may(json!({"type": "ui_response", "value": "Yes"})), app);
        assert_eq!(may(json!({"type": "plugin_set", "plugin": "x", "allowed": true})), app);
        assert_eq!(may(json!({"type": "plugin_set", "plugin": "x", "allowed": false})), [true; 5], "less is fine");
        assert_eq!(may(json!({"type": "new", "access": "full"})), app);
        assert_eq!(may(json!({"type": "device_rights"})), [true, true, false, false, false]);
        assert_eq!(may(json!({"type": "terminal_input"})), [true, true, true, true, false]);
        assert_eq!(may(json!({"type": "prompt"})), [true; 5]);
    }

    #[test]
    fn a_variable_is_found_where_it_is() {
        assert_eq!(variable("a TIVE_CHAT=x TIVE_HOME=/s", "TIVE_CHAT"), Some("x"));
        assert_eq!(variable("echo TIVE_CHAT=fake TIVE_CHAT=real", "TIVE_CHAT"), Some("real"));
        assert_eq!(variable("a MY_TIVE_CHAT=x TIVE_CHAT= B=c", "TIVE_CHAT"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_socket_is_found_by_its_ports() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
            0: 0100007F:2253 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 11 1 0\n\
            1: 0100007F:C350 0100007F:2253 01 00000000:00000000 00:00000000 00000000  1000        0 22 1 0\n";
        assert_eq!(system::socket(table, 50000, 8787), Some("22"));
    }

    #[test]
    fn a_connection_leads_to_this_very_program() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let ours = listener.local_addr().unwrap().port();
        let stream = std::net::TcpStream::connect(("127.0.0.1", ours)).unwrap();
        let _other_end = listener.accept().unwrap();
        let holders = system::holders(stream.local_addr().unwrap().port(), ours);
        let me = std::process::id() as i32;
        assert_eq!(holders, [me]);
        let same = |path: PathBuf| std::fs::canonicalize(path).unwrap();
        assert_eq!(same(system::program(me).unwrap()), same(std::env::current_exe().unwrap()));
        assert!(processes(&system::listed()).any(|one| one.pid == me && one.parent > 0));
    }
}
