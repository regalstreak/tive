//! The browser of the bridge, if there is one on this computer.
#![cfg(unix)]

mod support;

use std::io::{Read as _, Write as _};
use std::path::Path;

use serde_json::{Value, json};
use support::{Bridge, text};

const HOME: &str = "<title>Home</title><meta name=viewport content='width=device-width'><h1>Hello</h1><a href='/next'>Go on</a><input placeholder=Name>\
<button onclick=\"document.querySelector('h1').innerText = 'Hi ' + document.querySelector('input').value\">Greet</button>\
<a href='/next' target=_blank>Beside</a>";

/// Serves two pages, and says at which port.
fn serve() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut asked = [0; 4096];
                let count = stream.read(&mut asked).unwrap_or(0);
                let is_next = asked[..count].starts_with(b"GET /next");
                let body = if is_next { "<title>Next</title><p>You got here</p>" } else { HOME };
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close";
                write!(stream, "{head}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).ok();
            });
        }
    });
    port
}

fn is_there() -> bool {
    let there = std::env::var("TIVE_BROWSER").is_ok()
        || ["/Applications/Google Chrome.app", "/usr/bin/google-chrome", "/usr/bin/chromium"]
            .iter()
            .any(|at| Path::new(at).exists());
    if !there {
        eprintln!("no browser here to try this with");
    }
    there
}

