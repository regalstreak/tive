//! The bridge's side of the holder (`holder.rs`): finds the one that runs, or
//! starts it, and passes frames on.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::Context as _;
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};

use crate::config::write_private;
use crate::holder::{Event, Holder, Stream};
use crate::hub::{Hub, Msg};

/// With nothing to hold and nobody to talk to, it leaves.
const BORED: Duration = Duration::from_secs(30);
const PATIENCE: Duration = Duration::from_secs(10);

type Ways = Arc<Mutex<HashMap<String, mpsc::UnboundedSender<Value>>>>;

/// To the holder. What is said before it is there waits for it.
#[derive(Clone)]
pub struct Link {
    sender: mpsc::UnboundedSender<Value>,
    /// Who hears of what; the hub hears the rest.
    ways: Ways,
    is_leaving: Arc<AtomicBool>,
}

impl Link {
    /// Leads nowhere, for a bridge that only stands by.
    pub fn none() -> Self {
        Self::to(mpsc::unbounded_channel().0)
    }

    fn to(sender: mpsc::UnboundedSender<Value>) -> Self {
        Self { sender, ways: Ways::default(), is_leaving: Arc::default() }
    }

    pub fn say(&self, frame: Value) {
        if !self.is_leaving.load(Ordering::Relaxed) {
            self.sender.send(frame).ok();
        }
    }

    /// From here on nothing is ended any more: the next bridge goes on with it.
    pub fn leave(&self) {
        self.is_leaving.store(true, Ordering::Relaxed);
    }

    /// What the holder says about one program.
    pub fn hear(&self, id: &str) -> mpsc::UnboundedReceiver<Value> {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.ways.lock().unwrap_or_else(PoisonError::into_inner).insert(id.to_owned(), sender);
        receiver
    }

    /// Ends a program and forgets it.
    pub fn end(&self, id: &str) {
        self.say(json!({"type": "kill", "id": id}));
        self.ways.lock().unwrap_or_else(PoisonError::into_inner).remove(id);
    }

    /// Input for a program, from a bridge that had worked through its output up to `at`.
    pub fn input(&self, id: &str, at: u64, note: Value, bytes: &[u8]) {
        let data = BASE64_STANDARD.encode(bytes);
        self.say(json!({"type": "input", "id": id, "at": at, "note": note, "data": data}));
    }
}

pub fn bytes(frame: &Value) -> Vec<u8> {
    BASE64_STANDARD.decode(frame["data"].as_str().unwrap_or_default()).unwrap_or_default()
}

/// Everything in our environment, but for the secrets of the bridge.
pub fn environment() -> serde_json::Map<String, Value> {
    let ours = std::env::vars().filter(|(name, _)| !crate::config::SECRETS.contains(&&**name));
    ours.map(|(name, value)| (name, value.into())).collect()
}

/// Where a holder says how it is reached.
fn card(state: &Path) -> PathBuf {
    state.join("holder.json")
}

/// Connects, and tells what the holder has. If it is ever lost, so is all in
/// it: the hub hears `None`, and a new one takes its place.
pub async fn connect(state: PathBuf, hub: Hub) -> (Link, Vec<Value>) {
    let (sender, mut frames) = mpsc::unbounded_channel::<Value>();
    let link = Link::to(sender);
    let ways = link.ways.clone();
    let (found, first) = oneshot::channel();
    tokio::spawn(async move {
        let mut found = Some(found);
        loop {
            let (stream, all) = match reach(&state).await {
                Ok(reached) => reached,
                Err(error) => {
                    crate::log!("no holder: {error:#}");
                    found.take().map(|found| found.send(Vec::new()));
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    continue;
                }
            };
            found.take().map(|found| found.send(all));
            let (read, mut write) = stream.into_split();
            let mut lines = BufReader::new(read).lines();
            loop {
                tokio::select! {
                    frame = frames.recv() => match frame {
                        Some(frame) => {
                            if write.write_all(format!("{frame}\n").as_bytes()).await.is_err() {
                                break;
                            }
                        }
                        None => return,
                    },
                    line = lines.next_line() => match line {
                        Ok(Some(line)) => {
                            let Ok(frame) = serde_json::from_str::<Value>(&line) else { continue };
                            let ways = ways.lock().unwrap_or_else(PoisonError::into_inner);
                            match ways.get(frame["id"].as_str().unwrap_or_default()) {
                                Some(way) => drop(way.send(frame)),
                                None => hub.send(Msg::Held(Some(frame))),
                            }
                        }
                        _ => break,
                    },
                }
            }
            crate::log!("the holder is gone");
            // Whoever listened hears that nobody will speak any more.
            ways.lock().unwrap_or_else(PoisonError::into_inner).clear();
            hub.send(Msg::Held(None));
        }
    });
    (link, first.await.unwrap_or_default())
}

