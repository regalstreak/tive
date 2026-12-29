//! Holds the agents and terminals, so that they go on while the bridge is
//! replaced or gone. It is a process of its own and knows nothing of chats: it
//! keeps what programs print until the bridge says that it needs it no more,
//! and with it what the bridge wrote down to find its way back.
//!
//! It outlives many versions of the bridge. What it understands may grow, but
//! must not change.
//!
//! Frames are lines of JSON, bytes in them base64. From the bridge:
//! `start {id, program, args, env, cwd, note, columns?, lines?}` (a terminal, if it has a size),
//! `attach {id}`, `input {id, at, note?, data?}`, `mark {id, at, through}` (all before is on disk), `got {id, at}`,
//! `resize {id, columns, lines}`, `hangup {id}` (ends it), `kill {id}` (and forgets it). To it: `held {all}` first, then
//! `started {id}`, `output {id, at, data}`, `exited {id, status, code, complaint}`.

use std::collections::{HashMap, VecDeque};
use std::io::{Read as _, Write as _};
use std::process::Stdio;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader};
use tokio::sync::{mpsc, oneshot};

const PIECE: usize = 64 * 1024;
/// Of a terminal, only the end is worth keeping.
const TERMINAL: usize = 1024 * 1024;
/// An agent that said this much to nobody has to wait.
const AGENT: usize = 64 * 1024 * 1024;
/// Output of a terminal that the bridge may have and not have worked through. Little,
/// as a letter typed in one waits behind that of all others.
const AHEAD: u64 = 32 * 1024;
/// Output may arrive this long after its program ended.
const DRAIN: std::time::Duration = std::time::Duration::from_millis(200);

pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

pub enum Event {
    /// A bridge is there; one before it is no longer heard.
    Bridge(Box<dyn Stream>),
    Frame(u64, Value),
    Left(u64),
    /// Its reader goes on when told.
    Output(String, Vec<u8>, oneshot::Sender<()>),
    Exited(String, Ended),
}

/// How a program ended.
#[derive(Clone)]
pub struct Ended {
    status: String,
    /// None if something ended it.
    code: Option<i64>,
    complaint: String,
}

type Events = mpsc::UnboundedSender<Event>;

enum Kill {
    Process(Option<oneshot::Sender<()>>),
    Terminal(Box<dyn ChildKiller + Send + Sync>),
}

struct Held {
    /// What the bridge said about it at the start.
    note: Value,
    kept: VecDeque<u8>,
    /// Where `kept` starts, counted over all it ever printed.
    start: u64,
    /// What the bridge wrote down along with its input, in order.
    notes: Vec<Value>,
    /// How far the bridge had worked through the output when it last wrote.
    at: u64,
    /// Sent to this bridge, and worked through by it.
    sent: u64,
    got: u64,
    attached: bool,
    /// The reader, while it has to wait.
    waiting: Option<oneshot::Sender<()>>,
    input: mpsc::UnboundedSender<Vec<u8>>,
    kill: Kill,
    terminal: Option<Box<dyn MasterPty + Send>>,
    exited: Option<Ended>,
}

impl Held {
    fn stop(&mut self) {
        match &mut self.kill {
            Kill::Process(kill) => drop(kill.take().map(|kill| kill.send(()))),
            Kill::Terminal(kill) => drop(kill.kill()),
        }
    }

    fn end(&self) -> u64 {
        self.start + self.kept.len() as u64
    }

    /// Forgets what is before this.
    fn trim(&mut self, to: u64) {
        let extra = to.saturating_sub(self.start).min(self.kept.len() as u64);
        self.kept.drain(..extra as usize);
        self.start += extra;
    }

    /// Lets the program say more, if there is room for it.
    fn release(&mut self) {
        let has_room = match self.terminal.is_some() {
            true => !self.attached || self.sent.saturating_sub(self.got) < AHEAD,
            false => self.kept.len() < AGENT,
        };
        if has_room && let Some(waiting) = self.waiting.take() {
            waiting.send(()).ok();
        }
    }

