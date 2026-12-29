//! What `tive` is: a program that asks the running bridge. This is the way in,
//! and how a name or the end of an id becomes the one thing that was meant.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context as _, bail, ensure};
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

use crate::failure::{Code, Failure};

/// How long a command waits for an answer that needs no one else.
const PATIENCE: Duration = Duration::from_secs(45);

/// Without a service, and so without the app, Tive runs while it is used. One that is a service and does not
/// run was stopped by somebody. Agents start nothing of that kind.
fn may_start() -> bool {
    let is_test = std::env::var_os("TIVE_HOME").is_some() && std::env::var_os("TIVE_STARTS").is_none();
    !is_test && !super::far::is_agent() && !tive_core::service::Service::of_this_mac().is_installed()
}

/// Where the bridge of this user keeps its things.
pub fn state() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    std::env::var_os("TIVE_HOME").map_or_else(|| home.join(".tivecode"), PathBuf::from)
}

/// The port of the bridge, and its token as it goes into an address.
pub fn known(state: &std::path::Path) -> anyhow::Result<(u16, String)> {
    let said = Failure::new(Code::Away, "Tive is not set up on this computer");
    let config = std::fs::read(state.join("config.json")).map_err(|_| anyhow::Error::from(said))?;
    let config: Value = serde_json::from_slice(&config)?;
    let token = config["token"].as_str().unwrap_or_default();
    let token = percent_encoding::utf8_percent_encode(token, percent_encoding::NON_ALPHANUMERIC);
    Ok((config["port"].as_u64().and_then(|port| u16::try_from(port).ok()).unwrap_or(8787), token.to_string()))
}

/// The bridge of this computer, or that of another.
enum Way {
    Here(WebSocketStream<TcpStream>),
    There(Box<super::far::Far>),
}

pub struct Bridge {
    way: Way,
    /// What every request says about where it comes from.
    pub project: Value,
    asked: u64,
}

impl Bridge {
    /// The one that the command is about.
    pub async fn connect() -> anyhow::Result<Self> {
        let Some((name, folder)) = super::far::wanted() else { return Self::here().await };
        let what = format!("tive {}", std::env::args().skip(1).collect::<Vec<_>>().join(" "));
        let mut far = super::far::Far::to(name, &what).await?;
        let cwd = far.folder(folder.as_deref()).await?;
        // The chats of here mean nothing there.
        Ok(Self { way: Way::There(Box::new(far)), project: json!({"sid": "", "cwd": cwd}), asked: 0 })
    }

    /// Another one than the command is about.
    pub async fn to(name: &str, what: &str) -> anyhow::Result<Self> {
        let far = super::far::Far::to(name, what).await?;
        let cwd = far.place("~")?;
        Ok(Self { way: Way::There(Box::new(far)), project: json!({"sid": "", "cwd": cwd}), asked: 0 })
    }

    /// Whether a connection that is lost comes back by itself.
    pub fn is_far(&self) -> bool {
        matches!(self.way, Way::There(_))
    }

    /// Where the user has their folders.
    pub fn home(&self) -> Option<String> {
        match &self.way {
            Way::Here(_) => std::env::home_dir().map(|home| home.to_string_lossy().into_owned()),
            Way::There(far) => far.home.clone(),
        }
    }

    pub async fn here() -> anyhow::Result<Self> {
        let there = known(&state());
        let stream = match &there {
            Ok((port, _)) => TcpStream::connect(("127.0.0.1", *port)).await.ok(),
            Err(_) => None,
        };
        let (stream, (port, token)) = match (stream, there) {
            (Some(stream), Ok(known)) => (stream, known),
            (_, there) if !may_start() => {
                there?;
                let why = "cannot reach Tive; is it running? (a sandbox may also forbid it)";
                bail!(Failure::new(Code::Away, why));
            }
            _ => {
                eprintln!("tive: starts here, until nobody needs it any more; to have it stay: tive service install");
                crate::reach::ensure(&state()).await?;
                let known = known(&state())?;
                (TcpStream::connect(("127.0.0.1", known.0)).await?, known)
            }
        };
        let url = format!("ws://127.0.0.1:{port}/?token={token}");
        let (socket, _) = tokio_tungstenite::client_async(url, stream)
            .await
            .map_err(|_| Failure::new(Code::Away, "Tive does not let us in"))?;
        let sid = std::env::var("TIVE_CHAT").unwrap_or_default();
        let mut project = json!({"sid": sid, "cwd": std::env::current_dir()?});
        if sid == crate::translate::SHARED {
            project["sid"] = "".into();
            project["native"] = std::env::var("OPENCODE_SESSION_ID").unwrap_or_default().into();
        }
        Ok(Self { way: Way::Here(socket), project, asked: 0 })
    }

