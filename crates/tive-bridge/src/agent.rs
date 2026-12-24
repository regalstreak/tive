//! One agent process: `pi --mode rpc`, or another agent behind a translator.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot};

use crate::translate::{Out, Translate};

/// How long output may keep arriving after the process itself has exited.
const DRAIN: Duration = Duration::from_millis(200);
/// Kept of what an agent complains about, to explain an exit.
const COMPLAINT: u64 = 4096;

pub enum Output {
    Event(Value),
    /// Its status, and the last thing it complained about.
    Exited(String, String),
}

/// Dropping this kills the process.
pub struct Agent {
    input: mpsc::UnboundedSender<Value>,
    _kill: oneshot::Sender<()>,
}

pub struct Spawn<'a> {
    pub program: &'a Path,
    pub args: &'a [String],
    pub env: Vec<(&'static str, String)>,
    pub cwd: &'a Path,
    /// Of the bridge, where `tive` is.
    pub state: &'a Path,
    pub translator: Option<Box<dyn Translate>>,
}

impl Agent {
    pub fn spawn(spawn: Spawn, mut on_output: impl FnMut(Output) + Send + 'static) -> std::io::Result<Self> {
        let (program, first) = script_of(spawn.program);
        let mut command = Command::new(program);
        // A program of the console would show one.
        #[cfg(windows)]
        command.creation_flags(0x0800_0000);
        command
            .args(first)
            .args(spawn.args)
            .current_dir(spawn.cwd)
            .envs([("TERM", "dumb"), ("NO_COLOR", "1")])
            .envs(spawn.env)
            .env("PATH", crate::cli::path(spawn.state))
            .env("TIVE_HOME", spawn.state)
            // The token of the bridge is not for them to see.
            .env_remove("PI_TOKEN")
            .env_remove("TIVECODE_LIVE_TOKEN")
            // Keeps a globally installed tivecode-live extension from attaching
            // our own agents back to us as terminal sessions.
            .env("TIVECODE_LIVE_DISABLE", "1")
            // Claude Code refuses to run inside itself, which is how a bridge
            // started from one of its terminals would look.
            .env_remove("CLAUDECODE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if spawn.translator.is_some() { Stdio::piped() } else { Stdio::null() })
            .kill_on_drop(true);
        let mut child = command.spawn()?;
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take();
        let (input, mut commands) = mpsc::unbounded_channel::<Value>();
        let (kill, mut killed) = oneshot::channel::<()>();
        let (lines, mut to_write) = mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            while let Some(line) = to_write.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
            }
        });
        let complaint = tokio::spawn(async move {
            let mut last = Vec::new();
            if let Some(mut stderr) = stderr {
                let mut chunk = [0; 1024];
                while let Ok(read @ 1..) = stderr.read(&mut chunk).await {
                    last.extend_from_slice(&chunk[..read]);
                    let extra = last.len().saturating_sub(COMPLAINT as usize);
                    last.drain(..extra);
                }
            }
            String::from_utf8_lossy(&last).trim().to_owned()
        });
        tokio::spawn(async move {
            let mut translator = spawn.translator;
            let mut out = Out::default();
            let pass = move |out: &mut Out, on_output: &mut dyn FnMut(Output)| {
                for line in out.write.drain(..) {
                    lines.send(format!("{line}\n")).ok();
                }
                for event in out.events.drain(..) {
                    on_output(Output::Event(event));
                }
            };
            if let Some(translator) = &mut translator {
                // The hub waits for a first sign of life before it says anything.
                out.events.push(json!({"type": "ready"}));
                translator.start(&mut out);
                pass(&mut out, &mut on_output);
            }
            let mut reader = BufReader::new(stdout);
            let mut line = Vec::new();
            let mut status = None;
            loop {
                tokio::select! {
                    // Only the hub drops the handle, and it has moved on.
                    _ = &mut killed => return,
                    Some(command) = commands.recv() => {
                        match &mut translator {
                            Some(translator) => translator.command(&command, &mut out),
                            None => out.write.push(command),
                        }
                        pass(&mut out, &mut on_output);
                    }
                    read = reader.read_until(b'\n', &mut line) => match read {
                        Ok(1..) => {
                            if let Ok(event @ Value::Object(_)) = serde_json::from_slice(&line) {
                                match &mut translator {
                                    Some(translator) => translator.output(&event, &mut out),
                                    None => out.events.push(event),
                                }
                                pass(&mut out, &mut on_output);
                            }
                            line.clear();
                        }
                        _ => break,
                    },
                    exited = child.wait(), if status.is_none() => status = Some(exited),
                    // A grandchild can hold the pipe open long after.
                    () = tokio::time::sleep(DRAIN), if status.is_some() => break,
                }
            }
            let status = match status {
                Some(status) => status,
                None => child.wait().await,
            };
            let complaint = tokio::time::timeout(DRAIN, complaint).await.ok().and_then(Result::ok);
            let status = status.map_or_else(|e| e.to_string(), |s| s.to_string());
            on_output(Output::Exited(status, complaint.unwrap_or_default()));
        });
        Ok(Self { input, _kill: kill })
    }

    pub fn write(&self, command: &Value) {
        self.input.send(command.clone()).ok();
    }
}

/// Where a program is. A service gets a short `PATH`, so the usual places for
/// agents are looked in as well.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let home = std::env::home_dir().unwrap_or_default();
    let usual = [".local/bin", ".opencode/bin", ".bun/bin", ".npm-global/bin", ".cargo/bin", ".volta/bin"];
    let usual = usual.iter().map(|place| home.join(place));
    let system = ["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from);
    let npm = std::env::var_os("APPDATA").map(|data| PathBuf::from(data).join("npm"));
    let mut places = std::env::split_paths(&path).chain(usual).chain(system).chain(npm);
    // On Windows, npm puts a script for other shells beside the one that runs.
    let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    places.find_map(|place| {
        endings.iter().map(|ending| place.join(format!("{name}{ending}"))).find(|file| file.is_file())
    })
}

/// What to run for a program, and with which first argument. Scripts of npm on
/// Windows cannot be given text of several lines, so what they start is started
/// instead.
fn script_of(program: &Path) -> (PathBuf, Option<PathBuf>) {
    let is_script = program.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("cmd"));
    let text = if is_script { std::fs::read_to_string(program).unwrap_or_default() } else { String::new() };
    match (started_by(&text), program.parent()) {
        (Some(inner), Some(folder)) => {
            let inner = folder.join(inner);
            match inner.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("exe")) {
                true => (inner, None),
                false => (
                    Some(folder.join("node.exe")).filter(|n| n.is_file()).unwrap_or_else(|| "node".into()),
                    Some(inner),
                ),
            }
        }
        _ => (program.to_owned(), None),
    }
}

/// The path in the last line of a script of npm: `"%dp0%\node_modules\…" %*`.
fn started_by(script: &str) -> Option<&str> {
    let line = script.lines().rev().find(|line| line.contains("%*"))?;
    let (_, rest) = line.rsplit_once("%dp0%\\")?;
    rest.split_once('"').map(|(path, _)| path)
}

#[cfg(test)]
mod script_tests {
    use super::started_by;

    #[test]
    fn scripts_of_npm_say_what_they_start() {
        let script = "@ECHO off\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n)\r\n\
                      endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\pi\\cli.js\" %*\r\n";
        assert_eq!(started_by(script), Some("node_modules\\pi\\cli.js"));
        assert_eq!(started_by("@echo hello"), None);
    }
}