    /// The bridge gets what it does not have yet.
    fn send(&mut self, id: &str, bridge: &mpsc::UnboundedSender<Value>) {
        if !self.attached {
            return;
        }
        self.sent = self.sent.max(self.start);
        while self.sent < self.end() {
            let from = (self.sent - self.start) as usize;
            let until = self.kept.len().min(from + PIECE);
            let piece: Vec<u8> = self.kept.range(from..until).copied().collect();
            let data = BASE64_STANDARD.encode(&piece);
            bridge.send(json!({"type": "output", "id": id, "at": self.sent, "data": data})).ok();
            self.sent += piece.len() as u64;
        }
        if let Some(Ended { status, code, complaint }) = &self.exited {
            let frame = json!({"type": "exited", "id": id, "status": status, "code": code, "complaint": complaint});
            bridge.send(frame).ok();
        }
    }

    fn wire(&self, id: &str) -> Value {
        json!({"id": id, "note": self.note, "start": self.start, "end": self.end(), "at": self.at,
            "notes": self.notes, "exited": self.exited.is_some()})
    }
}

fn text<'a>(frame: &'a Value, key: &str) -> &'a str {
    frame[key].as_str().unwrap_or_default()
}

fn size(frame: &Value) -> Option<PtySize> {
    let read = |key: &str| frame[key].as_u64().map(|n| n.clamp(2, 1000) as u16);
    let pixels = |key: &str| frame[key].as_u64().unwrap_or(0).min(u64::from(u16::MAX)) as u16;
    let (pixel_width, pixel_height) = (pixels("width"), pixels("height"));
    Some(PtySize { cols: read("columns")?, rows: read("lines")?, pixel_width, pixel_height })
}

fn start(frame: &Value, events: &Events) -> anyhow::Result<Held> {
    let id = text(frame, "id").to_owned();
    let args: Vec<_> = frame["args"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    // All of it, as ours is that of whichever bridge started us.
    let env = frame["env"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k, v.as_str()?)));
    let (input, typed) = mpsc::unbounded_channel();
    let (kill, terminal) = match size(frame) {
        Some(size) => {
            let mut command = CommandBuilder::new(text(frame, "program"));
            command.args(args);
            command.cwd(text(frame, "cwd"));
            command.env_clear();
            env.for_each(|(name, value)| command.env(name, value));
            let (kill, master) = in_terminal(command, size, id, typed, events.clone())?;
            (Kill::Terminal(kill), Some(master))
        }
        None => {
            let mut command = tokio::process::Command::new(text(frame, "program"));
            #[cfg(windows)]
            command.creation_flags(0x0800_0000);
            command.args(args).current_dir(text(frame, "cwd")).env_clear().envs(env);
            (Kill::Process(Some(with_pipes(command, id, typed, events.clone())?)), None)
        }
    };
    Ok(Held {
        note: frame["note"].clone(),
        kept: VecDeque::new(),
        start: 0,
        notes: Vec::new(),
        at: 0,
        sent: 0,
        got: 0,
        attached: true,
        waiting: None,
        input,
        kill,
        terminal,
        exited: None,
    })
}

