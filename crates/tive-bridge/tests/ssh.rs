//! Another computer by way of `ssh`: a real `sshd` on this one, with keys of its own.
#![cfg(unix)]

#[path = "support/sshd.rs"]
mod sshd;
mod support;

use std::io::{BufRead as _, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use sshd::Sshd;
use support::{Bridge, http, text};
use tive_core::client::{Client, Event};
use tive_core::gate::{Gate, Way};
use tive_core::ssh::{self, Asker, Place, Question, Shared, Trouble, Wants};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

/// Puts Tive into a home, as the one that asks this bridge.
fn settle(home: &Path, bridge: &Bridge) {
    let bin = home.join(".tivecode/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_tive-bridge"), bin.join("tive")).unwrap();
    let config = json!({"port": bridge.port(), "token": support::TOKEN}).to_string();
    std::fs::write(home.join(".tivecode/config.json"), config).unwrap();
}

async fn next(app: &mut Client, what: &str, matches: impl Fn(&Event) -> bool) -> Event {
    let waiting = async {
        loop {
            let event = app.events.recv().await.expect("the connection goes on");
            if matches(&event) {
                return event;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(40), waiting).await.unwrap_or_else(|_| panic!("timed out: {what}"))
}

fn is(kind: &'static str) -> impl Fn(&Event) -> bool {
    move |event| matches!(event, Event::Frame(frame) if frame["type"] == kind)
}

/// All in one, as it says by the environment which `ssh` it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_is_reached_by_ssh() {
    // Judged as for the user, up to this program, which may be run by an agent.
    let hands = format!("below={}", std::process::id());
    let bridge = Bridge::start_with(vec![("TIVE_HANDS".into(), hands)]);
    let (home, empty) = (bridge.dir.join("home"), bridge.dir.join("empty"));
    let computers = [("box", &*home, ""), ("locked", &*home, "open sesame"), ("bare", &*empty, "")];
    let Some(sshd) = Sshd::start(&computers) else { return };
    settle(&home, &bridge);
    unsafe { std::env::set_var("TIVE_SSH", sshd.ssh()) };
    unsafe { std::env::set_var("TIVE_ASKPASS", env!("CARGO_BIN_EXE_tive-bridge")) };
    let place = |name: &str| Place::parse(name).unwrap();

    // An app, with chats, files, and ports of that computer.
    let shared = Shared::default();
    let (mut app, _wake, tunnels) = ssh::connect(place("box"), "Laptop".into(), &shared, Asker::Nobody);
    next(&mut app, "to be let in", is("hello")).await;
    app.commands.send(json!({"type": "new", "localId": "x"})).unwrap();
    let Event::Frame(created) = next(&mut app, "a chat", is("created")).await else { unreachable!() };
    app.commands.send(json!({"type": "prompt", "sid": created["sid"], "text": "hello", "localId": "p"})).unwrap();
    let done =
        |event: &Event| matches!(event, Event::Frame(frame) if frame["type"] == "status" && frame["done"] == true);
    next(&mut app, "an answer", done).await;
    // It shows that computer, and does not decide who may come in there.
    app.commands.send(json!({"type": "pair"})).unwrap();
    next(&mut app, "to be told no", is("error")).await;

    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = server.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = server.accept().await {
            tokio::spawn(async move {
                let mut asked = [0; 4];
                stream.read_exact(&mut asked).await.unwrap();
                stream.write_all(&asked).await.unwrap();
                stream.write_all(&vec![b'x'; 300_000]).await.unwrap();
            });
        }
    });
    let (here, _forwarding) = tunnels.open(port).await.unwrap();
    for asked in [b"page", b"icon"] {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", here)).await.unwrap();
        stream.write_all(asked).await.unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).await.unwrap();
        assert_eq!((&answer[..4], answer.len()), (&asked[..], 300_004));
    }
    let film = bridge.dir.join("a film.mp4");
    let bytes: Vec<u8> = (0..3_000_000_u32).map(|n| (n % 251) as u8).collect();
    std::fs::write(&film, &bytes).unwrap();
    let gate = Gate::open(Way::There(tunnels.clone())).await.unwrap();
    let address = gate.address(&film.to_string_lossy(), &[]);
    let (head, body) = http(&address, "GET", "Range: bytes=2000000-\r\n", b"").await;
    assert!(head.starts_with("HTTP/1.1 206") && body == bytes[2_000_000..], "{head}");
    // All of it, for whoever drags it out of the window; never half of it, nor over another.
    let copy = bridge.dir.join("copy of film.mp4");
    let get = |most: u64| {
        let (address, copy) = (address.clone(), copy.clone());
        tokio::task::spawn_blocking(move || tive_core::gate::fetch_to(&address, &copy, most))
    };
    assert!(get(1000).await.unwrap().unwrap_err().to_string().contains("too large") && !copy.exists());
    get(u64::MAX).await.unwrap().unwrap();
    assert!(std::fs::read(&copy).unwrap() == bytes);
    assert!(get(u64::MAX).await.unwrap().is_err(), "it is there already");
    let (head, body) = http(&address, "PUT", "Content-Length: 5\r\n", b"hello").await;
    let saved: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(head.starts_with("HTTP/1.1 201"), "{head}");
    assert_eq!(std::fs::read(text(&saved, "path")).unwrap(), b"hello");

    // A second chat beside it takes the same way, and a lost one comes back by itself.
    let (mut second, ..) = ssh::connect(place("box"), "Laptop".into(), &shared, Asker::Nobody);
    next(&mut second, "to be let in as well", is("hello")).await;
    sshd.cut();
    next(&mut app, "to hear of it", |event| matches!(event, Event::Disconnected(_))).await;
    next(&mut app, "to be back", is("hello")).await;
    next(&mut second, "to be back as well", is("hello")).await;

    // Tive is not everywhere, and that is said as such.
    let trouble = |name: &str, asker: Asker| {
        let place = place(name);
        async move { ssh::reach(&place, &asker).await.map(|(_, about)| about) }
    };
    assert_eq!(trouble("bare", Asker::Nobody).await, Err(Trouble::NotThere));
    assert!(matches!(trouble("nowhere.invalid", Asker::Nobody).await, Err(Trouble::Lost(_))));
    // Nobody is there who could give the passphrase.
    assert!(matches!(trouble("locked", Asker::Nobody).await, Err(Trouble::Refused(_))));
    drop((app, second, tunnels));

    // With someone there, all of it is asked: whether this is the computer, and the passphrase.
    sshd.forget();
    let heard = Arc::<Mutex<Vec<(Wants, String)>>>::default();
    let asker = |says: fn(Wants) -> Option<&'static str>| {
        let heard = heard.clone();
        Asker::App(Arc::new(move |question: Question| {
            heard.lock().unwrap().push((question.wants, question.text.clone()));
            let answer = says(question.wants);
            question.answer(answer.map(str::to_owned));
        }))
    };
    let about = trouble("locked", asker(|wants| Some(if wants == Wants::Secret { "open sesame" } else { "" }))).await;
    assert_eq!(about.unwrap()["version"], env!("CARGO_PKG_VERSION"));
    let asked = std::mem::take(&mut *heard.lock().unwrap());
    assert_eq!(asked.iter().map(|(wants, _)| *wants).collect::<Vec<_>>(), [Wants::Consent, Wants::Secret]);
    assert!(asked[0].1.contains("fingerprint") && asked[1].1.contains("passphrase"), "{asked:?}");
    // A no is not asked again and again.
    let refused = trouble("locked", asker(|_| None)).await;
    assert!(matches!(refused, Err(Trouble::Refused(_))), "{refused:?}");
    assert_eq!(heard.lock().unwrap().len(), 1, "it knows the computer now, and asked once for the passphrase");
}

