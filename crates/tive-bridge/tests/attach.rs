//! Chats that run in a terminal. The test plays the pi extension.

mod support;

use std::io::{BufRead as _, BufReader, ErrorKind, Write as _};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use support::{Bridge, Client, LIVE_TOKEN, text};

struct Terminal {
    stream: BufReader<support::Local>,
    line: Vec<u8>,
    frames: Vec<Value>,
    closed: bool,
    events: u64,
}

impl Terminal {
    fn connect(bridge: &Bridge, attach: Value) -> Self {
        let stream = support::local(&bridge.socket()).unwrap();
        stream.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
        let mut terminal =
            Self { stream: BufReader::new(stream), line: Vec::new(), frames: Vec::new(), closed: false, events: 0 };
        terminal.send(attach);
        terminal
    }

    /// Attaches and waits for the bridge to agree.
    #[track_caller]
    fn attach(bridge: &Bridge, sid: &str, pid: u32) -> Self {
        let mut terminal = Self::connect(bridge, hello(bridge, sid, pid));
        terminal.wait("attached");
        terminal
    }

    fn send(&mut self, frame: Value) {
        self.stream.get_mut().write_all(format!("{frame}\n").as_bytes()).unwrap();
    }

    fn event(&mut self, event: Value) {
        self.events += 1;
        self.send(json!({"type": "event", "seq": self.events, "event": event}));
    }

    fn read(&mut self) {
        match self.stream.read_until(b'\n', &mut self.line) {
            Ok(0) => self.closed = true,
            Ok(_) => {
                self.frames.push(serde_json::from_slice(&self.line).unwrap());
                self.line.clear();
            }
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => self.closed = true,
        }
    }

    /// The next unread frame of this type.
    #[track_caller]
    fn wait(&mut self, kind: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(ix) = self.frames.iter().position(|frame| frame["type"] == kind) {
                return self.frames.remove(ix);
            }
            assert!(!self.closed && Instant::now() < deadline, "no {kind}; got {:?}", self.frames);
            self.read();
        }
    }

    /// Whether the bridge hangs up within `time`.
    fn closes_within(&mut self, time: Duration) -> bool {
        let deadline = Instant::now() + time;
        while !self.closed && Instant::now() < deadline {
            self.read();
        }
        self.closed
    }
}

fn hello(bridge: &Bridge, sid: &str, pid: u32) -> Value {
    json!({"type": "attach", "token": LIVE_TOKEN, "sid": sid, "cwd": bridge.project("a"), "pid": pid})
}

fn new_sid() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// The id of a process that has ended.
fn dead_pid() -> u32 {
    let (program, args): (_, &[&str]) = if cfg!(windows) { ("cmd", &["/c", "exit"]) } else { ("true", &[]) };
    let mut child = std::process::Command::new(program).args(args).spawn().unwrap();
    child.wait().unwrap();
    child.id()
}

#[track_caller]
fn wait_user_message(app: &mut Client, from: usize, sid: &str, body: &str) -> Value {
    let is = |f: &Value| f["type"] == "m" && f["sid"] == sid && f["msg"]["role"] == "user" && f["msg"]["text"] == body;
    app.wait(from, "the user's message", is)
}

#[test]
fn a_wrong_token_is_rejected() {
    let bridge = Bridge::start();
    let mut attach = hello(&bridge, &new_sid(), std::process::id());
    attach["token"] = "wrong".into();
    let rejected = Terminal::connect(&bridge, attach).wait("attach_rejected");
    assert!(text(&rejected, "reason").to_lowercase().contains("token"), "{rejected}");
}

