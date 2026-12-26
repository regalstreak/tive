//! One process for all chats of an agent that can hold many, as most of its
//! memory is not for a chat. Every chat has a translator of its own and thinks
//! it is alone: its calls are numbered anew here, and what the agent says goes
//! to the chat whose session it names.
//!
//! Neither belongs to the bridge, so that both go on without it. The holder has
//! a *seat* for each chat (`tive-bridge seat ..`), which to the bridge is an agent
//! like any other: it passes lines on to the one process that has the agent
//! (`tive-bridge share ..`), which the first seat starts and the last one ends.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::Context as _;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use crate::agent::{Child, DRAIN, Spawn, exit_of};
use crate::transcript::string;

/// How long it stays without a chat, as one that starts over comes right back.
const EMPTY: Duration = Duration::from_secs(10);

enum Line {
    Said(Value),
    Exited(String, String),
}

enum Msg {
    Join(u64, mpsc::UnboundedSender<Line>),
    Say(u64, Value),
    Leave(u64),
}

/// Says where the process of an agent is, and what lets one in.
fn card(state: &Path, kind: &str) -> PathBuf {
    state.join(format!("shared-{kind}.json"))
}

/// The next chat starts a new process, whoever still uses the old one.
pub fn renew(state: &Path, kind: &str) {
    std::fs::remove_file(card(state, kind)).ok();
}

/// What the holder runs for a chat, to be followed by the agent and its words.
pub fn words(state: &Path, kind: &str, program: &Path, args: &[String]) -> Vec<String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let first = ["seat".to_owned(), text(state), kind.to_owned(), text(program)];
    first.into_iter().chain(args.iter().cloned()).collect()
}

async fn greet(state: &Path, kind: &str) -> anyhow::Result<BufReader<TcpStream>> {
    let card: Value = serde_json::from_slice(&std::fs::read(card(state, kind))?)?;
    let port = card["port"].as_u64().context("no port")? as u16;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await?;
    stream.set_nodelay(true)?;
    stream.write_all(format!("{}\n", card["token"].as_str().unwrap_or_default()).as_bytes()).await?;
    let mut stream = BufReader::new(stream);
    let mut answer = String::new();
    tokio::time::timeout(Duration::from_secs(3), stream.read_line(&mut answer)).await??;
    anyhow::ensure!(answer.trim() == "welcome", "it is not the one");
    Ok(stream)
}

/// The place of one chat: its input and output are those of the agent.
pub async fn seat(words: Vec<String>) -> anyhow::Result<()> {
    let [state, kind, ..] = &words[..] else { anyhow::bail!("it says too little") };
    let state = PathBuf::from(state);
    let stream = match greet(&state, kind).await {
        Ok(stream) => stream,
        Err(_) => {
            let mut command = std::process::Command::new(std::env::current_exe()?);
            command.arg("share").args(&words).current_dir(&state);
            command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            #[cfg(unix)]
            std::os::unix::process::CommandExt::process_group(&mut command, 0);
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0200);
            command.spawn()?;
            let started = std::time::Instant::now();
            loop {
                tokio::time::sleep(Duration::from_millis(50)).await;
                match greet(&state, kind).await {
                    Ok(stream) => break stream,
                    Err(error) if started.elapsed() > Duration::from_secs(10) => return Err(error),
                    Err(_) => {}
                }
            }
        }
    };
    // As it was before the greeting: nothing of it may be lost in between.
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = BufReader::new(reader);
    let says = tokio::spawn(async move { tokio::io::copy(&mut tokio::io::stdin(), &mut writer).await });
    let mut out = tokio::io::stdout();
    let mut line = Vec::new();
    while !says.is_finished() || !line.is_empty() {
        line.clear();
        let read = tokio::select! {
            read = reader.read_until(b'\n', &mut line) => read?,
            // The holder has let go of it.
            () = async { while !says.is_finished() { tokio::time::sleep(Duration::from_millis(500)).await } } => 0,
        };
        if read == 0 {
            break;
        }
        // Nothing an agent says has a field of that name at the top.
        if line.len() < 16384
            && let Ok(exited) = serde_json::from_slice::<Value>(&line)
            && exited["tive_exited"] == true
        {
            eprintln!("{}", exited["complaint"].as_str().unwrap_or_default());
            std::process::exit(1);
        }
        out.write_all(&line).await?;
        out.flush().await?;
    }
    std::process::exit(0);
}