fn with_pipes(
    mut command: tokio::process::Command,
    id: String,
    mut typed: mpsc::UnboundedReceiver<Vec<u8>>,
    events: Events,
) -> std::io::Result<oneshot::Sender<()>> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut process = command.spawn()?;
    let mut stdin = process.stdin.take().expect("stdin is piped");
    let mut stdout = process.stdout.take().expect("stdout is piped");
    let (kill, mut killed) = oneshot::channel();
    tokio::spawn(async move {
        while let Some(bytes) = typed.recv().await {
            if stdin.write_all(&bytes).await.is_err() {
                break;
            }
        }
    });
    let complaint = crate::agent::Complaint::of(process.stderr.take());
    let (sender, name) = (events.clone(), id.clone());
    let mut reading = tokio::spawn(async move {
        let mut buffer = vec![0; PIECE];
        while let Ok(count @ 1..) = stdout.read(&mut buffer).await {
            let (taken, wait) = oneshot::channel();
            sender.send(Event::Output(name.clone(), buffer[..count].to_vec(), taken)).ok();
            if wait.await.is_err() {
                break;
            }
        }
    });
    tokio::spawn(async move {
        let status = tokio::select! {
            status = process.wait() => status,
            _ = &mut killed => {
                process.start_kill().ok();
                process.wait().await
            }
        };
        // A grandchild can hold the pipe open long after. But what waits for
        // room is still to come.
        while tokio::time::timeout(DRAIN, &mut reading).await.is_err() {
            if killed.try_recv() != Err(oneshot::error::TryRecvError::Empty) || events.is_closed() {
                break;
            }
            let (asked, answer) = oneshot::channel();
            // Nothing new since the last time: it is only held open.
            events.send(Event::Output(id.clone(), Vec::new(), asked)).ok();
            if answer.await.is_ok() {
                break;
            }
        }
        reading.abort();
        let complaint = complaint.last().await;
        let code = status.as_ref().ok().and_then(|status| status.code()).map(i64::from);
        let status = status.map_or_else(|error| error.to_string(), |status| status.to_string());
        events.send(Event::Exited(id, Ended { status, code, complaint })).ok();
    });
    Ok(kill)
}

type Terminal = (Box<dyn ChildKiller + Send + Sync>, Box<dyn MasterPty + Send>);

fn in_terminal(
    command: CommandBuilder,
    size: PtySize,
    id: String,
    mut typed: mpsc::UnboundedReceiver<Vec<u8>>,
    events: Events,
) -> anyhow::Result<Terminal> {
    let pair = native_pty_system().openpty(size)?;
    let mut child = pair.slave.spawn_command(command)?;
    drop(pair.slave);
    let killer = child.clone_killer();
    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    // Writing blocks while the program does not read.
    std::thread::spawn(move || {
        while let Some(bytes) = typed.blocking_recv() {
            if writer.write_all(&bytes).and_then(|()| writer.flush()).is_err() {
                break;
            }
        }
    });
    let (told, name) = (events.clone(), id.clone());
    // A Mac gives a terminal's output in pieces of a kilobyte, so what comes while the last one is
    // on its way is gathered. The channel holds little, so a program waits if nobody keeps up.
    let (gathers, gathered) = std::sync::mpsc::sync_channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        let mut buffer = vec![0; PIECE];
        while let Ok(count @ 1..) = reader.read(&mut buffer) {
            if gathers.send(buffer[..count].to_vec()).is_err() {
                break;
            }
        }
    });
    let reads = std::thread::spawn(move || {
        while let Ok(mut piece) = gathered.recv() {
            while piece.len() < PIECE
                && let Ok(more) = gathered.try_recv()
            {
                piece.extend(more);
            }
            let (taken, wait) = oneshot::channel();
            told.send(Event::Output(name.clone(), piece, taken)).ok();
            if wait.blocking_recv().is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        // Windows keeps the output open until we let go of the terminal, so there the program
        // tells the end, and what it said last gets a moment to arrive.
        let early = cfg!(windows).then(|| child.wait());
        if early.is_some() {
            let since = std::time::Instant::now();
            while !reads.is_finished() && since.elapsed() < DRAIN {
                std::thread::sleep(DRAIN / 10);
            }
        } else {
            reads.join().ok();
        }
        let status = early.unwrap_or_else(|| child.wait());
        let code = status.as_ref().ok().filter(|status| status.signal().is_none());
        let code = code.map(|status| i64::from(status.exit_code()));
        let status = status.map_or_else(|error| error.to_string(), |status| status.to_string());
        events.send(Event::Exited(id, Ended { status, code, complaint: String::new() })).ok();
    });
    Ok((killer, pair.master))
}

#[derive(Default)]
pub struct Holder {
    all: HashMap<String, Held>,
    /// The bridge that is heard, and the way to it.
    bridge: Option<(u64, mpsc::UnboundedSender<Value>)>,
    bridges: u64,
}

impl Holder {
    /// Whether it could leave without anyone missing it.
    pub fn is_idle(&self) -> bool {
        self.all.is_empty() && self.bridge.is_none()
    }

