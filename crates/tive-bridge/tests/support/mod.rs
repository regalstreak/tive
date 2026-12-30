//! Runs a real bridge in a folder of its own and talks to it like the app does.
#![allow(dead_code)] // Each suite is its own crate and uses a different part.

use std::net::{Ipv4Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::{Error, Message, WebSocket, client};

const PATIENCE: Duration = Duration::from_secs(40);

/// What a chat in a terminal comes by.
#[cfg(unix)]
pub type Local = std::os::unix::net::UnixStream;
#[cfg(windows)]
pub type Local = TcpStream;

#[cfg(unix)]
pub fn local(place: &Path) -> std::io::Result<Local> {
    Local::connect(place)
}

#[cfg(windows)]
pub fn local(place: &Path) -> std::io::Result<Local> {
    let port = std::fs::read_to_string(place)?.trim().parse().map_err(std::io::Error::other)?;
    Local::connect((Ipv4Addr::LOCALHOST, port))
}

pub const TOKEN: &str = "testtoken";
pub const LIVE_TOKEN: &str = "livetesttoken";

/// `REAL_PI=1` runs the suites against the installed `pi` and its default model.
/// What only the fake can promise is then not checked.
pub fn fake() -> bool {
    std::env::var_os("REAL_PI").is_none()
}

/// A port no other test has. It is not checked by opening it: a bridge that
/// another test starts in that moment would inherit the open port and keep it.
fn next_port() -> u16 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // Below the range the system hands out by itself.
    (20_000 + (std::process::id() * 64 + NEXT.fetch_add(1, Ordering::Relaxed)) % 28_000) as u16
}

fn answers_as(port: u16, pid: u32) -> std::io::Result<bool> {
    use std::io::{Read as _, Write as _};
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    stream.write_all(
        format!("GET /health?token={TOKEN} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n").as_bytes(),
    )?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok();
    Ok(answer.contains(&format!("\"pid\":{pid}")))
}

pub struct Bridge {
    child: Option<Child>,
    pub port: u16,
    pub dir: PathBuf,
    /// For the bridge, on top of what every test needs.
    env: Vec<(String, String)>,
}

impl Bridge {
    /// With a stand-in for an ACP agent, installed as OpenCode.
    pub fn start_with_acp(env: &[(&str, &str)]) -> Self {
        let mut env: Vec<_> = env.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
        env.push(("TIVE_OPENCODE_BIN".into(), env!("CARGO_BIN_EXE_fakeacp").into()));
        Self::start_with(env)
    }

    pub fn start() -> Self {
        Self::start_with(Vec::new())
    }