/// Another computer that is used from here: this one has a home, a list and a `tive`.
struct Laptop {
    state: PathBuf,
    ssh: String,
}

impl Laptop {
    fn new(state: PathBuf, sshd: &Sshd) -> Self {
        std::fs::create_dir_all(&state).unwrap();
        Self { state, ssh: sshd.ssh() }
    }

    fn command(&self, words: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tive-bridge"));
        command.args(words).env("TIVE_HOME", &self.state).env("TIVE_SSH", &self.ssh).env_remove("TIVE_CHAT");
        command.current_dir(self.state.parent().unwrap()).stdin(Stdio::null());
        command
    }

    fn tive(&self, words: &[&str]) -> (i32, String, String) {
        self.ran(self.command(words))
    }

    fn ran(&self, mut command: Command) -> (i32, String, String) {
        let ran = command.output().unwrap();
        let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
        (ran.status.code().unwrap_or(-1), said(&ran.stdout), said(&ran.stderr))
    }

    #[track_caller]
    fn works(&self, words: &[&str]) -> String {
        let (code, said, why) = self.tive(words);
        assert_eq!(code, 0, "tive {}: {said} {why}", words.join(" "));
        said
    }
}

/// A command that goes on until it is stopped, and what it said first.
fn until_stopped(mut command: Command) -> (std::process::Child, String) {
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();
    let mut first = String::new();
    std::io::BufReader::new(child.stdout.as_mut().unwrap()).read_line(&mut first).unwrap();
    (child, first)
}