#[test]
fn the_app_and_the_terminal_share_a_chat() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let sid = new_sid();
    let mut terminal = Terminal::attach(&bridge, &sid, std::process::id());
    let snapshot = app.open(&sid);
    assert_eq!(snapshot["meta"]["live"], true);
    assert_eq!(snapshot["meta"]["attached"], true);

    // From the app to the terminal.
    let from = app.prompt(&sid, "hello from the app", "L1");
    let prompt = terminal.wait("prompt");
    assert_eq!(prompt["text"], "hello from the app");
    assert_eq!(wait_user_message(&mut app, from, &sid, "hello from the app")["msg"]["id"], "L1");
    terminal.send(json!({"type": "ack", "id": prompt["id"], "ok": true}));
    app.send(json!({"type": "prompt", "sid": sid, "text": "look", "localId": "L2",
        "attachments": [{"name": "x.png", "mimeType": "image/png", "data": "iVBORw0KGgo="}]}));
    let prompt = terminal.wait("prompt");
    assert_eq!(prompt["text"], "look");
    assert_eq!(prompt["images"], json!([{"type": "image", "mimeType": "image/png", "data": "iVBORw0KGgo="}]));
    terminal.send(json!({"type": "ack", "id": prompt["id"], "ok": true}));

    // And back: pi's own events become messages.
    let from = app.mark();
    terminal.event(json!({"type": "agent_start"}));
    app.wait_meta(from, &sid, "the chat to be busy", |meta| meta["busy"] == true);
    terminal.event(json!({"type": "message_start", "message": {"role": "assistant"}}));
    for delta in ["Hi from ", "terminal pi"] {
        terminal
            .event(json!({"type": "message_update", "assistantMessageEvent": {"type": "text_delta", "delta": delta}}));
    }
    app.wait_text(from, &sid);
    terminal.event(json!({"type": "message_end",
        "message": {"role": "assistant", "content": [{"type": "text", "text": "Hi from terminal pi"}]}}));
    terminal.event(json!({"type": "agent_settled"}));
    app.wait_done(from, &sid);
    let messages = app.messages(&sid);
    let reply = messages.iter().find(|m| m["role"] == "assistant").expect("a reply");
    assert_eq!(reply["text"], "Hi from terminal pi");
    terminal.event(json!({"type": "terminal_user_message", "text": "typed in terminal", "images": []}));
    wait_user_message(&mut app, from, &sid, "typed in terminal");
    assert_eq!(bridge.session_files(&sid), 0, "the bridge started a second pi");
}

#[test]
fn commands_run_in_the_terminal_and_leave_the_chat_idle() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let sid = new_sid();
    let mut terminal = Terminal::attach(&bridge, &sid, std::process::id());
    app.open(&sid);
    for (ix, answer) in [json!({"ok": true, "handled": true}), json!({"ok": false, "error": "no"})].iter().enumerate() {
        let from = app.prompt(&sid, "/reload", &format!("L{ix}"));
        let prompt = terminal.wait("prompt");
        assert_eq!((&prompt["text"], &prompt["expandPromptTemplates"]), (&json!("/reload"), &json!(true)));
        app.wait_meta(from, &sid, "the chat to be busy", |meta| meta["busy"] == true);
        let from = app.mark();
        let mut ack = answer.clone();
        (ack["type"], ack["id"]) = ("ack".into(), prompt["id"].clone());
        terminal.send(ack);
        app.wait_meta(from, &sid, "the chat to be idle", |meta| meta["busy"] == false);
    }
    app.send(json!({"type": "compact", "sid": sid, "instructions": "short"}));
    assert_eq!(terminal.wait("compact")["customInstructions"], "short");
}

#[test]
fn a_turn_that_breaks_off_says_why() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let sid = new_sid();
    let mut terminal = Terminal::attach(&bridge, &sid, std::process::id());
    app.open(&sid);
    let failed = json!({"type": "message_end", "message": {"role": "assistant", "content": [],
        "stopReason": "error", "errorMessage": "Connection error."}});
    let from = app.mark();
    terminal.event(json!({"type": "agent_start"}));
    terminal.event(failed.clone());
    // While the agent is still at it, it may try again.
    app.wait_meta(from, &sid, "a note", |meta| {
        text(meta, "note").contains("Trying again") && meta["problem"].is_null()
    });
    let from = app.mark();
    terminal.event(json!({"type": "message_start", "message": {"role": "assistant"}}));
    app.wait_meta(from, &sid, "no note", |meta| meta["note"].is_null());
    terminal.event(failed);
    terminal.event(json!({"type": "agent_settled"}));
    let meta = app.wait_meta(from, &sid, "the problem", |meta| meta["problem"].is_object());
    assert_eq!(meta["problem"]["detail"], "Connection error.");
    let from = app.mark();
    terminal.event(json!({"type": "agent_start"}));
    app.wait_meta(from, &sid, "no problem", |meta| meta["busy"] == true && meta["problem"].is_null());
}

