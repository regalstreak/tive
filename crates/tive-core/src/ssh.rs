//! The way to a bridge on another computer that `ssh` gets to, with the user's own
//! keys, agent and settings: it is their `ssh` that runs. On the other side it
//! starts `tive reach`, which joins its pipes with the bridge there. All else goes
//! through these pipes, so nothing has to be open to the network, and no port
//! or token of that computer is ever seen here.
//!
//! What `ssh` asks (a passphrase, whether a key of a computer is right) is asked in
//! the app: `ssh` starts the program named in `SSH_ASKPASS`, which is this one
//! again, and that asks whoever started the `ssh`.

use std::io::{Error, Read as _, Result, Write as _};
use std::net::Ipv4Addr;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{
    AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader, ReadBuf,
};
use tokio::net::TcpListener;
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, timeout};

use crate::client::{Client, Event};
use crate::mux::{Mux, Side, WeakMux};
use crate::remote::{Line, Tunnels, read, write};

/// Said by the other side before anything of ours, as startup files print things too.
pub const READY: &str = "TIVE REACH 1 ";
/// Where Tive is on a computer, seen from the home folder, in which `ssh` starts.
const PROGRAM: &str = ".tivecode/bin/tive";
/// Where the program that asks finds who wants to know.
const ASKS: &str = "TIVE_ASKS";
/// How long the other side may take once nothing is asked any more.
const PATIENCE: Duration = Duration::from_secs(60);
const RETRY: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(30));
const PING_EVERY: Duration = Duration::from_secs(10);
const DEAD_AFTER: Duration = Duration::from_secs(25);
/// The same when someone just came back to it.
const DEAD_AFTER_WAKING: Duration = Duration::from_secs(4);

/// A computer as `ssh` knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// `host` or `user@host`, or a name from the settings of ssh.
    pub host: String,
    pub port: Option<u16>,
    /// Where Tive is there, if not at the usual place.
    pub program: Option<String>,
}

impl Place {
    /// `ssh://user@host:22/path/to/tive`, `user@host`, or what one would type: `ssh -p 22 host`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (host, port, program) = if let Some(rest) = text.strip_prefix("ssh://") {
            let (place, path) = rest.split_once('/').map_or((rest, None), |(place, path)| (place, Some(path)));
            let (user, at) = place.rsplit_once('@').map_or((None, place), |(user, at)| (Some(user), at));
            let (host, port) = match at.strip_prefix('[') {
                Some(inner) => {
                    let (host, rest) = inner.split_once(']')?;
                    (host, rest.strip_prefix(':'))
                }
                None => at.split_once(':').map_or((at, None), |(host, port)| (host, Some(port))),
            };
            let port = port.filter(|port| !port.is_empty()).map(str::parse).transpose().ok()?;
            let host = user.map_or_else(|| host.to_owned(), |user| format!("{user}@{host}"));
            let path = path.filter(|path| !path.is_empty());
            let path = path.map(|path| if path.starts_with('~') { path.to_owned() } else { format!("/{path}") });
            (host, port, path)
        } else {
            let mut words: Vec<_> = text.split_whitespace().collect();
            let mut port = None;
            if words.first() == Some(&"ssh") {
                words.remove(0);
                if let Some(at) = words.iter().position(|word| *word == "-p") {
                    port = Some(words.get(at + 1)?.parse().ok()?);
                    words.drain(at..at + 2);
                }
            }
            let [host] = words[..] else { return None };
            (host.to_owned(), port, None)
        };
        // Neither an option for ssh, nor anything a shell would act on.
        let plain = |text: &str, more: &str| text.chars().all(|c| c.is_alphanumeric() || more.contains(c));
        let is_host = !host.is_empty() && !host.starts_with('-') && !host.ends_with('@') && plain(&host, "@._-:%+");
        let is_program = program.as_ref().is_none_or(|path| plain(path, "/._~+-"));
        (is_host && is_program).then_some(Self { host, port, program })
    }

    /// What to call it until it has a name.
    pub fn name(&self) -> String {
        let host = self.host.rsplit('@').next().unwrap_or_default();
        if host.parse::<std::net::IpAddr>().is_ok() {
            return host.to_owned();
        }
        host.split('.').next().unwrap_or_default().to_owned()
    }

    /// An `ssh` that runs a command there. `TIVE_SSH` is another program, or this
    /// one with options, such as `ssh -F file`. A quiet one fails instead of asking.
    pub fn command(&self, there: &str, quiet: bool) -> Command {
        let ssh = std::env::var("TIVE_SSH").ok().filter(|ssh| !ssh.trim().is_empty()).unwrap_or_else(|| "ssh".into());
        let mut words = ssh.split_whitespace();
        let mut command = Command::new(words.next().unwrap_or("ssh"));
        command.args(words).arg("-T");
        // Forwards of the user's settings are for their own sessions, whose ports they would take.
        for option in [
            "ClearAllForwardings=yes",
            "RemoteCommand=none",
            "RequestTTY=no",
            "ConnectTimeout=15",
            "ServerAliveInterval=10",
            "ServerAliveCountMax=3",
        ] {
            command.args(["-o", option]);
        }
        if quiet {
            command.args(["-o", "BatchMode=yes"]);
        }
        if let Some(port) = self.port {
            command.arg("-p").arg(port.to_string());
        }
        command.arg("--").arg(&self.host).arg(there).kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000);
        command
    }

    /// `tive` there, with these words, which have to be plain.
    pub fn tive(&self, words: &str) -> String {
        match &self.program {
            Some(program) => format!("{program} {words}"),
            // In quotes, the shell of Windows takes the slashes too.
            None => format!("\"{PROGRAM}\" {words}"),
        }
    }
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (user, host) = self.host.rsplit_once('@').map_or(("", &*self.host), |(user, host)| (user, host));
        let at = if user.is_empty() { "" } else { "@" };
        let host = if host.contains(':') { format!("[{host}]") } else { host.to_owned() };
        write!(f, "ssh://{user}{at}{host}")?;
        self.port.map_or(Ok(()), |port| write!(f, ":{port}"))?;
        let Some(program) = &self.program else { return Ok(()) };
        write!(f, "{}{program}", if program.starts_with('/') { "" } else { "/" })
    }
}

