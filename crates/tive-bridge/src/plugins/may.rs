//! What a plugin may do. It says so in `plugin.json`, the user reads it before they agree, and it is
//! held to that: Tive refuses the rest of what can be asked of it, and the system refuses its
//! program the files and the network (`sandbox-exec` on a Mac, `bwrap` on Linux). One that says
//! nothing can do all that the user can, and that is what they are told.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::Value;

use super::manifest::{Manifest, Start};
use crate::agent::find_program;

/// Each with what the user is told of it, after “It can”.
const ALL: [(&str, &str); 7] = [
    ("project", "read and change the files of projects you open it in"),
    ("files", "read and change all your files"),
    ("network", "use the internet and your network"),
    ("terminals", "run commands, and so do all that you can"),
    ("agents", "start agents and write to them"),
    ("blocks", "see and move your chats, terminals and pages"),
    ("others", "use your other blocks"),
];

/// What of the environment a held program gets: no keys that lie there.
const KNOWN_ENV: [&str; 12] = [
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "SYSTEMROOT",
    "WINDIR",
    "PATHEXT",
    "NODE_EXTRA_CA_CERTS",
];

pub fn problem(may: &[String]) -> Option<String> {
    let wrong = may.iter().find(|one| ALL.iter().all(|(name, _)| name != one))?;
    let names = ALL.map(|(name, _)| name).join(", ");
    Some(format!("“{wrong}” in “may” of plugin.json is nothing one can allow; there is: {names}"))
}

/// Whether what the user agreed to covers what it wants. `None` is everything.
pub fn covers(granted: Option<&[String]>, wants: Option<&[String]>) -> bool {
    match (granted, wants) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(granted), Some(wants)) => wants.iter().all(|one| granted.contains(one)),
    }
}

/// For the user, before they agree.
pub fn says(may: Option<&[String]>) -> String {
    let Some(may) = may else { return "It can do all that you can.".into() };
    let can: Vec<_> = ALL.iter().filter(|(name, _)| may.iter().any(|one| one == name)).map(|(_, says)| *says).collect();
    let mut says = match can.split_last() {
        None => "It only shows things".to_owned(),
        Some((last, [])) => format!("It can {last}"),
        Some((last, others)) => format!("It can {}, and {last}", others.join(", ")),
    };
    let sees_files = ["project", "files", "terminals"].iter().any(|one| may.iter().any(|may| may == one));
    if !sees_files {
        says += if can.is_empty() { ", and does not see your files" } else { ", but does not see your files" };
    }
    says.push('.');
    if !is_held() {
        says += " This computer cannot hold it to that.";
    }
    says
}

/// What one of its wishes needs, or that nobody can allow it one by one.
pub fn needs(method: &str, params: &Value, id: &str) -> Result<&'static [&'static str], ()> {
    Ok(match method {
        "agent" => &["agents"],
        "run" => &["terminals"],
        "call" => &["others"],
        "link" => &["network"],
        "open_view" if params["plugin"].as_str().is_some_and(|plugin| !plugin.is_empty() && plugin != id) => {
            &["others"]
        }
        "follow" => &["blocks"],
        "tive" => return needs_of_api(params["method"].as_str().unwrap_or_default(), &params["params"]),
        _ => &[],
    })
}

fn needs_of_api(method: &str, params: &Value) -> Result<&'static [&'static str], ()> {
    let is = |key: &str, value: &str| params[key].as_str() == Some(value);
    Ok(match method {
        "status" | "project" | "blocks" | "board" | "kinds" | "agents" | "block_text" | "terminals"
        | "terminal_text" | "pages" | "views" | "view_text" | "servers" | "models" | "block_close" | "rename"
        | "terminal_close" | "terminal_reopen" | "undo" | "events_follow" => &["blocks"],
        "block_open" => match params["kind"].as_str() {
            Some("terminal") => &["blocks", "terminals"],
            Some("chat") => &["blocks", "agents"],
            Some("page") => &["blocks", "network"],
            Some("view") => &["blocks", "others"],
            _ => &["blocks"],
        },
        "block_tell" if params["block"].as_str().is_some_and(|block| block.starts_with("chat:")) => {
            &["blocks", "agents"]
        }
        "block_tell" | "block_call" => &["blocks", "agents", "terminals", "others"],
        "terminal_new" | "terminal_type" | "terminal_again" | "terminal_clear" | "terminal_says"
        | "terminal_notice" => &["terminals"],
        "start_beside" => &["agents"],
        "files" | "list_files" | "read_file" | "changes" | "diff" | "find" if !is("cwd", "") => &["project"],
        "view_open" | "plugin_call" => &["others"],
        _ => return Err(()),
    })
}

/// Says no to a wish that was not agreed to.
pub fn refuses(may: Option<&[String]>, method: &str, params: &Value, id: &str) -> Option<String> {
    let may = may?;
    let has =
        |one: &str| may.iter().any(|may| may == one) || (one == "project" && may.iter().any(|may| may == "files"));
    match needs(method, params, id) {
        Ok(needs) => {
            let missing = needs.iter().find(|one| !has(one))?;
            Some(format!("it may not do that: “may” in its plugin.json has no \"{missing}\""))
        }
        Err(()) => Some("only a plugin without “may” in its plugin.json can do that, as it can do everything".into()),
    }
}