    pub async fn say(&mut self, command: Value) -> anyhow::Result<()> {
        match &mut self.way {
            Way::Here(socket) => Ok(socket.send(Message::text(command.to_string())).await?),
            Way::There(far) => far.say(command),
        }
    }

    /// The next frame, or none if the bridge went away.
    pub async fn hear(&mut self) -> anyhow::Result<Option<Value>> {
        let socket = match &mut self.way {
            Way::Here(socket) => socket,
            Way::There(far) => return far.hear().await,
        };
        while let Some(message) = socket.next().await {
            if let Message::Text(text) = message? {
                return Ok(Some(serde_json::from_str(&text)?));
            }
        }
        Ok(None)
    }

    /// Sends a command and waits for its answer, which may be an error frame.
    pub async fn answer(&mut self, kind: &str, fields: Value) -> anyhow::Result<Value> {
        self.asked += 1;
        let id = format!("cli-{}", self.asked);
        let mut command = self.project.clone();
        for (key, value) in fields.as_object().into_iter().flatten() {
            command[key] = value.clone();
        }
        (command["type"], command["id"]) = (kind.into(), id.clone().into());
        self.say(command).await?;
        // The user may be asked first.
        let patience = match kind {
            "terminal_type" | "terminal_new" | "browser" | "block_tell" | "plugin_call" | "view_open"
            | "plugin_share" | "plugin_undo" | "plugin_picture" | "plugin_check" | "start_beside" | "tab_use"
            | "secret_request" | "block_open" | "block_call" | "terminal_again" | "computer_ask" => {
                Duration::from_secs(300)
            }
            "action" => Duration::from_secs(300),
            _ => PATIENCE,
        };
        let answered = async {
            while let Some(frame) = self.hear().await? {
                // The list of terminals has no id.
                if frame["id"] == *id || (kind == "terminals" && frame["type"] == "terminals") {
                    return Ok(frame);
                }
            }
            bail!(Failure::new(Code::Away, "Tive went away"))
        };
        let frame = tokio::time::timeout(patience, answered)
            .await
            .map_err(|_| Failure::new(Code::Timeout, "Tive does not answer"))??;
        Ok(frame)
    }

    /// The same, but a failure of the bridge comes back as one.
    pub async fn ask(&mut self, kind: &str, fields: Value) -> anyhow::Result<Value> {
        let frame = self.answer(kind, fields).await?;
        if let Some(why) = frame["error"].as_str().or(frame["message"].as_str().filter(|_| frame["type"] == "error")) {
            let code = frame["code"].as_str().map(Code::parse).unwrap_or_else(|| crate::failure::code_of(why));
            let next = frame["next"].as_str().map(str::to_owned);
            let failure = Failure { code, message: why.to_owned(), next };
            return Err(failure.into());
        }
        Ok(frame)
    }

    /// The folder that this command is about, as the bridge sees it.
    pub async fn folder(&mut self) -> anyhow::Result<PathBuf> {
        let frame = self.ask("project", json!({})).await?;
        Ok(frame["folder"].as_str().map_or_else(|| std::env::current_dir().unwrap_or_default(), PathBuf::from))
    }

    pub async fn blocks(&mut self) -> anyhow::Result<Vec<Value>> {
        Ok(self.ask("blocks", json!({})).await?["blocks"].as_array().cloned().unwrap_or_default())
    }

    pub async fn terminals(&mut self) -> anyhow::Result<Vec<Value>> {
        let folder = self.ask("project", json!({})).await?["folder"].clone();
        let all = self.ask("terminals", json!({})).await?["terminals"].as_array().cloned().unwrap_or_default();
        Ok(all.into_iter().filter(|terminal| terminal["folder"] == folder).collect())
    }

    /// The one block that a name or the end of an id means.
    pub async fn block(&mut self, wanted: &str) -> anyhow::Result<Value> {
        let all = self.blocks().await?;
        let what = pick(&all, wanted, "block")?;
        Ok(what.clone())
    }

    pub async fn block_id(&mut self, wanted: &str) -> anyhow::Result<String> {
        Ok(self.block(wanted).await?["id"].as_str().unwrap_or_default().to_owned())
    }