// --- what ssh asks ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wants {
    /// A passphrase, a password or a code.
    Secret,
    /// Yes or no.
    Consent,
    /// Nothing; such as that a key has to be touched.
    Nothing,
}

/// Something `ssh` wants to know from the user. Dropped, it counts as a no.
#[derive(Debug)]
pub struct Question {
    pub text: String,
    pub wants: Wants,
    answer: oneshot::Sender<Option<String>>,
}

impl Question {
    /// None if the user does not want to say. For a yes, any text will do.
    pub fn answer(self, answer: Option<String>) {
        self.answer.send(answer).ok();
    }

    /// `ssh` does not wait for it any more.
    pub fn is_over(&self) -> bool {
        self.answer.is_closed()
    }
}

/// Who is asked.
#[derive(Clone)]
pub enum Asker {
    /// `ssh` asks by itself, in the terminal it is run in.
    Terminal,
    /// Nobody is there: whatever would have to be asked fails.
    Nobody,
    App(Arc<dyn Fn(Question) + Send + Sync>),
}

fn wanted(text: &str, hint: Option<&str>) -> Wants {
    match hint {
        Some("none") => Wants::Nothing,
        Some("confirm") => Wants::Consent,
        _ if text.contains("(yes/no") => Wants::Consent,
        _ => Wants::Secret,
    }
}

/// Whether this process is the one that `ssh` started to ask something.
pub fn is_asking() -> bool {
    std::env::var_os(ASKS).is_some()
}

/// Asks it, prints the answer, and returns what to exit with.
pub fn ask() -> i32 {
    let asked = || -> Result<Option<String>> {
        let door = std::env::var(ASKS).map_err(Error::other)?;
        let (port, secret) = door.split_once(' ').ok_or_else(|| Error::other("no door"))?;
        let port = port.parse::<u16>().map_err(Error::other)?;
        let mut stream = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        let text = std::env::args().nth(1).unwrap_or_default();
        let hint = std::env::var("SSH_ASKPASS_PROMPT").ok();
        stream.write_all(format!("{}\n", json!({"secret": secret, "text": text, "hint": hint})).as_bytes())?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer)?;
        Ok(serde_json::from_str::<Value>(&answer)?["answer"].as_str().map(str::to_owned))
    };
    match asked() {
        Ok(Some(answer)) => {
            println!("{answer}");
            0
        }
        _ => 1,
    }
}

