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

/// What `TIVE_CLOCK` has the app say: when it looked different, and how.
fn looks_of(said: &str) -> Vec<(f64, &str)> {
    said.lines()
        .filter_map(|line| line.strip_prefix("clock ")?.split_once(' '))
        .filter_map(|(at, looks)| Some((at.parse().ok()?, looks)))
        .filter(|(_, looks)| looks.contains("blocks="))
        .collect()
}

fn is_full(looks: &str) -> bool {
    !looks.contains("chats=0") && !looks.contains("messages=0")
}

/// What the Mac app needs, with the same chats and terminals: how long until all is in its place, how
/// long a chat takes and a letter. It has to be built with the feature `pictures`, as it draws in the background.
fn app_numbers(bridge: &Bridge, numbers: &mut Numbers) {
    let Some(program) = std::env::var_os("TIVE_APP") else {
        return println!("the app is not measured, as TIVE_APP does not say where it is");
    };
    let run = |steps: &str| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let mut app = std::process::Command::new(&program);
        app.env("TIVE_HOME", bridge.dir.join("app"))
            .env("TIVE_URL", format!("ws://127.0.0.1:{}", bridge.port()))
            .env("TIVE_TOKEN", support::TOKEN)
            .env("TIVE_PREFS", bridge.dir.join("app/desktop.json"))
            .env("TIVE_BACKGROUND", "1")
            .env("TIVE_CLOCK", (now.as_secs_f64() * 1000.).to_string())
            .env("TIVE_KEYS", steps)
            .env_remove("TIVE_CHAT")
            .stdin(std::process::Stdio::null());
        let said = app.output().unwrap();
        String::from_utf8_lossy(&said.stderr).into_owned()
    };
    std::fs::create_dir_all(bridge.dir.join("app")).unwrap();
    run("wait cmd-q wait wait wait");
    // From the second start on, what was there is there at once.
    let said =
        run("wait chats@20 wait ctrl-` wait wait echo@40 wait draw@60 glide@272,400,380,60 cmd-q wait wait wait");
    let looks = looks_of(&said);
    let (_, place) = *looks.iter().find(|(_, looks)| is_full(looks)).unwrap_or_else(|| panic!("no chat: {said}"));
    // The quickest of a few, as whatever else runs on this computer gets in the way of one start.
    let starts: Vec<_> = (0..5).map(|_| run("cmd-q wait")).collect();
    let quickest = |is_it: fn(&str) -> bool| {
        let at = |said: &String| looks_of(said).iter().find(|(_, looks)| is_it(looks)).map_or(f64::MAX, |(at, _)| *at);
        starts.iter().map(at).fold(f64::MAX, f64::min)
    };
    numbers.is("the app is started, until its first picture", quickest(|_| true), 500., "ms");
    let there = quickest(is_full);
    numbers.is("and until all is in its place", there, 500., "ms");
    // Until somebody does something, which is after three seconds.
    let blocks = |looks: &str| looks.split_once("list=").unwrap().1.to_owned();
    let moved = looks.iter().filter(|(at, looks)| *at > there && *at < 3000. && blocks(looks) != blocks(place)).count();
    numbers.is("what moves after that", moved as f64, 0., "");
    let widths = looks.iter().filter_map(|(_, looks)| looks.split_once("list=")?.1.split(' ').next());
    let widths = widths.collect::<std::collections::HashSet<_>>().len();
    assert!(widths > 30, "the edge of the list was not dragged, it had {widths} widths");
    let of = |what: &str| -> Option<f64> {
        let line = said.lines().find_map(|line| line.strip_prefix(what)?.strip_prefix(": median "))?;
        line.split_whitespace().next()?.parse().ok()
    };
    for (what, name, most) in [
        ("chats", "another chat is chosen in the app, until it is drawn", 80.),
        ("back", "a letter typed into a terminal is back in the app", 12.),
        ("drawn", "and drawn", 12.),
        ("drawing", "the whole window is drawn", 12.),
        ("dragging", "a step of dragging the edge of the list, until it is drawn", 12.),
    ] {
        numbers.is(name, of(what).unwrap_or_else(|| panic!("no {what}: {said}")), most, "ms");
    }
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

    app_numbers(&bridge, &mut numbers);

    let lock = std::fs::read(bridge.dir.join("state/bridge.lock")).unwrap();
    let pid = serde_json::from_slice::<Value>(&lock).unwrap()["pid"].as_u64().unwrap();
    numbers.is("memory of the bridge with all of that", memory(pid), 250., "MB");
    numbers.is("memory of what holds the terminals", memory(bridge.holder().unwrap_or_default().into()), 150., "MB");

    let broken: Vec<_> = numbers.0.iter().filter(|(_, measured, most, _)| measured > most).collect();
    assert!(broken.is_empty(), "these do not hold: {broken:#?}");
}