    pub async fn terminal(&mut self, wanted: &str) -> anyhow::Result<String> {
        let all = self.terminals().await?;
        Ok(pick(&all, wanted, "terminal")?["id"].as_str().unwrap_or_default().to_owned())
    }

    pub async fn pages(&mut self) -> anyhow::Result<Vec<Value>> {
        Ok(self.ask("pages", json!({})).await?["pages"].as_array().cloned().unwrap_or_default())
    }

    pub async fn views(&mut self) -> anyhow::Result<Vec<Value>> {
        Ok(self.ask("views", json!({})).await?["views"].as_array().cloned().unwrap_or_default())
    }

    /// What an agent said last, or what a view shows.
    pub async fn said(&mut self, block: &str, lines: u64) -> anyhow::Result<String> {
        let frame = self.ask("block_text", json!({"block": block, "lines": lines})).await?;
        let made = frame["pictures"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let made: String = made.map(|path| format!("\n{path}")).collect();
        let made =
            if made.is_empty() { made } else { format!("\n\nPictures it made, which the user already sees:{made}") };
        Ok(plain(frame["text"].as_str().unwrap_or_default()) + &made)
    }

    pub async fn text(&mut self, id: &str, lines: u64) -> anyhow::Result<String> {
        let frame = self.ask("terminal_text", json!({"terminal": id, "lines": lines})).await?;
        Ok(plain(frame["text"].as_str().unwrap_or_default()))
    }
}

/// What a terminal or a page shows, without what a terminal would act on.
pub fn plain(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect()
}

/// The one thing of a list that a name, a title or the end of an id means.
///
/// Names are compared without case, and an id may be given as its start, which is
/// what `tive list` shows of it. When several fit, it says which.
pub fn pick<'a>(all: &'a [Value], wanted: &str, what: &str) -> anyhow::Result<&'a Value> {
    let wanted = wanted.trim();
    ensure!(!wanted.is_empty(), "say which {what}; see: tive list");
    if let Some(one) = all.iter().find(|one| field(one, "id") == wanted) {
        return Ok(one);
    }
    let is_named = |one: &&Value| names_of(one).iter().any(|name| name.eq_ignore_ascii_case(wanted));
    if let Some(one) = all.iter().find(is_named) {
        return Ok(one);
    }
    // The end of an id, or the start of a name: whichever fits one thing.
    let fits =
        |one: &&Value| field(one, "id").starts_with(wanted) || names_of(one).iter().any(|name| said_as(name, wanted));
    let mut fitting = all.iter().filter(fits);
    match (fitting.next(), fitting.next()) {
        (Some(one), None) => Ok(one),
        (None, _) => Err(Failure::new(Code::NotFound, format!("nothing here is called “{wanted}”"))
            .with_next("see what there is with: tive list")
            .into()),
        (Some(..), Some(_)) => {
            let mut names: Vec<String> = all
                .iter()
                .filter(fits)
                .take(4)
                .map(|one| {
                    let id = field(one, "id");
                    let name = names_of(one).first().map(|name| format!(" ({name})")).unwrap_or_default();
                    format!("{}{name}", short(id))
                })
                .collect();
            names.sort();
            names.dedup();
            Err(Failure::new(Code::Conflict, format!("several fit “{wanted}”: {}", names.join(", ")))
                .with_next("say more of the id, or the whole name")
                .into())
        }
    }
}

/// A field of what the bridge sent, empty when it is not there.
fn field<'a>(one: &'a Value, key: &str) -> &'a str {
    one[key].as_str().unwrap_or_default()
}

/// What it is called: by the bridge, or by the command it runs.
fn names_of(one: &Value) -> Vec<String> {
    let names = ["name", "title", "activity"].into_iter().map(|key| field(one, key));
    let command = one["job"]["command"].as_str().unwrap_or_default();
    names.chain([command]).filter(|name| !name.is_empty()).map(str::to_owned).collect()
}

/// Whether a name starts the way it was given, without case.
fn said_as(name: &str, wanted: &str) -> bool {
    name.to_lowercase().starts_with(&wanted.to_lowercase())
}

pub use super::out::short;

/// Whether this is one of ours, and so one of the two words that follow.
pub fn one_of<'a>(wanted: &str, all: &[&'a str]) -> Option<&'a str> {
    all.iter().copied().find(|one| one.eq_ignore_ascii_case(wanted))
}

/// That it has to be a whole number.
pub fn number(wanted: &str, what: &str) -> anyhow::Result<u64> {
    wanted.parse().with_context(|| format!("{what} has to be a number, not “{wanted}”"))
}