/// Where the programs come that ask for `ssh`.
struct Door {
    listener: TcpListener,
    secret: String,
}

impl Door {
    async fn open() -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        Ok(Self { listener, secret: uuid::Uuid::new_v4().simple().to_string() })
    }

    fn lead(&self, command: &mut Command) -> Result<()> {
        // Tests are not a program that can ask.
        let program = std::env::var_os("TIVE_ASKPASS").map_or_else(std::env::current_exe, |path| Ok(path.into()))?;
        command.env("SSH_ASKPASS", program).env("SSH_ASKPASS_REQUIRE", "force");
        command.env(ASKS, format!("{} {}", self.listener.local_addr()?.port(), self.secret));
        Ok(())
    }

    /// Asks one after another. True if the user said no to one.
    async fn next(&self, app: &Arc<dyn Fn(Question) + Send + Sync>) -> Result<bool> {
        let (stream, _) = self.listener.accept().await?;
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        timeout(Duration::from_secs(5), (&mut stream).take(64 << 10).read_line(&mut line)).await??;
        let said: Value = serde_json::from_str(&line).unwrap_or_default();
        if said["secret"] != *self.secret {
            return Ok(false);
        }
        let text = said["text"].as_str().unwrap_or_default().trim().to_owned();
        let wants = wanted(&text, said["hint"].as_str());
        let (answer, answered) = oneshot::channel();
        app(Question { text, wants, answer });
        // It goes away when the key was touched, or ssh gave up.
        let answer = tokio::select! {
            answer = answered => answer.ok().flatten(),
            _ = stream.read_u8() => return Ok(false),
        };
        let is_no = answer.is_none() && wants != Wants::Nothing;
        let answer = answer.map(|answer| if wants == Wants::Consent { "yes".into() } else { answer });
        let mut stream = stream.into_inner();
        stream.write_all(json!({"answer": answer}).to_string().as_bytes()).await?;
        stream.shutdown().await?;
        Ok(is_no)
    }
}

// --- getting there ---

