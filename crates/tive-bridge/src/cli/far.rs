//! `tive` for another computer: which one is meant, the way there, and what goes
//! over it. The list of them is the one of the app.

use std::io::IsTerminal as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail};
use futures_util::FutureExt as _;
use serde_json::{Value, json};
use tive_core::client::{Client, Event};
use tive_core::computers::{self, Book, Computer};
use tive_core::remote::{self, Tunnels};
use tive_core::ssh::{self, Asker, Place};
use tokio::sync::mpsc::UnboundedSender;

use super::bridge::Bridge;
use super::words::Words;
use crate::failure::{Code, Failure};

/// Looking for a computer somewhere on the internet takes longer than asking `ssh`.
const PATIENCE: Duration = Duration::from_secs(40);

/// Which computer the whole command is about, and in which folder there.
static ON: OnceLock<(String, Option<String>)> = OnceLock::new();

pub fn list() -> PathBuf {
    super::state().join("computers.json")
}

/// `--on NAME[:FOLDER]`, anywhere before what is run, said or typed.
pub fn take(words: &mut Words) -> anyhow::Result<()> {
    let end = words.0.iter().position(|word| word == "--").unwrap_or(words.0.len());
    let Some(at) = words.0[..end].iter().position(|word| word == "--on" || word.starts_with("--on=")) else {
        return Ok(());
    };
    let word = words.0.remove(at);
    let wanted = match word.strip_prefix("--on=") {
        Some(wanted) => wanted.to_owned(),
        None if at + 1 < end => words.0.remove(at),
        None => bail!(Failure::new(Code::BadRequest, "--on needs the name of a computer after it")),
    };
    let (name, folder) = apart(&wanted).unwrap_or((wanted, None));
    ON.set((name, folder)).ok();
    Ok(())
}

pub fn wanted() -> Option<&'static (String, Option<String>)> {
    ON.get()
}

/// `mini:~/dev` is a folder on a computer. Not `C:\\dev`, nor the port of `ssh://`.
pub fn apart(text: &str) -> Option<(String, Option<String>)> {
    if text.starts_with("ssh://") {
        return Some((text.to_owned(), None));
    }
    let (name, folder) = text.split_once(':')?;
    let is_drive = cfg!(windows) && name.len() == 1;
    (!is_drive && !name.is_empty() && !name.contains(['/', '\\']))
        .then(|| (name.to_owned(), Some(folder.to_owned()).filter(|folder| !folder.is_empty())))
}

/// A path as people write it: here, or `computer:path`.
pub enum At {
    Here(PathBuf),
    There(String, String),
}

impl At {
    pub fn parse(text: &str) -> Self {
        // A file here can have such a name too, and is then what is meant.
        match apart(text).filter(|_| !Path::new(text).exists() && !text.starts_with("ssh://")) {
            Some((name, path)) => At::There(name, path.unwrap_or_else(|| "~".into())),
            None => At::Here(text.into()),
        }
    }
}

/// The computer of that name, or one that only `ssh` knows.
pub fn find(name: &str) -> anyhow::Result<Computer> {
    let book = Book::load(&list());
    if let Some(found) = book.find(name) {
        return Ok(found.clone());
    }
    if let Some(place) = Place::parse(name).filter(|_| name.contains('@') || name.starts_with("ssh://")) {
        return Ok(Computer::by_ssh(&place, None));
    }
    let known: Vec<_> = book.computers.iter().map(|computer| computer.name.clone()).collect();
    let known = if known.is_empty() { "none is known yet".into() } else { format!("there is {}", known.join(", ")) };
    let why = Failure::new(Code::NotFound, format!("no computer is called “{name}”: {known}"));
    Err(why.with_next("tive computer add user@host").into())
}

/// The way to another computer, which ends when it is dropped.
pub struct Far {
    pub computer: Computer,
    client: Client,
    pub tunnels: Tunnels,
    pub home: Option<String>,
    /// What came before anyone asked for it.
    early: std::collections::VecDeque<Value>,
    _wake: UnboundedSender<()>,
    _key: Option<std::fs::File>,
}