type Reached = (TcpStream, Vec<Value>);

async fn reach(state: &Path) -> anyhow::Result<Reached> {
    if let Ok(reached) = greet(state).await {
        return Ok(reached);
    }
    std::fs::remove_file(card(state)).ok();
    launch(state)?;
    let started = std::time::Instant::now();
    loop {
        tokio::time::sleep(Duration::from_millis(20)).await;
        match greet(state).await {
            Ok(reached) => return Ok(reached),
            Err(error) if started.elapsed() > PATIENCE => return Err(error),
            Err(_) => {}
        }
    }
}

async fn greet(state: &Path) -> anyhow::Result<Reached> {
    let card: Value = serde_json::from_slice(&std::fs::read(card(state))?)?;
    let port = card["port"].as_u64().context("no port")? as u16;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await?;
    stream.set_nodelay(true).ok();
    stream.write_all(format!("{}\n", card["token"].as_str().unwrap_or_default()).as_bytes()).await?;
    // Byte by byte, so that nothing after it is swallowed.
    let mut line = Vec::new();
    let read = async {
        loop {
            match stream.read_u8().await? {
                b'\n' => return anyhow::Ok(()),
                byte => line.push(byte),
            }
        }
    };
    tokio::time::timeout(PATIENCE, read).await.context("it does not answer")??;
    let mut held: Value = serde_json::from_slice(&line)?;
    anyhow::ensure!(held["type"] == "held", "that is no holder");
    Ok((stream, held["all"].take().as_array().cloned().unwrap_or_default()))
}

/// Starts a holder that outlives us.
fn launch(state: &Path) -> anyhow::Result<()> {
    let ours = std::env::current_exe()?;
    // A copy, so that a new version of the bridge can take the place of the old.
    let folder = state.join("bin");
    std::fs::create_dir_all(&folder)?;
    let program = folder.join(if cfg!(windows) { "tive-holder.exe" } else { "tive-holder" });
    std::fs::remove_file(&program).ok();
    if let Err(error) = std::fs::copy(&ours, &program)
        && !program.exists()
    {
        return Err(error).context("cannot copy it");
    }
    let log = std::fs::File::options().create(true).append(true).open(state.join("holder.log"))?;
    let mut command = std::process::Command::new(program);
    command.args(["hold".as_ref(), state.as_os_str()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(log);
    for secret in crate::config::SECRETS {
        command.env_remove(secret);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // SAFETY: `setsid` may be called between fork and exec.
        unsafe {
            command.pre_exec(|| {
                // Or it would be ended along with the service.
                libc::setsid();
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // Without a console, in a group of its own.
        command.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    let mut child = command.spawn()?;
    // Someone has to ask how it ended, or it stays in the list of processes.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The holder itself: `tive-bridge hold <folder>`.
pub async fn hold(state: &Path) -> anyhow::Result<()> {
    #[cfg(unix)]
    // SAFETY: only ignores a signal. Its terminal, if any, is not ours to end with.
    unsafe {
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let body = json!({"port": listener.local_addr()?.port(), "token": token, "pid": std::process::id()}).to_string();
    write_private(&card(state), body.as_bytes())?;
    let (events, mut incoming) = mpsc::unbounded_channel();
    let sender = events.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (sender, token) = (sender.clone(), token.clone());
            tokio::spawn(async move {
                stream.set_nodelay(true).ok();
                let mut stream = stream;
                let mut given = vec![0; token.len() + 1];
                let read = tokio::time::timeout(PATIENCE, stream.read_exact(&mut given)).await;
                if matches!(read, Ok(Ok(_))) && given == format!("{token}\n").as_bytes() {
                    let stream: Box<dyn Stream> = Box::new(stream);
                    sender.send(Event::Bridge(stream)).ok();
                }
            });
        }
    });
    let mut holder = Holder::default();
    loop {
        match tokio::time::timeout(BORED, incoming.recv()).await {
            Ok(Some(event)) => holder.handle(event, &events),
            Ok(None) => break,
            Err(_) if holder.is_idle() => break,
            Err(_) => {}
        }
    }
    let ours: Option<Value> = std::fs::read(card(state)).ok().and_then(|raw| serde_json::from_slice(&raw).ok());
    if ours.is_some_and(|card| card["pid"] == std::process::id()) {
        std::fs::remove_file(card(state)).ok();
    }
    Ok(())
}