/// Why it did not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// `ssh` got there, but Tive is not there.
    NotThere,
    /// Trying again by itself would not help, and could lock the user out.
    Refused(String),
    /// As with a network that is gone.
    Lost(String),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::NotThere => f.write_str("Tive is not set up on that computer"),
            Trouble::Refused(why) | Trouble::Lost(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Trouble {}

/// What went wrong, from what `ssh` printed and ended with.
fn trouble(code: Option<i32>, said: &str) -> Trouble {
    let has = |words: &[&str]| words.iter().any(|word| said.contains(word));
    let last = said.lines().map(str::trim).rfind(|line| !line.is_empty()).unwrap_or("ssh ended").to_owned();
    // 255 is what ssh itself ends with, everything else is of the other side.
    if code == Some(255) {
        if has(&["IDENTIFICATION HAS CHANGED"]) {
            return Trouble::Refused(
                "That computer has another key than the last time. If it was set up anew, that is why; if not, someone \
                 may be in between. `ssh` tells how to forget the old key."
                    .into(),
            );
        }
        if has(&["Permission denied", "Host key verification failed", "Too many authentication", "Bad configuration"]) {
            return Trouble::Refused(last);
        }
        return Trouble::Lost(last);
    }
    let is_missing = has(&["not found", "No such file", "not recognized", "cannot find", "Unknown command"]);
    if code == Some(127) || (code.is_some_and(|code| code != 0) && is_missing) {
        return Trouble::NotThere;
    }
    Trouble::Lost(last)
}

/// The pipes of the `ssh`, which ends when they are dropped.
struct Pipes {
    _ssh: Child,
    from: BufReader<ChildStdout>,
    to: ChildStdin,
}

impl AsyncRead for Pipes {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<Result<()>> {
        Pin::new(&mut self.from).poll_read(cx, buffer)
    }
}

impl AsyncWrite for Pipes {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<Result<usize>> {
        Pin::new(&mut self.to).poll_write(cx, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        Pin::new(&mut self.to).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        Pin::new(&mut self.to).poll_shutdown(cx)
    }
}

/// Keeps the end of what is printed.
fn overhear(mut from: impl AsyncRead + Send + Unpin + 'static) -> (Arc<Mutex<String>>, tokio::task::JoinHandle<()>) {
    let said = Arc::<Mutex<String>>::default();
    let kept = said.clone();
    let hearing = tokio::spawn(async move {
        let mut piece = [0; 4096];
        while let Ok(count @ 1..) = from.read(&mut piece).await {
            let mut said = kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            said.push_str(&String::from_utf8_lossy(&piece[..count]));
            if said.len() > 16 << 10 {
                let cut = said.char_indices().map(|(at, _)| at).find(|at| *at >= said.len() - (8 << 10));
                *said = said.split_off(cut.unwrap_or_default());
            }
        }
    });
    (said, hearing)
}

/// Connects, and returns what the bridge there says of itself.
pub async fn reach(place: &Place, asker: &Asker) -> std::result::Result<(Mux, Value), Trouble> {
    let lost = |error: Error| Trouble::Lost(error.to_string());
    let mut command = place.command(&place.tive("reach"), matches!(asker, Asker::Nobody));
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let door = match asker {
        Asker::App(app) => Some((Door::open().await.map_err(lost)?, app)),
        Asker::Terminal | Asker::Nobody => None,
    };
    if let Some((door, _)) = &door {
        door.lead(&mut command).map_err(lost)?;
    }
    let mut ssh = command.spawn().map_err(|error| Trouble::Refused(format!("ssh does not start: {error}")))?;
    let pipes = (ssh.stdin.take(), ssh.stdout.take(), ssh.stderr.take());
    let (Some(to), Some(from), Some(errors)) = pipes else { return Err(Trouble::Lost("no pipes".into())) };
    let (said, hearing) = overhear(errors);
    let mut from = BufReader::new(from);
    let mut said_no = false;
    let mut line = Vec::new();
    let mut until = Instant::now() + PATIENCE;
    let about = loop {
        let asked = async {
            match &door {
                Some((door, app)) => door.next(app).await,
                None => std::future::pending().await,
            }
        };
        // Who is asked may take as long as they like.
        let late = async {
            match asker {
                Asker::Terminal => std::future::pending().await,
                _ => tokio::time::sleep_until(until).await,
            }
        };
        // Reading a line can go on after it was interrupted: what there is stays in `line`.
        tokio::select! {
            read = from.read_until(b'\n', &mut line) => {
                if read.map_err(lost)? == 0 {
                    let status = ssh.wait().await.map_err(lost)?;
                    timeout(Duration::from_secs(1), hearing).await.ok();
                    if said_no {
                        return Err(Trouble::Refused("It was not answered, so nothing was connected".into()));
                    }
                    let said = said.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    return Err(trouble(status.code(), &said));
                }
                let text = String::from_utf8_lossy(&line);
                if let Some((_, about)) = text.split_once(READY) {
                    break serde_json::from_str(about.trim()).unwrap_or_default();
                }
                line.clear();
            }
            answered = asked => {
                said_no |= answered.unwrap_or_default();
                until = Instant::now() + PATIENCE;
            }
            () = late => return Err(Trouble::Lost("the computer does not answer".into())),
        }
    };
    let (mux, _) = Mux::start(Pipes { _ssh: ssh, from, to }, Side::Client);
    Ok((mux, about))
}

// --- staying there ---

/// One `ssh` for all connections of an app to one computer. It ends with the last of them.
#[derive(Clone, Default)]
pub struct Shared(Arc<tokio::sync::Mutex<Option<WeakMux>>>);

impl Shared {
    /// Whether one is there already, so that nobody would be asked anything.
    pub fn is_open(&self) -> bool {
        self.0.try_lock().is_ok_and(|open| open.as_ref().and_then(WeakMux::get).is_some())
    }

    async fn get(&self, place: &Place, asker: &Asker) -> std::result::Result<Mux, Trouble> {
        let mut open = self.0.lock().await;
        if let Some(mux) = open.as_ref().and_then(WeakMux::get) {
            return Ok(mux);
        }
        let (mux, _) = reach(place, asker).await?;
        *open = Some(mux.weak());
        Ok(mux)
    }
}

/// Tells how much was read, as a large message says nothing until it is here.
struct Counted<R>(R, Arc<AtomicU64>);

impl<R: AsyncRead + Unpin> AsyncRead for Counted<R> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<Result<()>> {
        let before = buffer.filled().len();
        let read = Pin::new(&mut self.0).poll_read(cx, buffer);
        self.1.fetch_add((buffer.filled().len() - before) as u64, Ordering::Relaxed);
        read
    }
}

enum Ended {
    Finished,
    Trouble(Trouble),
}

/// Connects, and keeps reconnecting, until `commands` is dropped: the same as
/// [`crate::remote::connect`], by another way.
pub fn connect(place: Place, name: String, shared: &Shared, asker: Asker) -> (Client, UnboundedSender<()>, Tunnels) {
    connect_as("computer", place, name, shared, asker)
}

/// The same for an app (`computer`) or for a command (`tive`), which stands for the
/// user of that computer as `ssh HOST tive` would.
pub fn connect_as(
    kind: &'static str,
    place: Place,
    name: String,
    shared: &Shared,
    asker: Asker,
) -> (Client, UnboundedSender<()>, Tunnels) {
    let (commands, mut outgoing) = unbounded_channel();
    let (events, incoming) = unbounded_channel();
    let (wake, mut woken) = unbounded_channel::<()>();
    let tunnels = Tunnels::default();
    let current = tunnels.0.clone();
    let shared = shared.clone();
    tokio::spawn(async move {
        let mut wait = RETRY.0;
        loop {
            let started = Instant::now();
            let ended = match shared.get(&place, &asker).await {
                Ok(mux) => {
                    current.send_replace(Some(Line::Through(mux.clone())));
                    session(&mux, kind, &name, &mut outgoing, &mut woken, &events).await
                }
                Err(trouble) => Ended::Trouble(trouble),
            };
            current.send_replace(None);
            let why = match ended {
                Ended::Finished => return,
                Ended::Trouble(trouble @ (Trouble::Refused(_) | Trouble::NotThere)) => {
                    events.send(Event::Refused(trouble.to_string())).ok();
                    return;
                }
                Ended::Trouble(trouble) => trouble.to_string(),
            };
            if events.send(Event::Disconnected(why)).is_err() {
                return;
            }
            if started.elapsed() > RETRY.1 {
                wait = RETRY.0;
            }
            tokio::select! {
                () = tokio::time::sleep(wait) => wait = (wait * 2).min(RETRY.1),
                Some(()) = woken.recv() => wait = RETRY.0,
            }
            // Written for the connection that is gone.
            while outgoing.try_recv().is_ok() {}
            if outgoing.is_closed() {
                return;
            }
        }
    });
    (Client { commands, events: incoming }, wake, tunnels)
}

async fn session(
    mux: &Mux,
    kind: &str,
    name: &str,
    outgoing: &mut UnboundedReceiver<Value>,
    woken: &mut UnboundedReceiver<()>,
    events: &UnboundedSender<Event>,
) -> Ended {
    let lost = |error: Error| Ended::Trouble(Trouble::Lost(error.to_string()));
    let hello = json!({"hello": true, "name": name, "kind": kind});
    let (receive, mut send) = match Line::Through(mux.clone()).open(&hello).await {
        Ok(streams) => streams,
        Err(error) => return lost(error),
    };
    if events.send(Event::Connected).is_err() {
        return Ended::Finished;
    }
    let read_bytes = Arc::<AtomicU64>::default();
    let mut receive = Counted(receive, read_bytes.clone());
    let reading = async {
        loop {
            match read(&mut receive).await {
                Ok(frame) => {
                    if events.send(Event::Frame(frame)).is_err() {
                        return Ended::Finished;
                    }
                }
                Err(_) => return Ended::Trouble(Trouble::Lost("the connection was lost".into())),
            }
        }
    };
    let (ask, mut asked) = watch::channel(());
    let writing = async {
        loop {
            let command = tokio::select! {
                command = outgoing.recv() => command,
                Ok(()) = asked.changed() => Some(json!({"type": "ping"})),
            };
            let Some(command) = command else {
                send.shutdown().await.ok();
                return Ended::Finished;
            };
            if let Err(error) = write(&mut send, &command).await {
                return lost(error);
            }
        }
    };
    let checking = async {
        loop {
            let patience = tokio::select! {
                () = tokio::time::sleep(PING_EVERY) => DEAD_AFTER,
                Some(()) = woken.recv() => DEAD_AFTER_WAKING,
            };
            let before = read_bytes.load(Ordering::Relaxed);
            ask.send_replace(());
            // As long as anything arrives, the answer may be behind something large.
            let until = Instant::now() + patience;
            while read_bytes.load(Ordering::Relaxed) == before {
                if Instant::now() > until {
                    mux.end();
                    return Ended::Trouble(Trouble::Lost("the connection was gone".into()));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    };
    tokio::select! {
        ended = reading => ended,
        ended = writing => ended,
        ended = checking => ended,
        () = mux.over() => Ended::Trouble(Trouble::Lost("the connection was lost".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_understood_as_people_write_them() {
        let place = |host: &str, port, program: Option<&str>| {
            Some(Place { host: host.into(), port, program: program.map(str::to_owned) })
        };
        assert_eq!(Place::parse("mini"), place("mini", None, None));
        assert_eq!(Place::parse(" ann@mini.local "), place("ann@mini.local", None, None));
        assert_eq!(Place::parse("ssh -p 2222 ann@mini"), place("ann@mini", Some(2222), None));
        assert_eq!(Place::parse("ssh://ann@mini:22/opt/tive"), place("ann@mini", Some(22), Some("/opt/tive")));
        assert_eq!(Place::parse("ssh://[fe80::1]:22"), place("fe80::1", Some(22), None));
        for bad in ["", "-oProxyCommand=x", "ssh -v mini", "a b", "a;b", "$(x)", "ssh://", "ssh://a/$(x)", "a@", "`a`"]
        {
            assert_eq!(Place::parse(bad), None, "{bad}");
        }
        for text in ["ssh://ann@mini:22/opt/tive", "ssh://mini", "ssh://[fe80::1]:22", "ssh://mini/~/bin/tive"] {
            assert_eq!(Place::parse(text).unwrap().to_string(), text);
        }
        assert_eq!(Place::parse("ann@mini.example.com").unwrap().name(), "mini");
        assert_eq!(Place::parse("10.0.0.7").unwrap().name(), "10.0.0.7");
    }

    #[test]
    fn what_went_wrong_decides_whether_to_try_again() {
        let refused = |code, said: &str| matches!(trouble(Some(code), said), Trouble::Refused(_));
        assert!(refused(255, "ann@mini: Permission denied (publickey)."));
        assert!(refused(255, "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\nHost key verification failed."));
        let gone = "ssh: connect to host mini port 22: Connection refused\n";
        assert_eq!(trouble(Some(255), gone), Trouble::Lost(gone.trim().into()));
        assert_eq!(trouble(Some(127), "sh: .tivecode/bin/tive: No such file or directory"), Trouble::NotThere);
        assert_eq!(trouble(Some(1), "'.tivecode' is not recognized as a command"), Trouble::NotThere);
        assert_eq!(trouble(Some(1), "bad luck"), Trouble::Lost("bad luck".into()));
    }

    #[test]
    fn a_question_says_what_it_wants() {
        assert_eq!(wanted("Enter passphrase for key '/a':", None), Wants::Secret);
        assert_eq!(wanted("Are you sure (yes/no/[fingerprint])?", None), Wants::Consent);
        assert_eq!(wanted("Allow use of key?", Some("confirm")), Wants::Consent);
        assert_eq!(wanted("Confirm user presence", Some("none")), Wants::Nothing);
    }
}
