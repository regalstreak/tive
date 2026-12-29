//! What a plugin says about itself in `plugin.json`, and how it is started.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent::find_program;

/// Of a plugin, to tell whether it was changed.
const MOST_FILES: usize = 2000;
/// What a program writes by itself, and what was not written by hand.
const ASIDE: [&str; 6] = ["node_modules", ".git", "__pycache__", "target", "dist", "data"];

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(untagged)]
pub enum Run {
    /// A script or a program in its folder.
    File(String),
    Words(Vec<String>),
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct ViewKind {
    pub name: String,
    pub title: String,
    pub icon: String,
    /// There is one of it in a project, which then shows something else.
    pub single: bool,
    /// Only opened by others, with something to show.
    pub hidden: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Method {
    pub name: String,
    pub description: String,
    /// What it takes, by name.
    pub params: Value,
    /// It changes nothing, so no agent has to ask before it.
    pub reads: bool,
}

/// Something to find in the search of the app. Calls the method of that name.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Command {
    pub method: String,
    pub title: String,
    pub icon: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Manifest {
    pub name: String,
    pub description: String,
    pub icon: String,
    pub by: String,
    pub version: String,
    pub run: Option<Run>,
    /// A command line instead: the block is a terminal with this program in it, which knows nothing of Tive.
    pub terminal: Option<String>,
    /// How to get that program, for whoever does not have it.
    pub install: String,
    pub views: Vec<ViewKind>,
    /// Endings of files it can show, best at first.
    pub opens: Vec<String>,
    pub methods: Vec<Method>,
    pub commands: Vec<Command>,
    /// Goes on while nobody looks.
    pub background: bool,
    /// What it may do. Without it, all that the user can.
    pub may: Option<Vec<String>>,
}

/// Where the path of a file goes in `terminal`.
const FILE: &str = "{file}";
/// What a line can begin with that is no program.
const SHELL_WORDS: [&str; 8] = ["cd", "exec", "env", "source", "export", "eval", "while", "for"];

/// A path as every shell takes it for one word and nothing else. Names that could be more than that
/// in one of them are refused: a file from elsewhere must not run anything by what it is called.
fn quoted(path: &str) -> Result<String, String> {
    let odd: &[char] = if cfg!(windows) { &['"', '$', '`', '%', '\''] } else { &['\\'] };
    if path.contains(char::is_control) || path.contains(odd) {
        return Err("a file with such a name cannot be given to a program in a terminal".into());
    }
    Ok(if cfg!(windows) { format!("\"{path}\"") } else { format!("'{}'", path.replace('\'', r"'\''")) })
}

impl Manifest {
    pub fn read(folder: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(folder.join("plugin.json")).context("there is no plugin.json")?;
        Self::parse(&text, folder.file_name().map(|name| name.to_string_lossy()).as_deref().unwrap_or_default())
    }

    pub fn parse(text: &str, id: &str) -> Result<Self> {
        let mut manifest: Self = serde_json::from_str(text).context("plugin.json cannot be read")?;
        if manifest.name.trim().is_empty() {
            manifest.name = id.to_owned();
        }
        match manifest.terminal.as_deref().map(str::trim) {
            Some(line) => {
                ensure!(
                    !line.is_empty() && !line.contains(char::is_control),
                    "“terminal” has to be one line, a command"
                );
                ensure!(manifest.run.is_none(), "plugin.json has “run” and “terminal”; it can only be one of them");
                ensure!(manifest.may.is_none(), "a program in a terminal cannot be held to “may”; leave it out");
                ensure!(
                    manifest.methods.is_empty() && manifest.commands.is_empty() && manifest.views.len() < 2,
                    "a program in a terminal has no methods, commands or several views"
                );
                ensure!(
                    manifest.opens.is_empty() || line.contains(FILE),
                    "“terminal” has to say where the file goes that it opens, with {FILE}"
                );
            }
            None => ensure!(manifest.run.is_some(), "plugin.json does not say what to run"),
        }
        if let Some(problem) = manifest.may.as_deref().and_then(super::may::problem) {
            anyhow::bail!(problem);
        }
        if manifest.icon.is_empty() {
            manifest.icon = "puzzle".into();
        }
        if manifest.views.is_empty() {
            manifest.views.push(ViewKind { name: "main".into(), ..ViewKind::default() });
        }
        for view in &mut manifest.views {
            for (field, usual) in [(&mut view.title, &manifest.name), (&mut view.icon, &manifest.icon)] {
                if field.is_empty() {
                    field.clone_from(usual);
                }
            }
        }
        for command in &mut manifest.commands {
            if command.icon.is_empty() {
                command.icon.clone_from(&manifest.icon);
            }
        }
        manifest.opens = manifest.opens.iter().map(|kind| kind.trim_start_matches('.').to_lowercase()).collect();
        Ok(manifest)
    }

    /// What it runs in its terminal, with the file it is to show. `None` if it is no terminal.
    pub fn line(&self, file: Option<&str>) -> Option<Result<String, String>> {
        let line = self.terminal.as_deref()?.trim();
        let Some(file) = file else {
            // Without a file, the program starts as it does by itself.
            return Some(Ok(line.replace(FILE, "").trim().to_owned()));
        };
        Some(quoted(file).map(|file| line.replace(FILE, &file)))
    }

    /// For the user, before they agree.
    pub fn asks(&self) -> String {
        match &self.terminal {
            Some(line) => format!("It runs “{line}” in a terminal, which can do all that you can."),
            None => super::may::says(self.wants()),
        }
    }

    /// Why its program cannot be started here, if that can be known.
    pub fn lacks(&self) -> Option<String> {
        let program = self.terminal.as_deref()?.split_whitespace().next()?;
        // Something the shell has to make sense of first is for the shell to complain about.
        let is_plain = program.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c));
        if !is_plain || SHELL_WORDS.contains(&program) || find_program(program).is_some() {
            return None;
        }
        let how = if self.install.is_empty() { String::new() } else { format!(". To get it: {}", self.install) };
        Some(format!("{program} is not installed{how}"))
    }

