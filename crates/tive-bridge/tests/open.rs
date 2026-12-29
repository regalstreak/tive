//! What agents open lands in Tive: pages of the project by an address of their own, and
//! `open` in chats and in commands.

mod support;

use std::io::{Read as _, Write as _};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::json;
use support::{Bridge, text};

fn configured() -> Bridge {
    let bridge = Bridge::start();
    let config = json!({"port": bridge.port(), "token": support::TOKEN}).to_string();
    std::fs::write(bridge.dir.join("state/config.json"), config).unwrap();
    bridge
}

/// What a server on this computer answers.
fn get(port: &str, path: &str, more: &str) -> String {
    let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
    let host = if more.contains("Host:") { String::new() } else { format!("Host: localhost:{port}\r\n") };
    write!(stream, "GET {path} HTTP/1.1\r\n{host}{more}\r\n").unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).ok();
    String::from_utf8_lossy(&answer).into_owned()
}

#[test]
fn pages_of_a_project_are_given_to_its_browser_only() {
    let mut bridge = configured();
    let project = bridge.project("site");
    std::fs::create_dir_all(project.join("docs")).unwrap();
    std::fs::create_dir_all(project.join(".work")).unwrap();
    for (name, body) in [
        ("docs/a page.html", "<title>Docs</title>"),
        ("docs/index.html", "index"),
        ("look.css", "body{}"),
        (".env", "KEY=secret"),
        (".work/map.html", "the map"),
    ] {
        std::fs::write(project.join(name), body).unwrap();
    }
    let outside = bridge.dir.join("private.html");
    std::fs::write(&outside, "private").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, project.join("leads-out.html")).unwrap();

    let mut app = bridge.connect();
    let mut ask = |path: &Path| {
        let from = app.mark();
        app.send(json!({"type": "page_file", "id": 5, "cwd": project, "path": path}));
        app.wait(from, "the address", |f| f["id"] == 5)
    };
    let address = text(&ask(&project.join("docs/a page.html")), "address").to_owned();
    assert!(text(&ask(&outside), "message").contains("not in the project"));

    let (port, path) = address.strip_prefix("http://localhost:").unwrap().split_once('/').unwrap();
    let (path, secret) = (format!("/{}", path.split('?').next().unwrap()), path.split("tive=").nth(1).unwrap());
    assert!(get(port, &path, "").starts_with("HTTP/1.1 403"), "without the secret");
    assert!(get(port, &format!("{path}?tive=wrong"), "").starts_with("HTTP/1.1 403"));
    let first = get(port, &format!("{path}?tive={secret}"), "");
    assert!(first.starts_with("HTTP/1.1 302") && first.contains(&format!("location: {path}\r\n")), "{first}");
    assert!(first.contains("HttpOnly; SameSite=Strict"), "{first}");

    let cookie = format!("Cookie: a=b; tive-{port}={secret}\r\n");
    let of = |path: &str| get(port, path, &cookie);
    assert!(of(&path).ends_with("<title>Docs</title>"));
    assert!(of("/look.css").contains("content-type: text/css"));
    assert!(of("/docs").contains("location: /docs/index.html"));
    assert!(get(port, "/look.css", &format!("{cookie}Range: bytes=0-3\r\n")).ends_with("\r\n\r\nbody"));
    for closed in
        ["/.env", "/%2eenv", "/docs/../.env", "/docs/%2e%2e/%2e%2e/private.html", "/leads-out.html", "/.work/map.html"]
    {
        let said = of(closed);
        assert!(said.starts_with("HTTP/1.1 404"), "{closed}: {said}");
    }
    let foreign = get(port, "/look.css", &format!("{cookie}Host: evil.example:{port}\r\n"));
    assert!(foreign.starts_with("HTTP/1.1 403"), "{foreign}");

    // What was opened from a hidden folder is there, and nothing else that is hidden.
    let map = text(&ask(&project.join(".work/map.html")), "address").to_owned();
    assert!(map.contains("/.work/map.html"), "{map}");
    assert!(of("/.work/map.html").ends_with("the map") && of("/.env").starts_with("HTTP/1.1 404"));

    // A tab still loads after the bridge was started again.
    drop(app);
    bridge.restart();
    let wait = Instant::now();
    while std::net::TcpStream::connect(format!("127.0.0.1:{port}")).is_err() {
        assert!(wait.elapsed() < Duration::from_secs(10), "it is not served again");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(get(port, &path, &cookie).ends_with("<title>Docs</title>"));
}

#[test]
fn a_wrong_command_fails_and_says_what_was_meant() {
    let bridge = configured();
    // By the name it is called by: as `tive-bridge` and without words it is a bridge, and stays.
    let program = bridge.dir.join(format!("tive{}", std::env::consts::EXE_SUFFIX));
    let built = env!("CARGO_BIN_EXE_tive-bridge");
    std::fs::hard_link(built, &program).or_else(|_| std::fs::copy(built, &program).map(|_| ())).unwrap();
    let tive = |words: &[&str]| {
        let ran = Command::new(&program).args(words).env("TIVE_HOME", bridge.dir.join("state")).output().unwrap();
        let said = [ran.stdout, ran.stderr].map(|said| String::from_utf8_lossy(&said).into_owned());
        (ran.status.success(), said.join(""))
    };
    let (ok, said) = tive(&["frobnicate"]);
    assert!(!ok && said.contains("There is: run, agent"), "{said}");
    let (ok, said) = tive(&["browser", "opne", "x"]);
    assert!(!ok && said.contains("did you mean `tive browser open`?"), "{said}");
    let (ok, said) = tive(&["show"]);
    assert!(!ok && said.contains("tive show report.pdf"), "{said}");
    for words in [&["browser", "help"][..], &["help", "browser"], &["browser", "--help"]] {
        let (ok, said) = tive(words);
        assert!(ok && said.contains("tive browser open") && !said.contains("tive agent"), "{said}");
    }
    assert!(tive(&["help"]).0 && !tive(&[]).1.is_empty());
}