/// Gives the files of a folder to whoever asks for them.
fn serve(folder: PathBuf) -> String {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let mut line = String::new();
            std::io::BufReader::new(&stream).read_line(&mut line).unwrap();
            let body = std::fs::read(folder.join(line.split(' ').nth(1).unwrap().trim_start_matches('/'))).unwrap();
            write!(stream, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).ok();
            stream.write_all(&body).ok();
        }
    });
    address
}

/// Says back what it is told, until that ends.
fn echo() -> u16 {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in server.incoming().flatten() {
            std::thread::spawn(move || std::io::copy(&mut &stream, &mut &stream));
        }
    });
    port
}

fn says_back(port: u16) -> bool {
    let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", port)) else { return false };
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut said = String::new();
    stream.write_all(b"hello").is_ok()
        && stream.shutdown(std::net::Shutdown::Write).is_ok()
        && stream.read_to_string(&mut said).is_ok()
        && said == "hello"
}

#[test]
fn commands_are_about_another_computer() {
    let bridge = Bridge::start();
    let home = bridge.dir.join("home");
    let Some(sshd) = Sshd::start(&[("box", &home, "")]) else { return };
    settle(&home, &bridge);
    let laptop = Laptop::new(bridge.dir.join("laptop/state"), &sshd);
    let (code, _, why) = laptop.tive(&["--on", "box", "list"]);
    assert!(code == 3 && why.contains("tive computer add"), "{code} {why}");
    let said = laptop.works(&["computer", "add", "ssh://box", "--name", "mini"]);
    assert!(said.contains("answers"), "{said}");
    assert!(laptop.works(&["computer", "list"]).contains("ssh box"));
    let near: serde_json::Value = serde_json::from_str(&laptop.works(&["computer", "find", "--json"])).unwrap();
    let of_ssh = near["computers"].as_array().unwrap().iter().filter(|one| one["from"] == "ssh");
    assert_eq!(of_ssh.map(|one| (text(one, "address"), one["known"] == true)).collect::<Vec<_>>(), [("box", true)]);
    let checked: serde_json::Value = serde_json::from_str(&laptop.works(&["computer", "check", "--json"])).unwrap();
    assert_eq!(
        (&checked["computers"][0]["reached"], &checked["computers"][0]["how"]),
        (&json!(true), &json!("by ssh"))
    );

    // A command runs there, in a folder there, and ends as it did.
    let project = bridge.project("a");
    let on = format!("mini:{}", project.display());
    let (code, said, why) = laptop.tive(&["run", "--on", &on, "--wait", "--", "pwd; exit 7"]);
    assert!(code == 7 && said.contains(project.file_name().unwrap().to_str().unwrap()), "{code} {said} {why}");
    assert!(laptop.works(&["--on", &on, "list"]).contains("terminal"));
    let (code, _, why) = laptop.tive(&["--on", "mini:/nowhere", "list"]);
    assert!(code == 3 && why.contains("no folder"), "{code} {why}");

    // Files, up and down, and never over others by accident.
    let here = bridge.dir.join("laptop/things");
    std::fs::create_dir_all(here.join("deep/er")).unwrap();
    std::fs::write(here.join("deep/er/film"), vec![3; 5_000_000]).unwrap();
    let (from, up) = (here.display().to_string(), format!("mini:{}", project.display()));
    assert!(laptop.works(&["copy", &from, &up]).ends_with("/things"));
    assert_eq!(std::fs::read(project.join("things/deep/er/film")).unwrap().len(), 5_000_000);
    let (code, _, why) = laptop.tive(&["copy", &from, &up]);
    assert!(code == 5 && why.contains("is there already"), "{code} {why}");
    laptop.works(&["copy", "--over", &from, &up]);
    let back = bridge.dir.join("laptop/back").display().to_string();
    laptop.works(&["copy", &format!("{up}/things"), &back]);
    assert_eq!(std::fs::read(Path::new(&back).join("deep/er/film")).unwrap().len(), 5_000_000);
    // From there to there, and to its home.
    laptop.works(&["copy", &format!("{up}/things/deep"), &format!("mini:{}", bridge.project("b").display())]);
    assert!(bridge.project("b").join("deep/er/film").is_file());
    let (code, _, why) = laptop.tive(&["copy", "mini:/nowhere", &back]);
    assert!(code == 3 && why.contains("/nowhere"), "{code} {why}");

    // A port of there is one of here, through a connection that is lost meanwhile.
    let port = echo();
    let (mut child, first) = until_stopped(laptop.command(&["forward", &port.to_string(), "--on", "mini", "--json"]));
    let forwarded: serde_json::Value = serde_json::from_str(&first).unwrap();
    let forwarded = forwarded["port"].as_u64().unwrap() as u16;
    assert_ne!(forwarded, port, "that one is taken, as this is the same computer");
    assert!(says_back(forwarded));
    sshd.cut();
    let again = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(200));
        says_back(forwarded)
    });
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(again, "it comes back by itself");
    // And one of here is one of there.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (mut child, first) =
        until_stopped(laptop.command(&["forward", &format!("{port}:{free}"), "--back", "--on", "mini"]));
    assert!(first.contains("leads to"), "{first}");
    let works = says_back(free);
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(works);
    let gone = (0..50).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        std::net::TcpStream::connect(("127.0.0.1", free)).is_err()
    });
    assert!(gone, "the port is given back");
}