    pub fn view(&self, name: Option<&str>) -> Option<&ViewKind> {
        match name {
            Some(name) => self.views.iter().find(|view| view.name == name),
            None => self.views.iter().find(|view| !view.hidden).or(self.views.first()),
        }
    }

    pub fn wire(&self) -> Value {
        json!({"name": self.name, "description": self.description, "icon": self.icon, "by": self.by,
            "version": self.version, "views": self.views, "opens": self.opens, "methods": self.methods,
            "commands": self.commands, "may": self.may, "terminal": self.terminal, "install": self.install,
            "lacks": self.lacks(), "asks": self.asks()})
    }
}

/// Folders of plugins are named with small letters, so that a name means one thing on every system.
pub fn is_id(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 60
        && name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// A program, its arguments, and what is added to its environment.
pub struct Start {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub env: Vec<(&'static str, String)>,
}

/// How to run a plugin. Scripts in the languages of our kits need nothing but the language.
pub fn start(run: &Run, folder: &Path, kit: &Path) -> Result<Start> {
    let words = match run {
        Run::Words(words) => {
            let (program, arguments) = words.split_first().context("plugin.json does not say what to run")?;
            let here = folder.join(program);
            let program = if program.contains(['/', '\\']) || here.is_file() {
                here
            } else {
                find_program(program).with_context(|| format!("{program} is not installed"))?
            };
            return Ok(Start { program, arguments: arguments.to_vec(), env: env(kit) });
        }
        Run::File(file) => file,
    };
    let file = folder.join(words);
    ensure!(file.is_file(), "{words} is not there");
    let script = file.to_string_lossy().into_owned();
    let ending = file.extension().map(|ending| ending.to_string_lossy().to_lowercase()).unwrap_or_default();
    let (program, arguments) = match &*ending {
        "ts" | "mts" | "js" | "mjs" => {
            let hook =
                format!("file://{}", kit.join("register.mjs").to_string_lossy().replace('\\', "/").replace(' ', "%20"));
            match find_program("node") {
                Some(node) => (node, vec!["--no-warnings".into(), "--import".into(), hook, script]),
                None => (
                    find_program("bun").context("it needs Node, which is not installed (nodejs.org)")?,
                    vec!["run".into(), "--preload".into(), kit.join("bun.mjs").to_string_lossy().into_owned(), script],
                ),
            }
        }
        "py" => {
            let names = if cfg!(windows) { ["python", "py"] } else { ["python3", "python"] };
            let python = names.into_iter().find_map(find_program).context("it needs Python, which is not installed")?;
            (python, vec!["-u".into(), script])
        }
        _ => (file, Vec::new()),
    };
    Ok(Start { program, arguments, env: env(kit) })
}

fn env(kit: &Path) -> Vec<(&'static str, String)> {
    let before = std::env::var_os("PYTHONPATH");
    let path =
        std::env::join_paths(std::iter::once(kit.to_owned()).chain(before.iter().flat_map(std::env::split_paths)));
    vec![
        ("PYTHONPATH", path.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default()),
        ("PYTHONDONTWRITEBYTECODE", "1".into()),
    ]
}

/// Changes when anything that was written by hand does.
pub fn fingerprint(folder: &Path) -> u64 {
    let mut hash = DefaultHasher::new();
    let (mut folders, mut seen) = (vec![folder.to_owned()], 0);
    while let Some(at) = folders.pop() {
        let mut entries: Vec<_> = std::fs::read_dir(at).into_iter().flatten().flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let name = entry.file_name();
            let Ok(about) = entry.metadata() else { continue };
            // Editors put things beside a file for a moment.
            let name = name.to_string_lossy();
            if ASIDE.contains(&&*name) || name.starts_with('.') || name.ends_with('~') {
                continue;
            }
            seen += 1;
            if seen > MOST_FILES {
                return hash.finish();
            }
            if about.is_dir() {
                folders.push(entry.path());
                continue;
            }
            let changed = about.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok());
            (entry.path(), about.len(), changed.map(|since| since.as_nanos())).hash(&mut hash);
        }
    }
    hash.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_in_a_terminal() {
        let parse = |text: &str| Manifest::parse(text, "git");
        let git = parse(r#"{"name": "Git", "terminal": "surely-not-there-9", "install": "brew install it"}"#).unwrap();
        assert_eq!(git.line(None), Some(Ok("surely-not-there-9".into())));
        assert_eq!(git.lacks().unwrap(), "surely-not-there-9 is not installed. To get it: brew install it");
        assert!(git.asks().contains("“surely-not-there-9”"));
        let shows = parse(r#"{"terminal": "cat {file} | less", "opens": ["log"]}"#).unwrap();
        assert_eq!(shows.line(None), Some(Ok("cat  | less".into())));
        for wrong in [
            r#"{"terminal": " "}"#,
            r#"{"terminal": "a\nb"}"#,
            r#"{"terminal": "a", "run": "main.ts"}"#,
            r#"{"terminal": "a", "may": []}"#,
            r#"{"terminal": "a", "opens": ["md"]}"#,
        ] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_name_cannot_run_anything() {
        for name in ["/a/$(touch x).log", "/a/`id`; ls.log", "/a/it's & 'so'.log", "/a/%PATH% \"b\".log"] {
            let echo = format!("printf %s {}", quoted(name).unwrap());
            for shell in ["/bin/sh", "/bin/bash", "/bin/zsh"] {
                let Ok(ran) = std::process::Command::new(shell).args(["-c", &echo]).output() else { continue };
                assert_eq!(String::from_utf8_lossy(&ran.stdout), name, "{shell}");
            }
        }
        // In fish, this would leave the quotes.
        assert!(quoted("/a/b\\").is_err() && quoted("/a\nb").is_err());
    }

    #[test]
    fn little_has_to_be_said() {
        let manifest = Manifest::parse(r#"{"run": "main.ts", "opens": [".CSV"]}"#, "board").unwrap();
        assert_eq!(
            (&*manifest.name, &*manifest.icon, &manifest.opens[..]),
            ("board", "puzzle", &["csv".to_owned()][..])
        );
        let view = manifest.view(None).unwrap();
        assert_eq!((&*view.name, &*view.title, &*view.icon), ("main", "board", "puzzle"));
        assert!(Manifest::parse(r#"{"name": "x"}"#, "x").is_err());
        assert!(is_id("my-board2") && !is_id("My Board") && !is_id("../x") && !is_id(""));
    }
}