/// `open` as an agent types it, and in a command of its own terminal, whose shell puts the
/// folders of the system first.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn open_leads_into_tive() {
    let name = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let bridge = configured();
    let project = bridge.project("opens");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("notes.txt"), "hello").unwrap();
    std::fs::write(project.join("page.html"), "<title>Page</title>").unwrap();
    let mut app = bridge.connect();
    // As an app that has a browser of its own.
    app.send(json!({"type": "browser_host", "on": true, "allowed": true}));
    let (sid, _) = app.new_chat(&project);
    let program = bridge.dir.join("state/bin").join(name);
    assert!(program.exists(), "{}", program.display());
    let run = |word: &str| {
        Command::new(&program)
            .arg(word)
            .current_dir(&project)
            .env("TIVE_HOME", bridge.dir.join("state"))
            .env("TIVE_CHAT", &sid)
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    };
    let answers = |app: &mut support::Client, from: usize| {
        let ask = app.wait(from, "what is to be opened", |f| f["type"] == "browser_ask");
        let answer = json!({"address": ask["address"], "tab": 0});
        app.send(json!({"type": "browser_answer", "from": ask["from"], "id": ask["id"], "answer": answer}));
        text(&ask, "address").to_owned()
    };

    let from = app.mark();
    let ran = run("https://example.com/a?b=1");
    assert_eq!(answers(&mut app, from), "https://example.com/a?b=1");
    let ran = ran.wait_with_output().unwrap();
    assert!(ran.status.success() && String::from_utf8_lossy(&ran.stderr).contains("Opened in Tive"));

    // While the user is at the phone, it opens there as well; where the agent merely looks, it does not.
    let mut phone = bridge.connect();
    phone.send(json!({"type": "introduce", "device": "p", "name": "Pixel", "kind": "phone", "can": ["do:open"]}));
    phone.send(json!({"type": "used", "phone": true}));
    phone.listen(Duration::from_millis(200));
    let from = app.mark();
    let ran = run("http://localhost:1234/z");
    assert_eq!(answers(&mut app, from), "http://localhost:1234/z");
    assert!(ran.wait_with_output().unwrap().status.success());
    let asked = phone.wait(0, "what to show", |f| f["type"] == "device_asked");
    assert_eq!((&asked["address"], text(&asked, "sid")), (&json!("http://localhost:1234/z"), &*sid));
    let (from, seen) = (app.mark(), phone.mark());
    app.send(json!({"type": "browser", "id": 8, "sid": sid, "action": "open", "address": "http://localhost:1234/w"}));
    answers(&mut app, from);
    app.send(json!({"type": "used"}));
    app.listen(Duration::from_millis(200));
    let from = app.mark();
    let ran = run("http://localhost:1234/v");
    answers(&mut app, from);
    assert!(ran.wait_with_output().unwrap().status.success());
    phone.listen(Duration::from_millis(300));
    assert_eq!(phone.count(seen, |f| f["type"] == "device_asked"), 0);

    let from = app.mark();
    let ran = run("page.html");
    let address = answers(&mut app, from);
    assert!(address.starts_with("http://localhost:") && address.contains("/page.html?tive="), "{address}");
    assert!(ran.wait_with_output().unwrap().status.success());

    let from = app.mark();
    let ran = run("notes.txt");
    let shown = app.wait(from, "the file", |f| f["type"] == "file_opened" && f["show"] == true);
    assert!(text(&shown, "path").ends_with("notes.txt"), "{shown}");
    assert!(ran.wait_with_output().unwrap().status.success());

    // In a command, by its name alone and by what `BROWSER` says.
    for (command, wanted) in [
        (format!("{name} http://localhost:1234/x"), "http://localhost:1234/x"),
        ("\"$BROWSER\" http://localhost:1234/y".to_owned(), "http://localhost:1234/y"),
    ] {
        let from = app.mark();
        app.send(json!({"type": "terminal_new", "id": 9, "cwd": project, "run": command}));
        assert_eq!(answers(&mut app, from), wanted, "{command}");
    }

    // In a shell of the user only once they want that.
    app.send(json!({"type": "settings_set", "terminals": {"program": "/bin/sh", "opens": true}}));
    let from = app.mark();
    app.send(json!({"type": "terminal_new", "id": 10, "cwd": project}));
    let made = app.wait(from, "the terminal", |f| f["id"] == 10);
    let typed = json!({"type": "terminal_type", "terminal": made["terminal"], "text": "\"$BROWSER\" http://localhost:1234/u\r"});
    app.send(typed);
    assert_eq!(answers(&mut app, from), "http://localhost:1234/u");
}