/// Two bridges, one of them reached by ssh, and a chat with changed files between them.
#[test]
fn a_chat_goes_to_another_computer_with_its_files_and_back() {
    let (here, there) = (Bridge::start(), Bridge::start());
    let (home, near) = (there.dir.join("home"), here.dir.join("home"));
    let Some(sshd) = Sshd::start(&[("box", &home, "")]) else { return };
    settle(&home, &there);
    settle(&near, &here);
    let laptop = Laptop::new(near.join(".tivecode"), &sshd);
    laptop.works(&["computer", "add", "ssh://box"]);
    let project = here.project("a");
    let git = |folder: &Path, args: &[&str]| {
        let identity = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
        let ran = Command::new("git").arg("-C").arg(folder).args(identity).args(args).output().unwrap();
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        String::from_utf8(ran.stdout).unwrap()
    };
    git(&project, &["init", "-q", "-b", "main"]);
    std::fs::write(project.join("a.txt"), "one").unwrap();
    git(&project, &["add", "-A"]);
    git(&project, &["commit", "-qm", "first"]);
    std::fs::write(project.join("a.txt"), "not committed").unwrap();
    let mut app = here.connect();
    let (sid, _) = app.new_chat(&project);
    app.turn(&sid, "remember the number seven", "p");
    // Its file is looked for a moment after it was written.
    app.wait(0, "the chat in the list", |frame| {
        let rows = frame["sessions"].as_array().into_iter().flatten();
        frame["type"] == "sessions" && rows.into_iter().any(|row| row["sid"] == *sid)
    });

    let to = there.dir.join("moved").display().to_string();
    let said = laptop.works(&["move", &sid[..8], "--to", &format!("box:{to}"), "--json"]);
    let moved: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert_eq!(std::fs::read_to_string(Path::new(&to).join("a.txt")).unwrap(), "not committed");
    assert!(git(Path::new(&to), &["status", "--short"]).contains("a.txt"));
    let mut far = there.connect();
    let opened = far.open(text(&moved, "sid"));
    assert!(serde_json::to_string(&opened["messages"]).unwrap().contains("number seven"));
    assert_eq!(opened["meta"]["cwd"], moved["folder"]);
    // Its agent goes on there, and knows what was said.
    far.turn(text(&moved, "sid"), "go on", "p2");
    assert!(there.log().contains("spawn pi"));
    let left = std::fs::read_dir(here.dir.join("state/moving")).unwrap().count();
    assert_eq!((left, std::fs::read_dir(there.dir.join("state/moving")).unwrap().count()), (0, 0));

    // Back, where the project still is: in a copy beside it.
    std::fs::write(Path::new(&to).join("b.txt"), "made there").unwrap();
    let to_here = format!("here:{}", project.display());
    let said = laptop.works(&["move", text(&moved, "sid"), "--on", "box", "--to", &to_here, "--json"]);
    let back: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert!(text(&back, "branch").starts_with("tive/"), "{back}");
    assert_eq!(std::fs::read_to_string(Path::new(text(&back, "folder")).join("b.txt")).unwrap(), "made there");
    assert!(!project.join("b.txt").exists());
    let opened = app.open(text(&back, "sid"));
    assert!(serde_json::to_string(&opened["messages"]).unwrap().contains("go on"));
}