/// Has the agent, and lets seats in.
pub async fn share(words: Vec<String>) -> anyhow::Result<()> {
    let [state, kind, program, args @ ..] = &words[..] else { anyhow::bail!("it says too little") };
    let state = PathBuf::from(state);
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    // Not a project: that could be removed while others go on.
    let home = std::env::home_dir().filter(|home| home.is_dir()).unwrap_or_else(|| state.clone());
    let spawn = Spawn { program: program.as_ref(), args, env: Vec::new(), cwd: &home, state: &state, translator: None };
    let child = Child::start(&spawn, true)?;
    let about = json!({"port": listener.local_addr()?.port(), "token": token}).to_string();
    crate::config::write_private(&card(&state, kind), about.as_bytes())?;
    let (messages, heard) = mpsc::unbounded_channel();
    let mut running = tokio::spawn(run(child, heard));
    let (seats, last) = (Arc::new(AtomicUsize::new(0)), AtomicU64::new(0));
    let mut empty_since = std::time::Instant::now();
    loop {
        tokio::select! {
            Ok((stream, _)) = listener.accept() => {
                let id = last.fetch_add(1, Ordering::Relaxed);
                let (messages, seats, token) = (messages.clone(), seats.clone(), token.clone());
                tokio::spawn(async move {
                    seats.fetch_add(1, Ordering::SeqCst);
                    serve(stream, id, &token, &messages).await.ok();
                    messages.send(Msg::Leave(id)).ok();
                    seats.fetch_sub(1, Ordering::SeqCst);
                });
            }
            _ = &mut running => {
                // Each seat leaves once it was told why.
                let told = std::time::Instant::now();
                while seats.load(Ordering::SeqCst) > 0 && told.elapsed() < Duration::from_secs(5) {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                break;
            }
            () = tokio::time::sleep(Duration::from_secs(1)) => {
                if seats.load(Ordering::SeqCst) > 0 {
                    empty_since = std::time::Instant::now();
                }
                if empty_since.elapsed() > EMPTY {
                    break;
                }
            }
        }
    }
    // Unless another one has taken over.
    if std::fs::read_to_string(card(&state, kind)).is_ok_and(|now| now == about) {
        std::fs::remove_file(card(&state, kind)).ok();
    }
    std::process::exit(0);
}

async fn serve(stream: TcpStream, id: u64, token: &str, messages: &mpsc::UnboundedSender<Msg>) -> anyhow::Result<()> {
    stream.set_nodelay(true)?;
    let mut stream = BufReader::new(stream);
    let mut said = String::new();
    // Whoever does not know the token learns nothing.
    tokio::time::timeout(Duration::from_secs(3), stream.read_line(&mut said)).await??;
    anyhow::ensure!(crate::config::same_token(said.trim(), token), "not let in");
    stream.write_all(b"welcome\n").await?;
    let (sender, mut lines) = mpsc::unbounded_channel();
    messages.send(Msg::Join(id, sender)).ok();
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    loop {
        tokio::select! {
            read = reader.read_until(b'\n', &mut line) => {
                if read? == 0 {
                    return Ok(());
                }
                if let Ok(said) = serde_json::from_slice(&line) {
                    messages.send(Msg::Say(id, said)).ok();
                }
                line.clear();
            }
            told = lines.recv() => match told {
                Some(Line::Said(said)) => writer.write_all(format!("{said}\n").as_bytes()).await?,
                Some(Line::Exited(status, complaint)) => {
                    let complaint = if complaint.is_empty() { status } else { complaint };
                    writer.write_all(format!("{}\n", json!({"tive_exited": true, "complaint": complaint})).as_bytes()).await?;
                    writer.shutdown().await?;
                    return Ok(());
                }
                None => return Ok(()),
            },
        }
    }
}

struct Call {
    seat: u64,
    id: Value,
    method: String,
    session: Option<String>,
}

/// Kept for a session nobody has claimed yet: it can speak before we are told its name.
const EARLY: usize = 64;

/// Who said what, apart from any process.
#[derive(Default)]
struct Switch {
    calls: HashMap<u64, Call>,
    called: u64,
    /// The seat of each session.
    owners: HashMap<String, u64>,
    early: Vec<(String, Value)>,
    /// The answer to `initialize`, which an agent takes only once.
    hello: Option<Value>,
    /// Who waits for that.
    waiting: Vec<(u64, Value)>,
}

#[derive(Default)]
struct Routed {
    to_agent: Vec<Value>,
    to_seats: Vec<(u64, Value)>,
}

impl Switch {
    fn call(&mut self, call: Call, mut line: Value, out: &mut Routed) {
        self.called += 1;
        line["id"] = self.called.into();
        self.calls.insert(self.called, call);
        out.to_agent.push(line);
    }

    /// Stops what a session is doing for a seat that is gone.
    fn cancel(&mut self, session: &str, out: &mut Routed) {
        let is_busy = |call: &Call| call.method == "session/prompt" && call.session.as_deref() == Some(session);
        if self.calls.values().any(is_busy) {
            self.calls.retain(|_, call| !is_busy(call));
            let params = json!({"sessionId": session});
            out.to_agent.push(json!({"jsonrpc": "2.0", "method": "session/cancel", "params": params}));
        }
    }

    fn seat_says(&mut self, seat: u64, line: Value, out: &mut Routed) {
        let (Some(method), Some(id)) = (string(&line, "method").map(str::to_owned), line.get("id").cloned()) else {
            // An answer, or something nobody answers.
            return out.to_agent.push(line);
        };
        if method == "initialize" {
            if let Some(hello) = &self.hello {
                let mut hello = hello.clone();
                hello["id"] = id;
                return out.to_seats.push((seat, hello));
            }
            self.waiting.push((seat, id.clone()));
            if self.waiting.len() > 1 {
                return;
            }
        }
        let session = string(&line["params"], "sessionId").map(str::to_owned);
        if let Some(session) = session.as_ref().filter(|_| matches!(&*method, "session/load" | "session/resume")) {
            // Its chat may have started over, faster than it left.
            if self.owners.insert(session.clone(), seat).is_some_and(|before| before != seat) {
                self.cancel(session, out);
            }
        }
        self.call(Call { seat, id, method, session }, line, out);
    }

    fn agent_says(&mut self, mut line: Value, out: &mut Routed) {
        if line["method"].is_string() {
            let session = string(&line["params"], "sessionId").unwrap_or_default().to_owned();
            if let Some(seat) = self.owners.get(&session) {
                out.to_seats.push((*seat, line));
            } else if let Some(id) = line.get("id") {
                let error = json!({"code": -32601, "message": "not supported"});
                out.to_agent.push(json!({"jsonrpc": "2.0", "id": id, "error": error}));
            } else if !session.is_empty() {
                if self.early.len() == EARLY {
                    self.early.remove(0);
                }
                self.early.push((session, line));
            }
            return;
        }
        let Some(call) = line["id"].as_u64().and_then(|id| self.calls.remove(&id)) else { return };
        if call.method == "initialize" {
            if line.get("error").is_none() {
                self.hello = Some(line.clone());
            }
            for (seat, id) in std::mem::take(&mut self.waiting) {
                line["id"] = id;
                out.to_seats.push((seat, line.clone()));
            }
            return;
        }
        let made = string(&line["result"], "sessionId").filter(|_| call.method == "session/new").map(str::to_owned);
        line["id"] = call.id;
        out.to_seats.push((call.seat, line));
        if let Some(session) = made {
            let (early, rest) = std::mem::take(&mut self.early).into_iter().partition(|(name, _)| *name == session);
            self.early = rest;
            let early: Vec<_> = early;
            out.to_seats.extend(early.into_iter().map(|(_, line)| (call.seat, line)));
            self.owners.insert(session, call.seat);
        }
    }

    fn leave(&mut self, seat: u64, out: &mut Routed) {
        let left: Vec<_> = self.owners.iter().filter(|(_, owner)| **owner == seat).map(|(s, _)| s.clone()).collect();
        for session in left {
            self.owners.remove(&session);
            self.cancel(&session, out);
            let can = &self.hello.as_ref().unwrap_or(&Value::Null)["result"]["agentCapabilities"];
            if can["sessionCapabilities"]["close"].is_object() {
                // Nobody hears the answer.
                self.called += 1;
                let params = json!({"sessionId": session});
                out.to_agent
                    .push(json!({"jsonrpc": "2.0", "id": self.called, "method": "session/close", "params": params}));
            }
        }
    }
}

async fn run(mut child: Child, mut messages: mpsc::UnboundedReceiver<Msg>) {
    let mut switch = Switch::default();
    let mut seats: HashMap<u64, mpsc::UnboundedSender<Line>> = HashMap::new();
    let mut reader = BufReader::new(child.stdout);
    let mut line = Vec::new();
    let mut status = None;
    loop {
        let mut out = Routed::default();
        tokio::select! {
            message = messages.recv() => match message {
                Some(Msg::Join(id, seat)) => { seats.insert(id, seat); }
                Some(Msg::Say(id, line)) => switch.seat_says(id, line, &mut out),
                Some(Msg::Leave(id)) => {
                    seats.remove(&id);
                    switch.leave(id, &mut out);
                }
                // The last chat is gone, and with this the process.
                None => return,
            },
            read = reader.read_until(b'\n', &mut line) => match read {
                Ok(1..) => {
                    if let Ok(said @ Value::Object(_)) = serde_json::from_slice(&line) {
                        switch.agent_says(said, &mut out);
                    }
                    line.clear();
                }
                _ => break,
            },
            exited = child.process.wait(), if status.is_none() => status = Some(exited),
            // A grandchild can hold the pipe open long after.
            () = tokio::time::sleep(DRAIN), if status.is_some() => break,
        }
        for line in out.to_agent {
            child.lines.send(format!("{line}\n")).ok();
        }
        for (seat, line) in out.to_seats {
            if let Some(seat) = seats.get(&seat) {
                seat.send(Line::Said(line)).ok();
            }
        }
    }
    let (status, complaint) = exit_of(status, &mut child.process, child.complaint).await;
    // Whoever joined in this moment is told as well.
    messages.close();
    while let Some(message) = messages.recv().await {
        if let Msg::Join(id, seat) = message {
            seats.insert(id, seat);
        }
    }
    for seat in seats.values() {
        seat.send(Line::Exited(status.clone(), complaint.clone())).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(switch: &mut Switch, seat: u64, line: Value) -> Routed {
        let mut out = Routed::default();
        switch.seat_says(seat, line, &mut out);
        out
    }

    fn hear(switch: &mut Switch, line: Value) -> Vec<(u64, Value)> {
        let mut out = Routed::default();
        switch.agent_says(line, &mut out);
        out.to_seats
    }

    /// Two chats, `a` of seat 1 and `b` of seat 2, that both number from 1.
    fn two() -> Switch {
        let mut switch = Switch::default();
        assert_eq!(say(&mut switch, 1, json!({"id": 1, "method": "initialize"})).to_agent.len(), 1);
        assert!(say(&mut switch, 2, json!({"id": 1, "method": "initialize"})).to_agent.is_empty());
        let told = hear(&mut switch, json!({"id": 1, "result": {"agentCapabilities": {}}}));
        assert_eq!(told.iter().map(|(seat, _)| *seat).collect::<Vec<_>>(), [1, 2]);
        for (seat, name) in [(1, "a"), (2, "b")] {
            let asked = say(&mut switch, seat, json!({"id": 2, "method": "session/new"}));
            let early = json!({"method": "session/update", "params": {"sessionId": name}});
            assert!(hear(&mut switch, early.clone()).is_empty());
            let told = hear(&mut switch, json!({"id": asked.to_agent[0]["id"], "result": {"sessionId": name}}));
            assert_eq!(told, [(seat, json!({"id": 2, "result": {"sessionId": name}})), (seat, early)]);
        }
        switch
    }

    #[test]
    fn everyone_hears_only_their_own() {
        let mut switch = two();
        let prompt = |name| json!({"id": 3, "method": "session/prompt", "params": {"sessionId": name}});
        let first = say(&mut switch, 1, prompt("a")).to_agent[0]["id"].clone();
        let second = say(&mut switch, 2, prompt("b")).to_agent[0]["id"].clone();
        assert_ne!(first, second);
        let ask = json!({"id": 9, "method": "session/request_permission", "params": {"sessionId": "b"}});
        assert_eq!(hear(&mut switch, ask.clone()), [(2, ask)]);
        assert_eq!(hear(&mut switch, json!({"id": second, "result": {}})), [(2, json!({"id": 3, "result": {}}))]);
        assert_eq!(hear(&mut switch, json!({"id": first, "result": {}})), [(1, json!({"id": 3, "result": {}}))]);
    }

    #[test]
    fn a_chat_that_leaves_stops_only_itself() {
        let mut switch = two();
        for (seat, name) in [(1, "a"), (2, "b")] {
            say(&mut switch, seat, json!({"id": 3, "method": "session/prompt", "params": {"sessionId": name}}));
        }
        let mut out = Routed::default();
        switch.leave(1, &mut out);
        assert_eq!(out.to_agent.len(), 1);
        assert_eq!(
            (&out.to_agent[0]["method"], &out.to_agent[0]["params"]["sessionId"]),
            (&json!("session/cancel"), &json!("a"))
        );
        // And one that comes back before it left is not stopped by that.
        let mut out = say(&mut switch, 3, json!({"id": 1, "method": "session/resume", "params": {"sessionId": "b"}}));
        assert_eq!(out.to_agent[0]["method"], "session/cancel");
        out.to_agent.clear();
        switch.leave(2, &mut out);
        assert!(out.to_agent.is_empty());
        let update = json!({"method": "session/update", "params": {"sessionId": "b"}});
        assert_eq!(hear(&mut switch, update.clone()), [(3, update)]);
    }
}