impl Far {
    pub async fn connect(computer: Computer, what: &str) -> anyhow::Result<Self> {
        may_use(&computer, what).await?;
        let mut key_file = None;
        let (mut client, wake, tunnels) = match computer.ssh() {
            Some(place) => {
                let is_person = !is_agent() && std::io::stderr().is_terminal() && std::io::stdin().is_terminal();
                let asker = if is_person { Asker::Terminal } else { Asker::Nobody };
                ssh::connect_as("tive", place, crate::config::hostname(), &ssh::Shared::default(), asker)
            }
            None => {
                let (key, file) = own_key()?;
                key_file = Some(file);
                remote::connect(remote::Bridge {
                    id: computer.id.clone(),
                    relay: computer.relay.clone(),
                    key,
                    name: crate::config::hostname(),
                    code: None,
                    from_computer: true,
                    also: Vec::new(),
                })
            }
        };
        let name = computer.name.clone();
        let by_ssh = computer.ssh().is_some();
        let first = async {
            loop {
                match client.events.recv().await {
                    Some(Event::Frame(frame)) => return Ok(frame),
                    Some(Event::Connected) => {}
                    Some(Event::Refused(why)) => {
                        let missing = why == ssh::Trouble::NotThere.to_string();
                        let failure = Failure::new(Code::Away, format!("{name}: {why}"));
                        return Err(match () {
                            () if missing => failure.with_next(format!("tive computer setup {name}")),
                            () if by_ssh => failure.with_next("see whether ssh gets there by itself"),
                            () => failure.with_next(
                                "open Tive here and look at that computer once, so that it knows commands too",
                            ),
                        });
                    }
                    Some(Event::Disconnected(why)) => {
                        return Err(Failure::new(Code::Away, format!("cannot reach {name}: {why}"))
                            .with_next("see whether it is on: tive computer check"));
                    }
                    None => return Err(Failure::new(Code::Away, format!("cannot reach {name}"))),
                }
            }
        };
        // A person who is asked for a passphrase may take their time.
        let hello = match by_ssh {
            true => first.await?,
            false => tokio::time::timeout(PATIENCE, first)
                .await
                .map_err(|_| Failure::new(Code::Away, format!("{name} does not answer")))??,
        };
        let home = hello["home"].as_str().map(str::to_owned);
        Ok(Self { computer, client, tunnels, home, early: Default::default(), _wake: wake, _key: key_file })
    }

    pub async fn to(name: &str, what: &str) -> anyhow::Result<Self> {
        Self::connect(find(name)?, what).await
    }

    pub fn say(&self, command: Value) -> anyhow::Result<()> {
        self.client.commands.send(command).map_err(|_| Failure::new(Code::Away, "the connection is gone").into())
    }

    /// The next frame. A connection that breaks is an end: nobody knows what was done by then.
    pub async fn hear(&mut self) -> anyhow::Result<Option<Value>> {
        if let Some(frame) = self.early.pop_front() {
            return Ok(Some(frame));
        }
        loop {
            match self.client.events.recv().await {
                Some(Event::Frame(frame)) => return Ok(Some(frame)),
                Some(Event::Connected) => {}
                Some(Event::Disconnected(why) | Event::Refused(why)) => {
                    bail!(Failure::new(Code::Away, format!("{}: {why}", self.computer.name)));
                }
                None => return Ok(None),
            }
        }
    }

    /// A whole path there. One that starts nowhere is meant from the home.
    pub fn place(&self, path: &str) -> anyhow::Result<String> {
        if path.starts_with('/') || path.get(1..3).is_some_and(|start| start == ":\\" || start == ":/") {
            return Ok(path.to_owned());
        }
        let home = self.home.as_deref().context("that computer is too old to say where its home is")?;
        Ok(Self::whole(path, home))
    }

    pub fn whole(path: &str, home: &str) -> String {
        if path.starts_with('/') || path.get(1..2) == Some(":") {
            return path.to_owned();
        }
        let rest = path.strip_prefix('~').unwrap_or(path).trim_start_matches('/');
        if rest.is_empty() { home.to_owned() } else { format!("{}/{rest}", home.trim_end_matches('/')) }
    }