    pub fn start_with(env: Vec<(String, String)>) -> Self {
        let dir = std::env::temp_dir().join(format!("tive-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]));
        for folder in ["sessions", "state", "a", "b"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let mut bridge = Self { child: None, port: next_port(), dir, env };
        while !bridge.try_launch() {
            bridge.port = next_port();
        }
        bridge
    }

    /// Kills the bridge without warning and starts it again on the same files.
    pub fn restart(&mut self) {
        self.kill();
        self.launch();
    }

    /// Asks the bridge to end, and waits for it.
    #[cfg(unix)]
    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            Command::new("kill").arg(child.id().to_string()).status().ok();
            child.wait().ok();
        }
    }

    pub fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            child.kill().ok();
            child.wait().ok();
        }
    }

    #[track_caller]
    pub fn launch(&mut self) {
        // What a killed bridge was just starting can hold on to its port for a moment.
        let is_up = (0..10).any(|_| {
            self.try_launch() || {
                std::thread::sleep(Duration::from_millis(200));
                false
            }
        });
        assert!(is_up, "the bridge did not start:\n{}", self.log());
    }

    /// Returns whether the bridge is running; it is not when the port is taken.
    #[track_caller]
    fn try_launch(&mut self) -> bool {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tive-bridge"));
        command
            .env("PORT", self.port.to_string())
            // Never the agents of whoever runs the tests.
            .envs(
                ["CLAUDE", "CODEX", "OPENCODE", "CURSOR", "GEMINI", "ANTIGRAVITY", "COPILOT"]
                    .map(|id| (format!("TIVE_{id}_BIN"), "")),
            )
            .env("PI_TOKEN", TOKEN)
            // The tests say yes for the user. `tests/hands.rs` is about who may.
            .env("TIVE_HANDS", "any")
            .env("TIVE_TRUSTED", &self.dir)
            .env("SHELL", "/bin/bash")
            .env("PI_CWD", self.project("a"))
            .env("PI_SESSIONS_DIR", self.dir.join("sessions"))
            .env("TIVECODE_STATE_DIR", self.dir.join("state"))
            .env("TIVECODE_LIVE_SOCK", self.socket())
            .env("TIVECODE_LIVE_TOKEN", LIVE_TOKEN)
            .env_remove("TIVECODE_SCHEDULES")
            .envs(self.env.clone())
            .stdin(Stdio::null());
        if fake() {
            command.env("PI_BIN", env!("CARGO_BIN_EXE_fakepi"));
        }
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("bridge.log")).unwrap();
        command.stderr(log);
        let child = self.child.insert(command.spawn().unwrap());
        let deadline = Instant::now() + PATIENCE;
        // It has to be this one that answers: a process that a killed bridge was
        // just starting can hold on to its ports for a moment.
        let is_up = |pid: u32| {
            let listens = local(&self.dir.join("live.sock")).is_ok();
            answers_as(self.port, pid).unwrap_or(false) && listens
        };
        while !is_up(child.id()) {
            if child.try_wait().unwrap().is_some() {
                let log = self.log();
                assert!(log.contains("already in use"), "the bridge did not start:\n{log}");
                return false;
            }
            assert!(Instant::now() < deadline, "the bridge did not start:\n{}", self.log());
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("bridge.log")).unwrap_or_default()
    }

    pub fn socket(&self) -> PathBuf {
        self.dir.join("live.sock")
    }

    /// One of the two project folders, `a` (the default) and `b`.
    pub fn project(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    pub fn schedules_file(&self) -> PathBuf {
        self.dir.join("state/schedules.json")
    }

    pub fn session_files(&self, sid: &str) -> usize {
        let files = std::fs::read_dir(self.dir.join("sessions")).unwrap().flatten();
        files.filter(|file| file.file_name().to_string_lossy().contains(sid)).count()
    }

    /// The status line that answers an HTTP request with these headers.
    pub fn request(&self, path: &str, headers: &str) -> String {
        use std::io::{Read as _, Write as _};
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let headers = headers.replace("{port}", &self.port.to_string());
        let upgrade = "Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n";
        let upgrade = if path.starts_with("/health") { "" } else { upgrade };
        stream.write_all(format!("GET {path} HTTP/1.1\r\n{headers}{upgrade}\r\n").as_bytes()).unwrap();
        let mut answer = Vec::new();
        let mut chunk = [0; 4096];
        // An open socket does not end, so the first piece has to do.
        if let Ok(count) = stream.read(&mut chunk) {
            answer.extend_from_slice(&chunk[..count]);
        }
        if path.starts_with("/health") {
            stream.read_to_end(&mut answer).ok();
        }
        String::from_utf8_lossy(&answer).into_owned()
    }

    pub fn connect(&self) -> Client {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).unwrap();
        let url = format!("ws://127.0.0.1:{}/ws?token={TOKEN}", self.port);
        let (socket, _) = client(url, stream).unwrap();
        Client { socket, frames: Vec::new() }
    }
}

impl Bridge {
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Who holds the agents and terminals, in a process of its own.
    pub fn holder(&self) -> Option<u32> {
        // Where a test keeps the state elsewhere, it is there, and would never end otherwise.
        let elsewhere = self.env.iter().find(|(name, _)| name == "TIVECODE_STATE_DIR").map(|(_, at)| PathBuf::from(at));
        let state = elsewhere.unwrap_or_else(|| self.dir.join("state"));
        let card = std::fs::read(state.join("holder.json")).ok()?;
        serde_json::from_slice::<Value>(&card).ok()?["pid"].as_u64().map(|pid| pid as u32)
    }