    pub fn handle(&mut self, event: Event, events: &Events) {
        match event {
            Event::Bridge(stream) => {
                self.bridges += 1;
                let bridge = talk(stream, self.bridges, events.clone());
                for held in self.all.values_mut() {
                    // It asks for each once it is ready for it.
                    held.attached = false;
                    held.release();
                }
                let all: Vec<_> = self.all.iter().map(|(id, held)| held.wire(id)).collect();
                bridge.send(json!({"type": "held", "all": all})).ok();
                self.bridge = Some((self.bridges, bridge));
            }
            Event::Left(number) => {
                if self.bridge.as_ref().is_some_and(|(current, _)| *current == number) {
                    self.bridge = None;
                    for held in self.all.values_mut() {
                        held.attached = false;
                        held.release();
                    }
                }
            }
            Event::Frame(number, frame) => {
                if let Some((_, bridge)) = self.bridge.clone().filter(|(current, _)| *current == number) {
                    self.frame(&frame, &bridge, events);
                }
            }
            Event::Output(id, bytes, taken) => {
                let Some(held) = self.all.get_mut(&id) else { return };
                if bytes.is_empty() {
                    // Only wants to know whether its reader waits for room.
                    if held.waiting.is_none() {
                        taken.send(()).ok();
                    }
                    return;
                }
                held.kept.extend(bytes);
                held.waiting = Some(taken);
                if held.terminal.is_some() && held.kept.len() > TERMINAL * 2 {
                    held.trim(held.end() - TERMINAL as u64);
                }
                if let Some((_, bridge)) = &self.bridge {
                    held.send(&id, bridge);
                }
                held.release();
            }
            Event::Exited(id, ended) => {
                let Some(held) = self.all.get_mut(&id) else { return };
                held.exited = Some(ended);
                // Kept until the bridge knows of it, and says `kill`.
                if let Some((_, bridge)) = &self.bridge {
                    held.send(&id, bridge);
                }
            }
        }
    }

    fn frame(&mut self, frame: &Value, bridge: &mpsc::UnboundedSender<Value>, events: &Events) {
        let id = text(frame, "id");
        let at = frame["at"].as_u64().unwrap_or(0);
        if frame["type"] == "start" {
            // Twice the same is once.
            if !self.all.contains_key(id) {
                match start(frame, events) {
                    Ok(held) => {
                        self.all.insert(id.to_owned(), held);
                        bridge.send(json!({"type": "started", "id": id})).ok();
                    }
                    Err(error) => {
                        bridge.send(json!({"type": "failed", "id": id, "error": format!("{error:#}")})).ok();
                    }
                }
            }
            return;
        }
        let Some(held) = self.all.get_mut(id) else { return };
        match text(frame, "type") {
            "attach" => {
                held.attached = true;
                (held.sent, held.got) = (held.start, held.start);
                held.send(id, bridge);
            }
            // In one step, so that a note is there exactly if its input is.
            "input" => {
                held.at = held.at.max(at);
                if !frame["note"].is_null() {
                    held.notes.push(json!({"at": at, "note": frame["note"]}));
                }
                if let Ok(bytes) = BASE64_STANDARD.decode(text(frame, "data"))
                    && !bytes.is_empty()
                {
                    held.input.send(bytes).ok();
                }
            }
            "mark" => {
                held.trim(at);
                held.at = held.at.max(at);
                let through = frame["through"].as_u64().unwrap_or(0);
                held.notes.retain(|note| note["note"]["n"].as_u64().is_some_and(|n| n > through));
                held.release();
            }
            "got" => {
                held.at = held.at.max(at);
                held.got = held.got.max(at);
                held.release();
            }
            "resize" => {
                if let (Some(terminal), Some(size)) = (&held.terminal, size(frame)) {
                    terminal.resize(size).ok();
                }
            }
            "hangup" if held.exited.is_none() => held.stop(),
            "kill" => {
                if let Some(mut held) = self.all.remove(id) {
                    // Its number may be that of another by now.
                    if held.exited.is_none() {
                        held.stop();
                    }
                }
            }
            _ => {}
        }
    }
}