#[test]
fn agents_browse_without_an_app_and_apps_can_watch() {
    if !is_there() {
        return;
    }
    let bridge = Bridge::start();
    let project = bridge.project("web");
    std::fs::create_dir_all(&project).unwrap();
    let config = json!({"port": bridge.port(), "token": support::TOKEN}).to_string();
    std::fs::write(bridge.dir.join("state/config.json"), config).unwrap();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&project);
    let port = serve().to_string();
    let tive = |words: &[&str]| {
        let mut run = std::process::Command::new(env!("CARGO_BIN_EXE_tive-bridge"));
        run.arg("browser")
            .args(words)
            .current_dir(&project)
            .env("TIVE_HOME", bridge.dir.join("state"))
            .env("TIVE_CHAT", &sid);
        let ran = run.output().unwrap();
        let said = [ran.stdout, ran.stderr].map(|said| String::from_utf8_lossy(&said).into_owned());
        (ran.status.success(), said.join(""))
    };
    let (_, said) = tive(&["open", &port]);
    assert!(said.contains("tab 1") && said.contains("Home"), "{said}");
    let (_, page) = tive(&["read"]);
    assert!(page.contains("Hello") && page.contains("text Name") && page.contains("button Greet"), "{page}");
    let number = |page: &str, name: &str| {
        let line =
            page.lines().find(|line| line.starts_with('[') && line.contains(name)).unwrap_or_else(|| panic!("{page}"));
        line[1..].split(']').next().unwrap().to_owned()
    };
    tive(&["type", &number(&page, "text Name"), "Neil"]);
    tive(&["click", &number(&page, "button Greet")]);
    assert!(tive(&["read"]).1.contains("Hi Neil"));
    assert_eq!(tive(&["eval", "1 + 1"]).1.trim(), "2");
    let (ok, said) = tive(&["open", "file:///etc/hosts"]);
    assert!(!ok, "only the web: {said}");

    // It has a card, and whoever looks gets pictures as fast as they take them.
    let from = app.mark();
    app.send(json!({"type": "pages"}));
    let listed = |f: &Value| f["type"] == "pages" && f["pages"][0]["title"] == "Home";
    let page = app.wait(from, "the page", listed)["pages"][0].clone();
    assert_eq!((text(&page, "by"), text(&page, "folder")), (&*sid, project.to_str().unwrap()));
    let id = text(&page, "id").to_owned();
    app.send(json!({"type": "page_view", "page": id, "width": 600, "height": 400, "scale": 1}));
    let picture = app.wait_type(from, "page_picture");
    assert!(text(&picture, "data").len() > 1000 && picture["width"].as_f64() == Some(600.));
    app.send(json!({"type": "page_got", "page": id}));

    // A hand does what an agent does.
    let place = "JSON.stringify((({x, y, width, height}) => [x + width / 2, y + height / 2])(document.links[0].getBoundingClientRect()))";
    let (_, said) = tive(&["eval", place]);
    let at: Vec<f64> = serde_json::from_str(said.trim()).unwrap_or_else(|_| panic!("{said}"));
    for way in ["down", "up"] {
        app.send(json!({"type": "page_input", "page": id, "do": way, "x": at[0], "y": at[1]}));
    }
    app.wait(from, "the next page", |f| {
        f["type"] == "pages" && f["pages"][0]["title"] == "Next" && f["pages"][0]["back"] == true
    });
    let from = app.mark();
    app.send(json!({"type": "page_go", "page": id, "to": "back"}));
    app.wait(from, "back again", listed);

    // What went wrong in the page is told, and what it loaded.
    let wrong = "console.warn('low', {a: 1}); fetch('/missing').then(() => { setTimeout(() => { throw new Error('broken') }) }); 1";
    tive(&["eval", wrong]);
    std::thread::sleep(std::time::Duration::from_millis(500));
    let (_, said) = tive(&["console"]);
    assert!(said.contains("warn  low {\"a\":1}") && said.contains("broken"), "{said}");
    let (_, said) = tive(&["network"]);
    assert!(said.contains("200") && said.contains("/missing") && said.contains("(fetch)"), "{said}");
    assert!(!tive(&["network", "--errors"]).1.contains("/missing"));
    // At the size of a phone.
    let (ok, said) = tive(&["size", "phone"]);
    assert!(ok, "{said}");
    assert_eq!(tive(&["eval", "innerWidth + ' ' + innerHeight"]).1.trim(), "390 844");
    assert!(tive(&["size", "computer"]).0 && !tive(&["size", "huge"]).0);

    // What the page asks is asked of whoever looks and can answer; else it is a no.
    let asks = "setTimeout(() => { document.title = 'said ' + confirm('Sure?') }); 1";
    let said = |wanted: &str| {
        let heard = (0..40).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            tive(&["eval", "document.title"]).1.trim() == wanted
        });
        assert!(heard, "{wanted}");
    };
    let from = app.mark();
    tive(&["eval", asks]);
    said("said false");
    app.send(json!({"type": "page_view", "page": id, "width": 600, "height": 400, "answers": true}));
    app.wait_type(from, "page_picture");
    let from = app.mark();
    tive(&["eval", asks]);
    assert_eq!(app.wait_type(from, "page_asks")["text"], "Sure?");
    app.send(json!({"type": "page_answer", "page": id, "yes": true}));
    said("said true");

    // Someone points at the button.
    tive(&["eval", "document.querySelector('input').value = 'Zed'"]);
    let point = |app: &mut support::Client, what: &str| {
        let from = app.mark();
        app.send(json!({"type": "page_point", "page": id, "do": what, "ask": 1}));
        text(&app.wait_type(from, "page_pointed"), "said").to_owned()
    };
    assert_eq!((point(&mut app, "pick"), point(&mut app, "picked")), (String::new(), String::new()));
    let place = place.replace("document.links[0]", "document.querySelector('button')");
    let at: Vec<f64> = serde_json::from_str(tive(&["eval", &place]).1.trim()).unwrap();
    for way in ["move", "down", "up"] {
        app.send(json!({"type": "page_input", "page": id, "do": way, "x": at[0], "y": at[1]}));
    }
    std::thread::sleep(std::time::Duration::from_millis(400));
    let thing: Value = serde_json::from_str(&point(&mut app, "picked")).unwrap();
    assert_eq!((text(&thing, "way"), text(&thing, "text")), ("button", "Greet"), "{thing}");
    assert!(text(&thing, "html").contains("onclick") && !tive(&["read"]).1.contains("Hi Zed"), "it was not pressed");
    assert_eq!(point(&mut app, "picked"), "{}", "it is over");
    let from = app.mark();
    app.send(json!({"type": "page_point", "page": id, "do": "evil()", "id": 8}));
    app.wait(from, "a refusal", |f| f["type"] == "error" && f["id"] == 8);

    // One that a page opens stands beside it.
    let (_, page) = tive(&["read"]);
    tive(&["click", &number(&page, "link Beside")]);
    app.wait(from, "two pages", |f| f["type"] == "pages" && f["pages"].as_array().unwrap().len() == 2);

    // The project gets sign-ins of its own, and its old pages go, as they had those of all.
    tive(&["eval", "document.cookie = 'who=shared;max-age=999'"]);
    let from = app.mark();
    app.send(json!({"type": "page_profile", "sid": sid, "own": true}));
    app.wait(from, "no pages", |f| f["type"] == "pages" && f["pages"] == json!([]));
    tive(&["open", &port]);
    assert_eq!(tive(&["eval", "'[' + document.cookie + ']'"]).1.trim(), "[]");
    let from = app.mark();
    app.send(json!({"type": "page_profile", "sid": sid, "own": false}));
    app.wait(from, "no pages", |f| f["type"] == "pages" && f["pages"] == json!([]));
    let (_, said) = tive(&["open", &port]);
    assert!(said.contains("tab 1"), "{said}");
    assert!(tive(&["eval", "document.cookie"]).1.contains("who=shared"));

    // The user has the last word.
    app.send(json!({"type": "browser_host", "on": false, "allowed": false}));
    std::thread::sleep(std::time::Duration::from_millis(300));
    let (ok, said) = tive(&["read"]);
    assert!(!ok && said.contains("settings"), "{said}");
}