    /// Ends everything, as switching the computer off does.
    pub fn kill_all(&mut self) {
        self.kill();
        if let Some(pid) = self.holder() {
            let kill = if cfg!(windows) { ("taskkill", "/F /PID") } else { ("kill", "-9") };
            Command::new(kill.0).args(kill.1.split(' ')).arg(pid.to_string()).stdout(Stdio::null()).status().ok();
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.kill_all();
        if std::thread::panicking() {
            // Shown with the failure.
            println!("{}", self.log());
        }
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

pub struct Client {
    socket: WebSocket<TcpStream>,
    /// Everything received so far, in order.
    pub frames: Vec<Value>,
}

impl Client {
    pub fn send(&mut self, command: Value) {
        self.socket.send(Message::text(command.to_string())).unwrap();
    }

    /// Reads one frame, giving up after `limit`.
    fn read(&mut self, limit: Duration) -> bool {
        self.socket.get_ref().set_read_timeout(Some(limit.max(Duration::from_millis(1)))).unwrap();
        match self.socket.read() {
            Ok(Message::Text(text)) => self.frames.push(serde_json::from_str(&text).unwrap()),
            Ok(_) => {}
            Err(Error::Io(error))
                if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
            {
                return false;
            }
            Err(error) => panic!("connection lost: {error}"),
        }
        true
    }

    /// Collects whatever arrives during `time`.
    pub fn listen(&mut self, time: Duration) {
        let deadline = Instant::now() + time;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            self.read(left);
        }
    }

    /// The position after everything that has arrived by now, for `wait`.
    pub fn mark(&mut self) -> usize {
        while self.read(Duration::ZERO) {}
        self.frames.len()
    }

    /// The first frame from `from` on that matches, waiting for it if needed.
    #[track_caller]
    pub fn wait(&mut self, mut from: usize, what: &str, matches: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(found) = self.frames[from..].iter().find(|frame| matches(frame)) {
                return found.clone();
            }
            from = self.frames.len();
            if Instant::now() > deadline {
                let recent: Vec<_> = self.frames.iter().rev().take(8).map(|frame| &frame["type"]).collect();
                panic!("timed out waiting for {what}; latest frames first: {recent:?}");
            }
            self.read(Duration::from_millis(100));
        }
    }

    /// Waits for a frame of this type.
    #[track_caller]
    /// Where the first frame since `from` is that matches.
    pub fn position(&self, from: usize, matches: impl Fn(&Value) -> bool) -> usize {
        from + self.frames[from..].iter().position(matches).expect("it was waited for")
    }

    pub fn count(&self, from: usize, matches: impl Fn(&Value) -> bool) -> usize {
        self.frames[from..].iter().filter(|frame| matches(frame)).count()
    }

    pub fn wait_type(&mut self, from: usize, kind: &str) -> Value {
        self.wait(from, kind, |frame| frame["type"] == kind)
    }

    #[track_caller]
    pub fn wait_meta(&mut self, from: usize, sid: &str, what: &str, matches: impl Fn(&Value) -> bool) -> Value {
        let is = |frame: &Value| frame["type"] == "meta" && frame["sid"] == sid && matches(&frame["meta"]);
        self.wait(from, what, is)["meta"].clone()
    }

    /// Waits for a turn to finish and returns its `status`.
    #[track_caller]
    pub fn wait_done(&mut self, from: usize, sid: &str) -> Value {
        self.wait(from, "the turn to finish", |f| f["type"] == "status" && f["sid"] == sid && f["done"] == true)
    }

    /// Waits for streamed text.
    #[track_caller]
    pub fn wait_text(&mut self, from: usize, sid: &str) {
        self.wait(from, "streamed text", |f| f["type"] == "a" && f["sid"] == sid);
    }

    /// Creates a chat and returns its id and first snapshot.
    #[track_caller]
    pub fn new_chat(&mut self, cwd: &Path) -> (String, Value) {
        let from = self.mark();
        self.send(json!({"type": "new", "localId": "new", "cwd": cwd}));
        let sid = self.wait_type(from, "created")["sid"].as_str().unwrap().to_owned();
        let snapshot = self.wait(from, "its snapshot", |f| f["type"] == "session" && f["sid"] == *sid);
        (sid, snapshot)
    }

    #[track_caller]
    pub fn open(&mut self, sid: &str) -> Value {
        let from = self.mark();
        self.send(json!({"type": "open", "sid": sid}));
        self.wait(from, "a snapshot", |f| f["type"] == "session" && f["sid"] == sid)
    }

    /// Sends a prompt and returns the position before it.
    pub fn prompt(&mut self, sid: &str, text: &str, local_id: &str) -> usize {
        let from = self.mark();
        self.send(json!({"type": "prompt", "sid": sid, "text": text, "localId": local_id}));
        from
    }

    /// Sends a prompt and waits for the whole turn.
    #[track_caller]
    pub fn turn(&mut self, sid: &str, text: &str, local_id: &str) {
        let from = self.prompt(sid, text, local_id);
        self.wait_done(from, sid);
        self.wait_meta(from, sid, "the chat to be idle", |meta| meta["busy"] == false);
    }

    /// The chat's messages, put together from the frames the way the app does.
    pub fn messages(&self, sid: &str) -> Vec<Value> {
        let mut list: Vec<Value> = Vec::new();
        for frame in self.frames.iter().filter(|frame| frame["sid"] == sid) {
            let at = |list: &[Value], id: &Value| list.iter().position(|message| message["id"] == *id);
            match text(frame, "type") {
                "session" => list = frame["messages"].as_array().unwrap().clone(),
                "m" => match at(&list, &frame["msg"]["id"]) {
                    Some(ix) => list[ix] = frame["msg"].clone(),
                    None => list.push(frame["msg"].clone()),
                },
                "d" => {
                    if let Some(ix) = at(&list, &frame["id"]) {
                        list.remove(ix);
                    }
                }
                "a" => {
                    if let Some(ix) = at(&list, &frame["id"]) {
                        for field in ["text", "thinking"] {
                            list[ix][field] = format!("{}{}", text(&list[ix], field), text(frame, field)).into();
                        }
                    }
                }
                _ => {}
            }
        }
        list
    }

    /// Checks that no frame of the chat from `from` on is missing or repeated. A
    /// snapshot starts a new count.
    #[track_caller]
    pub fn assert_no_gaps(&self, from: usize, sid: &str) {
        let mut last = None;
        let mut counted = 0;
        for frame in self.frames[from..].iter().filter(|frame| frame["sid"] == sid) {
            let Some(seq) = frame["seq"].as_u64() else { continue };
            if let Some(last) = last.filter(|_| frame["type"] != "session") {
                assert_eq!(seq, last + 1, "gap before {frame}");
                counted += 1;
            }
            last = Some(seq);
        }
        assert!(counted > 0, "there was nothing to check");
    }
}

/// A string field, empty when missing.
pub fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// Asks an address of ours, and returns the head of the answer and its body.
#[allow(dead_code, reason = "not every test does")]
pub async fn http(address: &str, method: &str, lines: &str, body: &[u8]) -> (String, Vec<u8>) {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let (host, path) = address.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let mut stream = tokio::net::TcpStream::connect(host).await.unwrap();
    let head = format!("{method} /{path} HTTP/1.1\r\nHost: {host}\r\n{lines}\r\n");
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(body).await.unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.unwrap();
    let end = answer.windows(4).position(|part| part == b"\r\n\r\n").expect("an answer");
    let body = answer.split_off(end + 4);
    (String::from_utf8(answer).unwrap(), body)
}

impl Client {
    /// Of a connection that was made in another way.
    pub fn of(socket: WebSocket<TcpStream>) -> Self {
        Self { socket, frames: Vec::new() }
    }
}