/// Speaks with one bridge until it leaves.
fn talk(stream: Box<dyn Stream>, number: u64, events: Events) -> mpsc::UnboundedSender<Value> {
    let (read, mut write) = tokio::io::split(stream);
    let (sender, mut frames) = mpsc::unbounded_channel::<Value>();
    tokio::spawn(async move {
        while let Some(frame) = frames.recv().await {
            if write.write_all(format!("{frame}\n").as_bytes()).await.is_err() {
                break;
            }
        }
        write.shutdown().await.ok();
    });
    tokio::spawn(async move {
        let mut lines = BufReader::new(read).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Ok(frame) = serde_json::from_str(&line) {
                events.send(Event::Frame(number, frame)).ok();
            }
        }
        events.send(Event::Left(number)).ok();
    });
    sender
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::{DuplexStream, Lines, ReadHalf, WriteHalf};

    /// A holder in this process, and bridges that come and go.
    struct Bench(Events);

    struct Bridge {
        lines: Lines<BufReader<ReadHalf<DuplexStream>>>,
        write: WriteHalf<DuplexStream>,
    }

    impl Bench {
        fn new() -> Self {
            let (events, mut incoming) = mpsc::unbounded_channel();
            let sender = events.clone();
            tokio::spawn(async move {
                let mut holder = Holder::default();
                while let Some(event) = incoming.recv().await {
                    holder.handle(event, &sender);
                }
            });
            Self(events)
        }

        async fn bridge(&self) -> (Bridge, Value) {
            let (ours, theirs) = tokio::io::duplex(1 << 20);
            self.0.send(Event::Bridge(Box::new(theirs))).ok();
            let (read, write) = tokio::io::split(ours);
            let mut bridge = Bridge { lines: BufReader::new(read).lines(), write };
            let held = bridge.next("held").await;
            (bridge, held["all"].clone())
        }
    }

    impl Bridge {
        async fn say(&mut self, frame: Value) {
            self.write.write_all(format!("{frame}\n").as_bytes()).await.unwrap();
        }

        async fn next(&mut self, kind: &str) -> Value {
            let wait = async {
                loop {
                    let line = self.lines.next_line().await.unwrap().expect("the holder is there");
                    let frame: Value = serde_json::from_str(&line).unwrap();
                    if frame["type"] == kind {
                        return frame;
                    }
                }
            };
            tokio::time::timeout(Duration::from_secs(10), wait).await.unwrap_or_else(|_| panic!("no {kind}"))
        }

        /// Reads output until it has this, and says where that ends.
        async fn until(&mut self, wanted: &str) -> (String, u64) {
            let (mut said, mut end) = (String::new(), 0);
            while !said.contains(wanted) {
                let frame = self.next("output").await;
                let bytes = BASE64_STANDARD.decode(text(&frame, "data")).unwrap();
                end = frame["at"].as_u64().unwrap() + bytes.len() as u64;
                said += &String::from_utf8_lossy(&bytes);
            }
            (said, end)
        }
    }

    fn script(id: &str, script: &str) -> Value {
        json!({"type": "start", "id": id, "program": "/bin/sh", "args": ["-c", script], "cwd": "/",
            "env": {"PATH": "/usr/bin:/bin"}, "note": {"sid": "chat"}})
    }

    fn input(id: &str, at: u64, note: Value, line: &str) -> Value {
        json!({"type": "input", "id": id, "at": at, "note": note, "data": BASE64_STANDARD.encode(line)})
    }

    #[tokio::test]
    async fn an_agent_goes_on_while_no_bridge_is_there() {
        let bench = Bench::new();
        let (mut first, held) = bench.bridge().await;
        assert_eq!(held, json!([]));
        first.say(script("a", "echo one; read x; echo got $x; sleep 0.3; echo later; read y; echo and $y")).await;
        let (_, at) = first.until("one\n").await;
        first.say(input("a", at, json!({"n": 1}), "hello\n")).await;
        first.until("got hello\n").await;
        drop(first);
        tokio::time::sleep(Duration::from_millis(600)).await;

        let (mut second, held) = bench.bridge().await;
        let one = &held[0];
        assert_eq!((&one["note"]["sid"], &one["at"], &one["exited"]), (&json!("chat"), &json!(at), &json!(false)));
        assert_eq!(one["notes"], json!([{"at": at, "note": {"n": 1}}]));
        second.say(json!({"type": "attach", "id": "a"})).await;
        // All of it again, with what nobody heard.
        let (said, end) = second.until("later\n").await;
        assert_eq!(said, "one\ngot hello\nlater\n");
        second.say(json!({"type": "mark", "id": "a", "at": end, "through": 1})).await;
        second.say(input("a", end, json!({"n": 2}), "bye\n")).await;
        second.until("and bye\n").await;
        assert!(text(&second.next("exited").await, "status").contains('0'));

        // Its end is kept as well, until someone was told and says so.
        let (mut third, held) = bench.bridge().await;
        assert_eq!(held[0]["start"], end);
        assert_eq!((&held[0]["notes"][0]["note"]["n"], &held[0]["exited"]), (&json!(2), &json!(true)));
        third.say(json!({"type": "attach", "id": "a"})).await;
        assert_eq!(third.until("bye\n").await.0, "and bye\n");
        third.next("exited").await;
        third.say(json!({"type": "kill", "id": "a"})).await;
        third.say(script("b", "echo up")).await;
        third.until("up").await;
        let (_, held) = bench.bridge().await;
        assert_eq!(held.as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_terminal_goes_on_and_an_old_bridge_is_not_heard() {
        let bench = Bench::new();
        let (mut first, _) = bench.bridge().await;
        let mut frame = script("t", "stty size; read x; echo you said $x; stty size; sleep 60");
        (frame["columns"], frame["lines"]) = (70.into(), 20.into());
        first.say(frame).await;
        first.until("20 70").await;
        let (mut second, _) = bench.bridge().await;
        first.say(input("t", 0, Value::Null, "old\n")).await;
        second.say(json!({"type": "attach", "id": "t"})).await;
        second.until("20 70").await;
        second.say(json!({"type": "resize", "id": "t", "columns": 90, "lines": 30})).await;
        second.say(input("t", 0, Value::Null, "new\n")).await;
        let (said, _) = second.until("30 90").await;
        assert!(said.contains("you said new"), "{said}");
        second.say(json!({"type": "kill", "id": "t"})).await;
        // Answered after it, so that was heard.
        second.say(json!({"type": "start", "id": "x", "program": "/no/such", "cwd": "/"})).await;
        second.next("failed").await;
        let (_, held) = bench.bridge().await;
        assert_eq!(held, json!([]));
    }

    #[tokio::test]
    async fn a_flood_waits_for_the_bridge_and_a_program_that_is_missing_is_told() {
        let bench = Bench::new();
        let (mut bridge, _) = bench.bridge().await;
        let mut frame = script("t", "yes");
        (frame["columns"], frame["lines"]) = (80.into(), 24.into());
        bridge.say(frame).await;
        let mut end = 0;
        while let Ok(line) = tokio::time::timeout(Duration::from_millis(500), bridge.lines.next_line()).await {
            let frame: Value = serde_json::from_str(&line.unwrap().unwrap()).unwrap();
            if frame["type"] == "output" {
                end =
                    frame["at"].as_u64().unwrap() + BASE64_STANDARD.decode(text(&frame, "data")).unwrap().len() as u64;
            }
        }
        assert!((AHEAD..AHEAD * 2).contains(&end), "{end}");
        bridge.say(json!({"type": "got", "id": "t", "at": end})).await;
        assert_eq!(bridge.next("output").await["at"], end);
        bridge.say(json!({"type": "kill", "id": "t"})).await;
        bridge.say(json!({"type": "start", "id": "x", "program": "/no/such", "args": [], "cwd": "/", "env": {}})).await;
        assert_eq!(bridge.next("failed").await["id"], "x");
    }

    #[tokio::test]
    async fn a_program_ends_although_another_holds_its_output() {
        let bench = Bench::new();
        let (mut bridge, _) = bench.bridge().await;
        bridge.say(script("a", "sleep 30 & echo done")).await;
        bridge.until("done").await;
        bridge.next("exited").await;
    }
}