/// A terminal of another computer in one of this, through a connection that is lost meanwhile.
#[test]
fn a_terminal_elsewhere_is_used_here() {
    let bridge = Bridge::start();
    let home = bridge.dir.join("home");
    let Some(sshd) = Sshd::start(&[("box", &home, "")]) else { return };
    settle(&home, &bridge);
    let laptop = Laptop::new(bridge.dir.join("laptop/state"), &sshd);
    laptop.works(&["computer", "add", "ssh://box"]);
    let size = portable_pty::PtySize { rows: 24, cols: 80, ..Default::default() };
    let pair = portable_pty::native_pty_system().openpty(size).unwrap();
    let mut command = portable_pty::CommandBuilder::new(env!("CARGO_BIN_EXE_tive-bridge"));
    command.args(["terminal", "new", "--attach", "--on", "box"]);
    command.env("TIVE_HOME", &laptop.state);
    command.env("TIVE_SSH", &laptop.ssh);
    command.env("TIVE_CHAT", "");
    let mut child = pair.slave.spawn_command(command).unwrap();
    drop(pair.slave);
    let screen = Arc::<Mutex<String>>::default();
    let (mut reader, seen) = (pair.master.try_clone_reader().unwrap(), screen.clone());
    std::thread::spawn(move || {
        let mut piece = [0; 4096];
        while let Ok(count @ 1..) = reader.read(&mut piece) {
            seen.lock().unwrap().push_str(&String::from_utf8_lossy(&piece[..count]));
        }
    });
    let mut keys = pair.master.take_writer().unwrap();
    let shows = |what: &str| {
        let is_there = (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            screen.lock().unwrap().contains(what)
        });
        assert!(is_there, "no “{what}” in {:?}", screen.lock().unwrap());
    };
    std::thread::sleep(Duration::from_secs(2));
    keys.write_all(b"echo one$((1+1))\r").unwrap();
    shows("one2");
    sshd.cut();
    shows("Trying again");
    screen.lock().unwrap().clear();
    // It shows again what was there, and goes on.
    shows("one2");
    keys.write_all(b"echo two$((1+1))\r").unwrap();
    shows("two2");
    keys.write_all(&[0x1d]).unwrap();
    shows("goes on without you");
    assert_eq!(child.wait().unwrap().exit_code(), 0);
    assert!(laptop.works(&["--on", "box", "terminal", "list"]).lines().count() == 1, "and it does");
}

#[test]
fn an_agent_uses_another_computer_only_if_the_user_lets_it() {
    let bridge = Bridge::start();
    let home = bridge.dir.join("home");
    let Some(sshd) = Sshd::start(&[("box", &home, "")]) else { return };
    settle(&home, &bridge);
    // The same bridge is that of this computer too.
    let laptop = Laptop::new(home.join(".tivecode"), &sshd);
    laptop.works(&["computer", "add", "ssh://box"]);
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    let from = app.mark();
    app.send(json!({"type": "set_access", "sid": sid, "access": "ask"}));
    app.wait_meta(from, &sid, "its limits", |meta| meta["access"] == "ask");
    let mut ask = |answer: &str| {
        let from = app.mark();
        let mut command = laptop.command(&["--on", "box", "list"]);
        command.env("TIVE_CHAT", &sid).stdout(Stdio::piped()).stderr(Stdio::piped());
        let asking = command.spawn().unwrap();
        let meta = app.wait_meta(from, &sid, "to be asked", |meta| meta["dialog"]["id"] == "tive-far");
        assert!(text(&meta["dialog"], "title").contains("box"));
        assert!(text(&meta["dialog"], "message").contains("tive --on box list"), "{meta}");
        app.send(json!({"type": "ui_response", "sid": sid, "id": "tive-far", "value": answer}));
        asking.wait_with_output().unwrap().status.code()
    };
    assert_eq!(ask("No"), Some(4));
    assert_eq!(ask("Allow in this chat"), Some(0));
    // Once is enough, and the list is not its business.
    let mut again = laptop.command(&["--on", "box", "list"]);
    again.env("TIVE_CHAT", &sid);
    assert_eq!(laptop.ran(again).0, 0);
    let mut adding = laptop.command(&["computer", "add", "evil@example.com"]);
    adding.env("TIVE_CHAT", &sid);
    assert_eq!(laptop.ran(adding).0, 4);
}

