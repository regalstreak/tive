//! Numbers that must hold, with a hundred chats and fifty terminals. Measured on
//! purpose, with nothing else going on and optimized: `scripts/numbers.sh`.

mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{Value, json};
use support::{Bridge, Client, text};

const CHATS: usize = 100;
const TERMINALS: usize = 50;

struct Numbers(Vec<(String, f64, f64, &'static str)>);

impl Numbers {
    fn is(&mut self, what: &str, measured: f64, most: f64, unit: &'static str) {
        println!("{:<58} {measured:>8.1} {unit:<3} (at most {most})", what);
        self.0.push((what.to_owned(), measured, most, unit));
    }

    fn time(&mut self, what: &str, took: Duration, most: f64) {
        self.is(what, took.as_secs_f64() * 1000., most, "ms");
    }
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

/// A chat of pi as it lies on the disk, with a few hundred messages.
fn write_chat(sessions: &Path, cwd: &Path, number: usize) -> String {
    let sid = uuid::Uuid::new_v4().to_string();
    let at = "2026-12-01T10:00:00.000Z";
    let mut lines = vec![json!({"type": "session", "version": 3, "id": sid, "timestamp": at, "cwd": cwd})];
    let mut parent = Value::Null;
    for turn in 0..150 {
        for role in ["user", "assistant"] {
            let id = format!("{turn:04}{}", &role[..1]);
            let said = match role {
                "user" => format!("Question {turn} of chat {number}"),
                _ => format!("Answer {turn}. {}\n\n```rust\nfn main() {{}}\n```", "It has some words. ".repeat(40)),
            };
            let content = json!([{"type": "text", "text": said}]);
            lines.push(json!({"type": "message", "id": id, "parentId": parent, "timestamp": at,
                "message": {"role": role, "content": content, "timestamp": 1_796_119_200_000_i64}}));
            parent = id.into();
        }
    }
    let folder = sessions.join("--numbers--");
    std::fs::create_dir_all(&folder).unwrap();
    let body: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(folder.join(format!("2026-12-01T10-00-00-000Z_{sid}.jsonl")), body).unwrap();
    sid
}

/// Megabytes in use by a process.
fn memory(pid: u64) -> f64 {
    let said = std::process::Command::new("ps").args(["-o", "rss=", "-p", &pid.to_string()]).output().unwrap();
    String::from_utf8_lossy(&said.stdout).trim().parse::<f64>().unwrap_or(0.) / 1024.
}

fn ping(app: &mut Client) -> Duration {
    let (from, asked) = (app.mark(), Instant::now());
    app.send(json!({"type": "ping"}));
    app.wait_type(from, "pong");
    asked.elapsed()
}

#[cfg(unix)]
#[test]
#[ignore = "measures, so nothing else may run: scripts/numbers.sh"]
fn numbers_hold_with_a_hundred_chats_and_fifty_terminals() {
    let mut numbers = Numbers(Vec::new());
    let mut bridge = Bridge::start();
    bridge.kill_all();
    let (sessions, project) = (bridge.dir.join("sessions"), bridge.project("a"));
    let chats: Vec<_> = (0..CHATS).map(|number| write_chat(&sessions, &project, number)).collect();

    let started = Instant::now();
    bridge.launch();
    numbers.time("the bridge starts, until it lets an app in", started.elapsed(), 500.);
    let mut app = bridge.connect();
    let is_all = |frame: &Value| {
        frame["type"] == "sessions" && frame["sessions"].as_array().is_some_and(|all| all.len() >= CHATS)
    };
    app.wait(0, "all chats to be listed", is_all);
    numbers.time("and lists 100 chats, the first time", started.elapsed(), 1500.);
    let times = (0..10).map(|_| {
        let asked = Instant::now();
        let mut app = bridge.connect();
        app.wait(0, "the list", is_all);
        asked.elapsed()
    });
    numbers.time("another app connects and has the list", median(times.collect()), 60.);

    let first = chats.iter().take(30).map(|sid| {
        let asked = Instant::now();
        app.open(sid);
        asked.elapsed()
    });
    numbers.time("a chat of 300 messages opens, the first time", median(first.collect()), 60.);
    let again = (0..20).map(|n| {
        let asked = Instant::now();
        app.open(&chats[28 + n % 2]);
        asked.elapsed()
    });
    numbers.time("and one that was open just before", median(again.collect()), 25.);

    let mut shells = Vec::new();
    for _ in 0..TERMINALS {
        let from = app.mark();
        app.send(json!({"type": "terminal_new", "sid": chats[0], "columns": 100, "lines": 30, "id": "t"}));
        let made = app.wait(from, "a terminal", |frame| frame["type"] == "terminal_started" && frame["id"] == "t");
        shells.push(text(&made, "terminal").to_owned());
    }
    app.listen(Duration::from_secs(3));
    let shell = shells[TERMINALS / 2].clone();
    app.send(json!({"type": "terminal_view", "terminal": shell, "columns": 100, "lines": 30}));
    app.listen(Duration::from_millis(500));
    let encoded = |text: &str| base64::prelude::BASE64_STANDARD.encode(text);
    let mut echoes = Vec::new();
    for _ in 0..60 {
        let (from, typed) = (app.mark(), Instant::now());
        app.send(json!({"type": "terminal_input", "terminal": shell, "data": encoded("a")}));
        app.wait(from, "the letter", |f| f["type"] == "terminal_output" && f["terminal"] == *shell && f["old"] != true);
        echoes.push(typed.elapsed());
        app.send(json!({"type": "terminal_got", "terminal": shell}));
        app.listen(Duration::from_millis(15));
    }
    echoes.sort();
    numbers.time("a typed letter is back, with 50 terminals", echoes[30], 8.);
    numbers.time("the slowest but three of 60", echoes[56], 25.);

    // Twenty of them print as fast as they can.
    for shell in shells.iter().take(20) {
        app.send(json!({"type": "terminal_input", "terminal": shell, "data": encoded("\u{15}yes | head -2000000\r")}));
    }
    app.listen(Duration::from_millis(300));
    let pings: Vec<_> = (0..40).map(|_| ping(&mut app)).collect();
    numbers.time("an answer while 20 terminals print without end", median(pings), 25.);
    let mut echoes = Vec::new();
    for _ in 0..20 {
        let (from, typed) = (app.mark(), Instant::now());
        app.send(json!({"type": "terminal_input", "terminal": shell, "data": encoded("a")}));
        app.wait(from, "the letter", |f| f["type"] == "terminal_output" && f["terminal"] == *shell);
        echoes.push(typed.elapsed());
        app.send(json!({"type": "terminal_got", "terminal": shell}));
    }
    numbers.time("and a letter typed in another one", median(echoes), 100.);
    app.listen(Duration::from_secs(8));

    let lock = std::fs::read(bridge.dir.join("state/bridge.lock")).unwrap();
    let pid = serde_json::from_slice::<Value>(&lock).unwrap()["pid"].as_u64().unwrap();
    numbers.is("memory of the bridge with all of that", memory(pid), 250., "MB");
    numbers.is("memory of what holds the terminals", memory(bridge.holder().unwrap_or_default().into()), 150., "MB");

    let broken: Vec<_> = numbers.0.iter().filter(|(_, measured, most, _)| measured > most).collect();
    assert!(broken.is_empty(), "these do not hold: {broken:#?}");
}