#[test]
fn a_chat_belongs_to_one_live_terminal() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let sid = new_sid();
    // Any other program that runs, such as the bridge.
    let lock: Value = serde_json::from_slice(&std::fs::read(bridge.dir.join("state/bridge.lock")).unwrap()).unwrap();
    let (me, someone_else) = (std::process::id(), lock["pid"].as_u64().unwrap() as u32);

    let mut dead = Terminal::attach(&bridge, &sid, dead_pid());
    let mut first = Terminal::attach(&bridge, &sid, me);
    assert!(dead.closes_within(Duration::from_secs(5)), "a dead terminal should be replaced");

    let refused = Terminal::connect(&bridge, hello(&bridge, &sid, someone_else)).wait("attach_rejected");
    assert_eq!(refused["code"], "already_attached");
    assert!(!first.closes_within(Duration::from_millis(200)), "the first terminal should stay");

    let from = app.mark();
    let mut attach = hello(&bridge, &sid, me);
    attach["busy"] = true.into();
    Terminal::connect(&bridge, attach).wait("attached");
    app.wait(from, "a busy status", |f| f["type"] == "status" && f["sid"] == *sid && f["busy"] == true);
}

#[test]
fn stopping_and_detaching() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let sid = new_sid();
    let mut terminal = Terminal::attach(&bridge, &sid, std::process::id());
    app.open(&sid);
    terminal.event(json!({"type": "agent_start"}));
    app.wait_meta(0, &sid, "the chat to be busy", |meta| meta["busy"] == true);

    app.send(json!({"type": "abort", "sid": sid, "id": "stop"}));
    terminal.wait("abort");
    let aborted = app.wait_type(0, "aborted");
    assert_eq!((text(&aborted, "sid"), text(&aborted, "id")), (&*sid, "stop"));

    let from = app.mark();
    drop(terminal);
    let meta = app.wait_meta(from, &sid, "the terminal to be gone", |meta| meta["live"] == false);
    assert!(!text(&meta, "note").is_empty(), "nothing explains it: {meta}");
}

#[test]
fn a_terminal_takes_over_from_an_agent_nobody_used() {
    if !support::fake() {
        return;
    }
    let mut bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    app.turn(&sid, "hello", "L1");
    // One that did something keeps the chat.
    let refused = Terminal::connect(&bridge, hello(&bridge, &sid, std::process::id())).wait("attach_rejected");
    assert!(text(&refused, "reason").contains("already runs"), "{refused}");

    // The app is back before the terminal, and typing starts an agent.
    bridge.kill_all();
    bridge.launch();
    let mut app = bridge.connect();
    let from = app.mark();
    app.send(json!({"type": "open", "sid": sid}));
    let snapshot = app.wait(from, "the chat", |f| f["type"] == "session" && f["sid"] == *sid);
    assert_eq!(snapshot["meta"]["live"], false, "looking at a chat started an agent");
    app.send(json!({"type": "warm", "sid": sid}));
    app.wait_meta(from, &sid, "an agent for the chat", |meta| meta["live"] == true);
    let mut terminal = Terminal::attach(&bridge, &sid, std::process::id());
    app.wait_meta(from, &sid, "the terminal", |meta| meta["attached"] == true);
    app.prompt(&sid, "to the terminal", "L2");
    assert_eq!(terminal.wait("prompt")["text"], "to the terminal");
}