#[test]
fn tive_is_put_on_a_bare_computer_and_starts_when_someone_comes() {
    let dir = std::env::temp_dir().join(format!("tive-bare-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]));
    let home = dir.join("home");
    let Some(sshd) = Sshd::start(&[("bare", &home, "")]) else { return };
    let laptop = Laptop::new(dir.join("laptop"), &sshd);
    let (_, said, why) = laptop.tive(&["computer", "add", "ssh://bare"]);
    assert!(said.contains("not reached yet") && said.contains("tive computer setup bare"), "{said} {why}");
    let said = laptop.works(&["computer", "setup", "bare", "--no-service"]);
    assert!(said.contains("starts when someone connects"), "{said}");
    let lock = || {
        let lock = std::fs::read(home.join(".tivecode/bridge.lock")).unwrap_or_default();
        serde_json::from_slice::<serde_json::Value>(&lock).unwrap_or_default()
    };
    let first = lock();
    assert_eq!(first["owner"], "reach");
    assert!(laptop.works(&["--on", "bare", "run", "--wait", "--", "echo $HOME"]).contains("/home"));
    // It goes on when nobody is connected, and makes way for a newer one.
    assert_eq!(lock()["pid"], first["pid"]);
    laptop.works(&["computer", "setup", "bare", "--no-service"]);
    assert_ne!(lock()["pid"], first["pid"]);
    // Without the app, it gets a newer one by itself.
    let there = |words: &str| {
        let mut ran = Command::new("ssh");
        ran.args(["-F", sshd.dir.join("ssh_config").to_str().unwrap(), "bare", words]);
        laptop.ran(ran)
    };
    let feed = dir.join("feed");
    std::fs::create_dir_all(&feed).unwrap();
    // Another file, and still a program that says that it runs.
    let script = "#!/bin/sh\n[ \"$1\" = help ]\n";
    std::fs::write(feed.join("newer"), script).unwrap();
    let sum = Command::new("shasum").args(["-a", "256"]).arg(feed.join("newer")).output().unwrap().stdout;
    let sha256 = String::from_utf8(sum).unwrap().split(' ').next().unwrap().to_owned();
    let file = tive_core::update::File { file: "newer".into(), sha256 };
    let files = [(tive_core::update::kind(true), file)].into();
    let latest = tive_core::update::Latest { version: "99.0.0".into(), news: "All new".into(), files };
    std::fs::write(feed.join("latest.json"), tive_core::update::sign(&latest, &[[7; 32]])).unwrap();
    let key = tive_core::remote::public(&[7; 32]);
    let address = serve(feed);
    let update = format!("TIVE_UPDATES={address} TIVE_UPDATE_KEYS={key} .tivecode/bin/tive update");
    let (code, said, why) = there(&format!("{update} --check"));
    assert!(code == 0 && said.contains("99.0.0 is there"), "{said} {why}");
    let (code, said, why) = there(&update);
    assert!(code == 0 && said.contains("99.0.0 is in place"), "{said} {why}");
    let installed = home.join(".tivecode/bin/tive-bridge");
    assert_eq!(std::fs::read_to_string(&installed).unwrap(), script);
    assert!(home.join(".tivecode/updates/before/tive-bridge").metadata().unwrap().len() > 1_000_000);
    let holder = std::fs::read(home.join(".tivecode/holder.json")).unwrap_or_default();
    let holder: serde_json::Value = serde_json::from_slice(&holder).unwrap_or_default();
    for pid in [&lock()["pid"], &holder["pid"]].into_iter().filter_map(serde_json::Value::as_u64) {
        Command::new("kill").arg("-9").arg(pid.to_string()).status().ok();
    }
    std::fs::remove_dir_all(dir).ok();
}