    /// The folder there that a command is about: the one that was named, the same as
    /// here seen from the home, or the home.
    pub async fn folder(&mut self, named: Option<&str>) -> anyhow::Result<String> {
        if let Some(named) = named {
            let folder = self.place(named)?;
            if !self.is_folder(&folder).await? {
                let why = format!("there is no folder {folder} on {}", self.computer.name);
                bail!(Failure::new(Code::NotFound, why));
            }
            return Ok(folder);
        }
        let here = std::env::current_dir().unwrap_or_default();
        let home = std::env::home_dir().unwrap_or_default();
        if let Ok(rest) = here.strip_prefix(&home) {
            let same = self.place(&format!("~/{}", rest.to_string_lossy().replace('\\', "/")))?;
            if self.is_folder(&same).await? {
                return Ok(same);
            }
        }
        self.place("~")
    }

    async fn is_folder(&mut self, folder: &str) -> anyhow::Result<bool> {
        self.say(json!({"type": "project", "id": "far-folder", "sid": "", "cwd": folder}))?;
        let mut passed = Vec::new();
        let answer = tokio::time::timeout(PATIENCE, async {
            while let Some(frame) = self.hear().await? {
                if frame["id"] == "far-folder" {
                    return Ok(frame["folder"].is_string());
                }
                passed.push(frame);
            }
            bail!(Failure::new(Code::Away, "the connection is gone"))
        })
        .await
        .map_err(|_| Failure::new(Code::Timeout, "the other computer does not answer"))?;
        self.early.extend(passed);
        answer
    }

    /// How long a question takes there and back.
    pub async fn time(&mut self) -> anyhow::Result<Duration> {
        let mut best = Duration::MAX;
        for _ in 0..3 {
            let asked = Instant::now();
            self.say(json!({"type": "ping"}))?;
            while self.hear().await?.context("the connection is gone")?["type"] != "pong" {}
            best = best.min(asked.elapsed());
        }
        Ok(best)
    }

    /// What arrived by now and nobody wants.
    pub fn drain(&mut self) {
        while self.client.events.recv().now_or_never().flatten().is_some() {}
        self.early.clear();
    }
}

/// Whether an agent runs this, and not a person.
pub fn is_agent() -> bool {
    std::env::var_os("TIVE_CHAT").is_some_and(|chat| !chat.is_empty())
}

/// The limits of an agent are about this computer, so the user decides about others.
async fn may_use(computer: &Computer, what: &str) -> anyhow::Result<()> {
    if !is_agent() {
        return Ok(());
    }
    let what = format!("{}\n\n{what}", computer.way());
    Bridge::here().await?.ask("computer_ask", json!({"computer": computer.name, "what": what})).await?;
    Ok(())
}

/// One of the keys of commands that no other command uses now.
fn own_key() -> anyhow::Result<([u8; 32], std::fs::File)> {
    let Some(key) = Book::load(&list()).key else { bail!("this computer has no key yet: add the other one again") };
    let folder = super::state().join("command-keys");
    crate::config::private_folder(&folder)?;
    for number in 0..computers::KEYS {
        let file = std::fs::File::create(folder.join(number.to_string()))?;
        if file.try_lock().is_ok() {
            return Ok((computers::command_key(&key, number), file));
        }
    }
    bail!(Failure::new(Code::Conflict, "too many commands talk to other computers at once"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_and_its_folder_are_told_apart() {
        let split = |text: &str| apart(text).map(|(name, folder)| format!("{name} {}", folder.unwrap_or_default()));
        assert_eq!(split("mini:~/dev").as_deref(), Some("mini ~/dev"));
        assert_eq!(split("ann@mini:").as_deref(), Some("ann@mini "));
        assert_eq!(split("ssh://mini:22").as_deref(), Some("ssh://mini:22 "));
        assert_eq!((split("mini"), split("./a:b"), split(":x")), (None, None, None));
    }
}