/// Whether a path is one that it may change.
pub fn reaches(may: Option<&[String]>, path: &Path, projects: &[PathBuf]) -> bool {
    let Some(may) = may else { return true };
    let has = |one: &str| may.iter().any(|may| may == one);
    let whole = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    has("files") || (has("project") && projects.iter().any(|project| whole(path).starts_with(whole(project))))
}

/// Where things are for a program that is held.
pub struct Places<'a> {
    /// `~/.tivecode`, where the keys to all of Tive lie.
    pub home: &'a Path,
    pub own: &'a Path,
    pub kit: &'a Path,
    pub data: &'a Path,
    pub projects: &'a [PathBuf],
}

/// Whether this computer can keep a program from files and the network.
pub fn is_held() -> bool {
    static HELD: OnceLock<bool> = OnceLock::new();
    *HELD.get_or_init(|| {
        let tried = |program: &str, arguments: &[&str]| {
            std::process::Command::new(program).args(arguments).output().is_ok_and(|ran| ran.status.success())
        };
        if cfg!(target_os = "macos") {
            tried(SEATBELT, &["-p", "(version 1)(allow default)", "/usr/bin/true"])
        } else if cfg!(target_os = "linux") {
            // There, but forbidden, on some systems.
            tried("bwrap", &["--unshare-all", "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "true"])
        } else {
            false
        }
    })
}

const SEATBELT: &str = "/usr/bin/sandbox-exec";

/// How a program is started so that it can do no more than this. Tells which of the environment stays.
pub fn hold(start: Start, may: &[String], places: &Places) -> (Start, Vec<(OsString, OsString)>) {
    let env = KNOWN_ENV.iter().filter_map(|name| Some((OsString::from(name), std::env::var_os(name)?))).collect();
    if !is_held() {
        return (start, env);
    }
    let start = if cfg!(target_os = "macos") { seatbelt(start, may, places) } else { bubble(start, may, places) };
    (start, env)
}

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

fn user() -> PathBuf {
    real(Path::new(&std::env::var_os("HOME").unwrap_or_else(|| "/".into())))
}

/// What a language needs of itself, where someone has it in their own folder (`~/.nvm/versions/..`).
fn language(program: &Path) -> Vec<PathBuf> {
    let (whole, user) = (real(program), user());
    let whose = whole.parent().filter(|folder| folder.ends_with("bin")).and_then(Path::parent);
    let mut all = vec![program.to_owned(), whole.clone()];
    // `~/.local` has more than programs.
    all.extend(whose.filter(|folder| !user.starts_with(folder) && *folder != user.join(".local")).map(Path::to_owned));
    all
}

fn seatbelt(start: Start, may: &[String], places: &Places) -> Start {
    let quoted = |path: &Path| format!("\"{}\"", path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""));
    let below = |paths: &mut dyn Iterator<Item = PathBuf>| -> String {
        paths.map(|path| format!(" (subpath {})", quoted(&path))).collect()
    };
    let has = |one: &str| may.iter().any(|may| may == one);
    let user = user();
    let mut rules = include_str!("may.sb").to_owned();
    if has("network") {
        rules += "(allow system-socket)\n(allow network-bind network-inbound (local ip))\n\
            (allow network-outbound (remote ip) (literal \"/private/var/run/mDNSResponder\"))\n";
    }
    if has("files") {
        rules += "(allow file-read* file-write* (subpath \"/Users\") (subpath \"/Volumes\") (subpath \"/private/tmp\") \
            (subpath \"/private/var/folders\"))\n";
    }
    if has("files") || has("project") {
        // To hear when a file changes. Of other folders it tells names, so nobody else gets it.
        rules += "(allow mach-lookup (global-name \"com.apple.FSEvents\"))\n";
    }
    if has("project") {
        let projects = below(&mut places.projects.iter().map(|project| real(project)));
        if !projects.is_empty() {
            rules += &format!("(allow file-read* file-write*{projects})\n");
        }
        // What runs by itself later, without being held.
        for project in places.projects {
            let project = real(project);
            let kept = below(&mut [".tive/plugins", ".git/hooks", ".git/config"].iter().map(|name| project.join(name)));
            rules += &format!("(deny file-write*{kept})\n");
        }
    }
    let git = below(&mut [".gitconfig", ".config/git"].iter().map(|name| user.join(name)));
    rules += &format!("(allow file-read*{git})\n");
    rules += &format!("(deny file-read* file-write*{})\n", below(&mut std::iter::once(real(places.home))));
    rules += "(allow file-read-metadata file-test-existence)\n";
    let read = [places.own, places.kit].into_iter().map(real).chain(language(&start.program));
    rules += &format!("(allow file-read*{})\n", below(&mut read.into_iter()));
    rules += &format!("(allow file-read* file-write*{})\n", below(&mut std::iter::once(real(places.data))));
    let mut arguments = vec!["-p".into(), rules, start.program.to_string_lossy().into_owned()];
    arguments.extend(start.arguments);
    Start { program: SEATBELT.into(), arguments, env: start.env }
}

fn bubble(start: Start, may: &[String], places: &Places) -> Start {
    let has = |one: &str| may.iter().any(|may| may == one);
    let (user, mut words) = (user(), Vec::<String>::new());
    let mut add = |how: &str, path: &Path| {
        let path = path.to_string_lossy().into_owned();
        match how {
            "--tmpfs" => words.extend([how.into(), path]),
            _ => words.extend([how.into(), path.clone(), path]),
        }
    };
    add("--ro-bind", Path::new("/"));
    // Sockets of the system and of the desktop lie in `/run`.
    for empty in ["/tmp", "/run", "/var/tmp", "/mnt", "/media"].map(Path::new).into_iter().filter(|path| path.is_dir())
    {
        add("--tmpfs", empty);
    }
    if has("files") {
        for all in
            [Path::new("/home"), Path::new("/mnt"), Path::new("/media"), &user].into_iter().filter(|path| path.is_dir())
        {
            add("--bind", all);
        }
    } else {
        for homes in [Path::new("/home"), Path::new("/root"), &user].into_iter().filter(|path| path.is_dir()) {
            add("--tmpfs", homes);
        }
    }
    if has("network") {
        add("--ro-bind-try", Path::new("/run/systemd/resolve"));
    }
    for name in [".gitconfig", ".config/git"] {
        add("--ro-bind-try", &user.join(name));
    }
    // `/tmp` stays empty, as sockets of other programs lie there, but not for a project in it.
    if has("project") || has("files") {
        for project in places.projects.iter().map(|project| real(project)) {
            add("--bind", &project);
            for name in [".tive/plugins", ".git/hooks", ".git/config"] {
                add("--ro-bind-try", &project.join(name));
            }
        }
    }
    add("--tmpfs", &real(places.home));
    for path in [places.own, places.kit].into_iter().map(real).chain(language(&start.program)) {
        add("--ro-bind", &path);
    }
    add("--bind", &real(places.data));
    words.extend(
        ["--dev", "/dev", "--proc", "/proc", "--unshare-all", "--die-with-parent", "--new-session"].map(Into::into),
    );
    if has("network") {
        words.push("--share-net".into());
    }
    words.extend(["--chdir".into(), real(places.own).to_string_lossy().into_owned(), "--".into()]);
    words.push(start.program.to_string_lossy().into_owned());
    words.extend(start.arguments);
    Start { program: find_program("bwrap").unwrap_or_else(|| "bwrap".into()), arguments: words, env: start.env }
}

impl Manifest {
    pub fn wants(&self) -> Option<&[String]> {
        self.may.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn list(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn more_than_was_agreed_to_is_asked_again() {
        let (little, more) = (list(&["project"]), list(&["project", "network"]));
        assert!(covers(Some(&more), Some(&little)) && covers(None, None) && covers(None, Some(&more)));
        assert!(!covers(Some(&little), Some(&more)) && !covers(Some(&little), None));
        assert!(problem(&more).is_none() && problem(&list(&["everything"])).unwrap().contains("network"));
    }

    #[test]
    fn it_is_told_in_words() {
        assert_eq!(says(None), "It can do all that you can.");
        assert!(says(Some(&[])).starts_with("It only shows things, and does not see your files."));
        let both = says(Some(&list(&["network", "agents"])));
        assert!(
            both.starts_with(
                "It can use the internet and your network, and start agents and write to them, but does not see your files."
            ),
            "{both}"
        );
    }

    #[test]
    fn what_was_not_agreed_to_is_refused() {
        let none = list(&[]);
        let refuses = |may: &[String], method: &str, params: Value| refuses(Some(may), method, &params, "me").is_some();
        for method in ["agent", "run", "call", "link", "follow"] {
            assert!(refuses(&none, method, json!({})), "{method}");
        }
        assert!(!refuses(&none, "toast", json!({})) && !refuses(&none, "share", json!({})));
        assert!(
            !refuses(&none, "open_view", json!({"plugin": "me"}))
                && refuses(&none, "open_view", json!({"plugin": "db"}))
        );
        let blocks = list(&["blocks"]);
        assert!(!refuses(&blocks, "tive", json!({"method": "blocks"})));
        assert!(refuses(&blocks, "tive", json!({"method": "block_open", "params": {"kind": "terminal"}})));
        assert!(refuses(&blocks, "tive", json!({"method": "block_tell", "params": {"block": "terminal:1"}})));
        // What nobody thought of is refused as well.
        let all = list(&ALL.map(|(name, _)| name));
        assert!(
            refuses(&all, "tive", json!({"method": "secret_request"}))
                && refuses(&all, "tive", json!({"method": "layout_op"}))
        );
        assert!(super::refuses(None, "tive", &json!({"method": "secret_request"}), "me").is_none());
    }
}
