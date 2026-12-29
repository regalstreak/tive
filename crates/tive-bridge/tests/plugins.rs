//! Plugins against a real bridge: ours, and some written with the kits as anyone would.

mod support;

use std::path::Path;

use serde_json::{Value, json};
use support::{Bridge, Client, text};
use tive_proto::patch;

/// What a view shows, as an app keeps it.
struct Seen {
    view: String,
    tree: Value,
    seq: u64,
    /// How far the frames were read.
    at: usize,
}

impl Seen {
    fn look(app: &mut Client, view: &str) -> Self {
        let at = app.mark();
        app.send(json!({"type": "view_look", "view": view, "wide": true}));
        Self { view: view.to_owned(), tree: Value::Null, seq: 0, at }
    }

    /// Applies what comes until it shows what is wanted.
    fn until(&mut self, app: &mut Client, what: &str, fits: impl Fn(&Value) -> bool) {
        while !fits(&self.tree) {
            let (view, at) = (self.view.clone(), self.at);
            let is_ours = |frame: &Value| {
                matches!(text(frame, "type"), "view_shown" | "view_changed") && text(frame, "view") == view
            };
            let frame = app.wait(at, what, is_ours);
            self.at = app.position(at, is_ours) + 1;
            let seq = frame["seq"].as_u64().unwrap();
            if frame["type"] == "view_shown" {
                self.tree = frame["tree"].clone();
            } else {
                assert_eq!(seq, self.seq + 1, "nothing is left out");
                assert!(patch::apply(&mut self.tree, frame["changes"].as_array().unwrap()), "{frame}");
            }
            self.seq = seq;
        }
    }

    /// A part by its type, wherever it is.
    fn part(&self, kind: &str) -> &Value {
        find(&self.tree, &|part| part["type"] == kind).unwrap_or_else(|| panic!("no {kind} in {}", self.tree))
    }

    fn act(&self, app: &mut Client, action: &Value, value: Value) {
        assert!(!action.is_null(), "{}", self.tree);
        app.send(json!({"type": "view_event", "view": self.view, "action": action, "value": value}));
    }
}

fn find<'a>(value: &'a Value, fits: &dyn Fn(&Value) -> bool) -> Option<&'a Value> {
    if fits(value) {
        return Some(value);
    }
    match value {
        Value::Array(list) => list.iter().find_map(|one| find(one, fits)),
        Value::Object(map) => map.values().find_map(|one| find(one, fits)),
        _ => None,
    }
}

fn says(tree: &Value, words: &str) -> bool {
    tree.to_string().contains(words)
}

fn has(program: &str) -> bool {
    std::process::Command::new(program).arg("--version").output().is_ok_and(|ran| ran.status.success())
}

#[test]
fn files_and_the_viewer_are_plugins_like_any() {
    let bridge = Bridge::start();
    let folder = bridge.project("a");
    std::fs::write(folder.join("notes.txt"), "hello").unwrap();
    let rows: String = (0..5000).map(|ix| format!("{ix},city {ix},{}\n", (ix * 37) % 1000)).collect();
    std::fs::write(folder.join("cities.csv"), format!("id,name,people\n{rows}")).unwrap();
    let mut app = bridge.connect();
    let sid = app.new_chat(&folder).0;

    let from = app.mark();
    app.send(json!({"type": "view_open", "id": 1, "sid": sid, "plugin": "files"}));
    let view = text(&app.wait_type(from, "view_opened"), "view").to_owned();
    let mut files = Seen::look(&mut app, &view);
    files.until(&mut app, "the files", |tree| says(tree, "cities.csv") && says(tree, "notes.txt"));

    // Files does not know who shows a table. The bridge does.
    let from = app.mark();
    files.act(&mut app, &files.part("list")["do"], "cities.csv".into());
    let opened = app.wait_type(from, "file_opened");
    assert_eq!((text(&opened, "with"), &opened["from"]), ("viewer", &json!(view)));
    let mut table = Seen::look(&mut app, text(&opened, "view"));
    table.until(&mut app, "the table", |tree| says(tree, "5,000 rows"));
    let part = table.part("table").clone();
    assert_eq!((&part["count"], &part["columns"][2]["title"]), (&json!(5000), &json!("people")));
    let ask = |app: &mut Client, part: &Value, from: usize| {
        let mark = app.mark();
        app.send(json!({"type": "view_rows", "view": opened["view"], "list": part["id"], "from": from, "count": 2, "version": part["version"]}));
        app.wait_type(mark, "view_rows")["rows"].clone()
    };
    assert_eq!(ask(&mut app, &part, 4999), json!([{"id": 4999, "cells": ["4999", "city 4999", "963"]}]));
    table.act(&mut app, &part["sort"], "2".into());
    table.until(&mut app, "it sorted", |tree| says(tree, "\"sorted\":\"up\""));
    assert_eq!(ask(&mut app, table.part("table"), 0)[0]["cells"][2], "0");

    // An agent asks what is looked at, without a picture of it.
    let from = app.mark();
    app.send(json!({"type": "plugin_call", "id": 5, "sid": sid, "plugin": "viewer", "method": "rows", "params": {"count": 1}}));
    let answer = app.wait_type(from, "plugin_answer")["result"].clone();
    assert_eq!((&answer["columns"], &answer["count"]), (&json!(["id", "name", "people"]), &json!(5000)));
    app.send(json!({"type": "plugin_call", "id": 6, "sid": sid, "plugin": "files", "method": "selected"}));
    let chosen = app.wait(from, "what is chosen", |frame| frame["id"] == 6)["result"]["selected"].clone();
    assert_eq!(chosen["name"], "cities.csv");
    // Which can go wrong, and says how.
    app.send(json!({"type": "plugin_call", "id": 7, "sid": sid, "plugin": "files", "method": "explode"}));
    let why = app.wait(from, "an error", |frame| frame["id"] == 7);
    assert!(text(&why, "message").contains("it has: selected, list, go"), "{why}");

    // What the app shows itself stays with it, unless someone wants otherwise.
    let from = app.mark();
    app.send(json!({"type": "open_file", "id": 8, "sid": sid, "path": "notes.txt"}));
    let shown = app.wait(from, "the file", |frame| frame["id"] == 8);
    assert_eq!((text(&shown, "with"), &shown["view"]), ("tive", &Value::Null));
    app.send(json!({"type": "opener_set", "ext": ".CSV", "plugin": "tive"}));
    app.wait(from, "the choice", |frame| frame["type"] == "plugins" && frame["openers"]["csv"].is_null());
    app.send(json!({"type": "open_file", "id": 9, "sid": sid, "path": "cities.csv"}));
    assert_eq!(text(&app.wait(from, "the file", |frame| frame["id"] == 9), "with"), "tive");

    // The user is told what there is, and may want a web page or a program of the computer.
    let mut open = |id: u64, more: Value| {
        let from = app.mark();
        let mut asked = json!({"type": "open_file", "id": id, "sid": sid, "path": "cities.csv"});
        more.as_object().unwrap().iter().for_each(|(key, value)| asked[key] = value.clone());
        app.send(asked);
        app.wait(from, "the file", |frame| frame["id"] == id)
    };
    let choices = open(10, json!({"with": "choose"}));
    assert_eq!((text(&choices, "with"), &choices["choices"][0]["id"]), ("choose", &json!("viewer")));
    assert_eq!(text(&open(11, json!({"with": "system"})), "with"), "system");
    // But nobody starts one for the user.
    assert_eq!(text(&open(12, json!({"with": "system", "show": true})), "with"), "tive");
    let from = app.mark();
    app.send(json!({"type": "opener_set", "id": 13, "ext": "command", "plugin": "system"}));
    assert_eq!(app.wait(from, "a no", |frame| frame["id"] == 13)["type"], "error");
    app.send(json!({"type": "opener_set", "ext": "csv", "plugin": "system"}));
    app.wait(from, "the choice", |frame| frame["type"] == "plugins" && frame["openers"]["csv"] == "system");
}

const COUNTER: &str = r#"import { serve, ui } from "tive";
serve({
  render(view) {
    console.log("drawn");
    return ui.column(
      ui.text(`WORDS ${view.kept ?? 0}`),
      ui.button("More", () => view.keep((view.kept ?? 0) + 1)),
      ui.button("Break", () => { throw new Error("broken on purpose"); }),
      ui.list({ count: 1000, rows: ({ from, count }) => Array.from({ length: count }, (_, ix) => ({ id: from + ix, title: `Row ${from + ix}` })) }),
      { type: "lst" },
    );
  },
  methods: { add: ({ by }, { view }) => { view.keep((view.kept ?? 0) + by); return { now: view.kept }; } },
});
"#;

#[test]
fn a_plugin_is_written_allowed_used_and_changed_while_it_shows() {
    if !has("node") {
        return eprintln!("no Node here");
    }
    let mut bridge = Bridge::start();
    let folder = bridge.project("a");
    let mut app = bridge.connect();
    let sid = app.new_chat(&folder).0;
    let from = app.mark();
    app.send(json!({"type": "plugin_new", "id": 1, "sid": sid, "name": "My counter"}));
    let place = app.wait_type(from, "plugin_made");
    let place = Path::new(text(&place, "folder"));
    assert!(place.ends_with("plugins/my-counter"), "{place:?}");
    std::fs::write(place.join("main.ts"), COUNTER.replace("WORDS", "Pressed")).unwrap();
    let manifest =
        json!({"name": "My counter", "run": "main.ts", "methods": [{"name": "add", "params": {"by": "how many"}}]});
    std::fs::write(place.join("plugin.json"), manifest.to_string()).unwrap();

    // It is there, but nothing of it runs before the user agrees.
    let stands = |app: &mut Client, from: usize, state: &str| {
        app.wait(from, state, |frame| {
            let plugins = frame["plugins"].as_array().into_iter().flatten();
            frame["type"] == "plugins"
                && plugins.into_iter().any(|one| one["id"] == "my-counter" && one["state"] == state)
        })
    };
    stands(&mut app, from, "new");
    app.send(json!({"type": "view_open", "id": 2, "sid": sid, "plugin": "my-counter"}));
    let opened = app.wait(from, "the view", |frame| frame["id"] == 2);
    assert!(text(&opened, "waits").contains("user has not allowed it yet"), "{opened}");
    let view = text(&opened, "view").to_owned();
    app.send(json!({"type": "view_text", "id": 20, "sid": sid, "view": view}));
    let looked = app.wait(from, "what it shows", |frame| frame["id"] == 20);
    assert!(text(&looked, "text").contains("user has not allowed it yet"), "{looked}");
    let mut seen = Seen::look(&mut app, &view);
    app.send(json!({"type": "plugin_call", "id": 3, "sid": sid, "plugin": "My Counter", "method": "add", "params": {"by": 1}}));
    let why = app.wait(from, "a refusal", |frame| frame["id"] == 3);
    assert!(text(&why, "message").contains("not allowed"), "{why}");
    app.send(json!({"type": "plugin_set", "sid": sid, "plugin": "my-counter", "allowed": true}));
    seen.until(&mut app, "it to show", |tree| says(tree, "Pressed 0"));

    let button = |seen: &Seen, label: &str| find(&seen.tree, &|part| part["label"] == label).unwrap()["do"].clone();
    seen.act(&mut app, &button(&seen, "More"), Value::Null);
    seen.until(&mut app, "it to count", |tree| says(tree, "Pressed 1"));
    app.send(json!({"type": "plugin_call", "id": 4, "sid": sid, "plugin": "my-counter", "method": "add", "params": {"by": 5}}));
    assert_eq!(app.wait(from, "the answer", |frame| frame["id"] == 4)["result"], json!({"now": 6}));
    seen.until(&mut app, "that it was called", |tree| says(tree, "Pressed 6"));
    let mark = app.mark();
    let list = seen.part("list").clone();
    app.send(json!({"type": "view_rows", "view": view, "list": list["id"], "from": 990, "count": 2}));
    assert_eq!(app.wait_type(mark, "view_rows")["rows"][1]["title"], "Row 991");

    // An error is told to who caused it, and is in the log with what is wrong with the parts.
    seen.act(&mut app, &button(&seen, "Break"), Value::Null);
    let said = app.wait_type(mark, "view_says");
    assert_eq!((text(&said, "do"), text(&said, "text")), ("toast", "broken on purpose"));
    app.send(json!({"type": "plugin_log", "id": 5, "sid": sid, "plugin": "my-counter"}));
    let log = app.wait(mark, "the log", |frame| frame["id"] == 5);
    for words in ["drawn", "did you mean “list”", "main.ts"] {
        assert!(text(&log, "text").contains(words), "{log}");
    }

    // Saved in an editor: what is on screen changes, and goes on where it was.
    std::fs::write(place.join("main.ts"), COUNTER.replace("WORDS", "Counted")).unwrap();
    seen.until(&mut app, "the change", |tree| says(tree, "Counted 6"));

    // Something is wrong with it: said where one looks, and gone once it is right again.
    let mark = app.mark();
    std::fs::write(place.join("main.ts"), "import { serve } from \"tive\";\nserve(;\n").unwrap();
    let failed = |frame: &Value| {
        let views = frame["views"].as_array().into_iter().flatten();
        frame["type"] == "views" && views.into_iter().any(|view| text(view, "problem").contains("main.ts"))
    };
    let said = app.wait(mark, "the problem", failed);
    println!("{}", text(&said["views"][0], "problem"));
    std::fs::write(place.join("main.ts"), COUNTER.replace("WORDS", "Again")).unwrap();
    seen.until(&mut app, "it to be right again", |tree| says(tree, "Again 6"));

    // The bridge goes, and comes back.
    std::thread::sleep(std::time::Duration::from_millis(900));
    bridge.restart();
    let mut app = bridge.connect();
    let views = app.wait_type(0, "views");
    assert_eq!((&views["views"][0]["id"], &views["views"][0]["title"]), (&json!(view), &json!("My counter")));
    let mut seen = Seen::look(&mut app, &view);
    seen.until(&mut app, "all of it", |tree| says(tree, "Again 6"));
    let mark = app.mark();
    app.send(json!({"type": "view_close", "view": view}));
    app.wait(mark, "it closed", |frame| frame["type"] == "views" && frame["views"] == json!([]));

    // It was closed by mistake: it is back, with what it had counted.
    let mark = app.mark();
    app.send(json!({"type": "view_reopen", "view": view}));
    app.wait(mark, "it to be back", |frame| frame["type"] == "views" && frame["views"][0]["id"] == view);
    let mut seen = Seen::look(&mut app, &view);
    seen.until(&mut app, "all of it once more", |tree| says(tree, "Again 6"));
}

#[test]
fn those_of_a_project_wait_for_its_trust_and_python_is_as_good() {
    if !has("python3") {
        return eprintln!("no Python here");
    }
    let bridge = Bridge::start_with(vec![("TIVE_TRUSTED".into(), String::new())]);
    let folder = bridge.project("b");
    let place = folder.join(".tive/plugins/hello");
    std::fs::create_dir_all(&place).unwrap();
    std::fs::write(
        place.join("plugin.json"),
        r#"{"name": "Hello", "run": "main.py", "methods": [{"name": "greet", "reads": true}]}"#,
    )
    .unwrap();
    let code = "from tive import serve, ui\n\
        def press(value, view):\n    view.state['said'] = view.call('files', 'list')['entries'][0]['name']\n\
        serve(render=lambda view: ui.column(ui.title('Hello'), view.state.get('said'), ui.button('Ask', press)),\n\
        \x20     methods={'greet': lambda params: 'Hi ' + params['name']})\n";
    std::fs::write(place.join("main.py"), code).unwrap();
    std::fs::write(folder.join("a.txt"), "").unwrap();
    let mut app = bridge.connect();
    let sid = app.new_chat(&folder).0;
    app.send(json!({"type": "plugins", "id": 1, "sid": sid}));
    let all = app.wait(0, "all of them", |frame| frame["id"] == 1);
    let found = |frame: &Value| frame["plugins"].as_array().unwrap().iter().find(|one| one["name"] == "Hello").cloned();
    // Whether the test's folders are trusted is not up to it.
    if let Some(hello) = found(&all) {
        assert_eq!((text(&hello, "place"), text(&hello, "state")), ("project", "new"));
        let mark = app.mark();
        app.send(json!({"type": "plugin_set", "id": 2, "sid": sid, "plugin": "hello", "allowed": true}));
        app.wait(mark, "it allowed", |frame| frame["id"] == 2);
        app.send(json!({"type": "plugin_call", "id": 3, "sid": sid, "plugin": "hello", "method": "greet", "params": {"name": "Ada"}}));
        assert_eq!(app.wait(mark, "a greeting", |frame| frame["id"] == 3)["result"], "Hi Ada");
        app.send(json!({"type": "view_open", "id": 4, "sid": sid, "plugin": "hello"}));
        let view = text(&app.wait(mark, "the view", |frame| frame["id"] == 4), "view").to_owned();
        let mut seen = Seen::look(&mut app, &view);
        seen.until(&mut app, "it", |tree| says(tree, "Hello"));
        // It asks another plugin and waits for the answer, in the middle of what a button does.
        seen.act(&mut app, &seen.part("button")["do"], Value::Null);
        seen.until(&mut app, "what the other said", |tree| says(tree, "a.txt"));
    }
}

#[cfg(unix)]
#[test]
fn a_program_in_a_terminal_is_a_block() {
    let bridge = Bridge::start();
    let folder = bridge.project("a");
    std::fs::write(folder.join("it's $(touch bad).note"), "hello from a file\n").unwrap();
    let mut app = bridge.connect();
    let sid = app.new_chat(&folder).0;
    let mut number = 100;
    let mut ask = |app: &mut Client, mut command: Value| {
        number += 1;
        (command["id"], command["sid"]) = (number.into(), sid.clone().into());
        app.send(command);
        app.wait(0, "an answer", |frame| frame["id"] == number)
    };
    let made =
        ask(&mut app, json!({"type": "plugin_new", "name": "My Notes", "terminal": "cat {file} -", "icon": "code"}));
    let place = std::path::PathBuf::from(text(&made, "folder"));
    let open = json!({"type": "view_open", "plugin": "my-notes"});
    let refused = ask(&mut app, open.clone());
    assert!(text(&refused, "message").contains("not allowed"), "it does not run before the user agreed: {refused}");
    let all = ask(&mut app, json!({"type": "plugin_set", "plugin": "my-notes", "allowed": true}));
    let it = all["plugins"].as_array().unwrap().iter().find(|one| one["id"] == "my-notes").unwrap().clone();
    assert!(it["state"] == "on" && text(&it, "asks").contains("“cat {file} -”"), "{it}");

    let first = ask(&mut app, open.clone());
    assert_eq!(ask(&mut app, open.clone())["terminal"], first["terminal"], "one is enough");
    let shells = app.wait(0, "its icon", |frame| {
        let all = frame["terminals"].as_array().map(Vec::as_slice).unwrap_or_default();
        frame["type"] == "terminals" && all.iter().any(|one| one["job"]["kind"]["icon"] == "code")
    });
    assert_eq!(shells["terminals"][0]["name"], "My Notes");

    // It shows files, whatever they are called.
    let manifest = r#"{"name": "My Notes", "icon": "code", "terminal": "cat {file} -", "opens": ["note"]}"#;
    std::fs::write(place.join("plugin.json"), manifest).unwrap();
    let shown = ask(&mut app, json!({"type": "open_file", "path": "it's $(touch bad).note"}));
    let terminal = text(&shown, "terminal").to_owned();
    assert!(!terminal.is_empty() && first["terminal"] != shown["terminal"], "{shown}");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let said = ask(&mut app, json!({"type": "terminal_text", "terminal": terminal, "lines": 0}));
        if text(&said, "text").contains("hello from a file") {
            break;
        }
        assert!(std::time::Instant::now() < end, "{said}");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(!folder.join("bad").exists());

    // Whoever leaves it is done with the block as well.
    let mark = app.mark();
    app.send(json!({"type": "terminal_type", "terminal": terminal, "text": "\u{4}"}));
    app.wait(mark, "it is gone", |frame| {
        let all = frame["terminals"].as_array().map(Vec::as_slice).unwrap_or_default();
        frame["type"] == "terminals" && all.len() == 1
    });
}

#[test]
fn a_block_of_others_is_got_updated_and_taken_back() {
    let dir = std::env::temp_dir().join(format!("tive-others-{}", uuid::Uuid::new_v4().simple()));
    let repo = dir.join("clock");
    std::fs::create_dir_all(repo.join("clock")).unwrap();
    let git = |words: &[&str]| {
        let identity = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
        let ran = std::process::Command::new("git").current_dir(&repo).args(identity).args(words).output().unwrap();
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
    };
    let write = |version: &str| {
        let manifest = json!({"name": "Clock", "by": "Ada", "version": version, "run": "main.ts"});
        std::fs::write(repo.join("clock/plugin.json"), manifest.to_string()).unwrap();
        std::fs::write(repo.join("clock/main.ts"), format!("// {version}")).unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-qm", version]);
    };
    git(&["init", "-q"]);
    write("1");
    // An address on the web that leads to this folder.
    let base = format!("url.file://{}.insteadOf", repo.to_string_lossy().replace('\\', "/"));
    let env =
        [("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", &*base), ("GIT_CONFIG_VALUE_0", "https://blocks.test/clock")];
    let bridge = Bridge::start_with(env.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect());
    let mut app = bridge.connect();
    let mut number = 100;
    let mut ask = |app: &mut Client, mut command: Value| {
        number += 1;
        command["id"] = number.into();
        app.send(command);
        app.wait(0, "an answer", |frame| frame["id"] == number)
    };
    let mut clock = |app: &mut Client| {
        ask(app, json!({"type": "plugin_gallery", "now": true}));
        let all = ask(app, json!({"type": "plugins"}));
        all["plugins"].as_array().unwrap().iter().find(|one| one["id"] == "clock").cloned().unwrap()
    };
    let mut other = 1000;
    let mut tell = |app: &mut Client, mut command: Value| {
        other += 1;
        command["id"] = other.into();
        app.send(command);
        app.wait(0, "an answer", |frame| frame["id"] == other)
    };

    let nowhere = tell(&mut app, json!({"type": "plugin_add", "from": "http://blocks.test/clock"}));
    assert!(text(&nowhere, "message").contains("https"), "{nowhere}");
    let added = tell(&mut app, json!({"type": "plugin_add", "from": "https://blocks.test/clock"}));
    assert_eq!(text(&added, "plugin"), "clock", "{added}");
    let now = clock(&mut app);
    assert_eq!((text(&now, "state"), text(&now, "from")), ("new", "blocks.test/clock/clock"), "{now}");
    assert_eq!(now["newer"], false);
    tell(&mut app, json!({"type": "plugin_set", "plugin": "clock", "allowed": true}));
    assert_eq!(clock(&mut app)["state"], "on");

    write("2");
    assert_eq!(clock(&mut app)["newer"], true);
    let mine = std::path::PathBuf::from(text(&clock(&mut app), "folder")).join("main.ts");
    std::fs::write(&mine, "// mine").unwrap();
    let refused = tell(&mut app, json!({"type": "plugin_update", "plugin": "clock"}));
    assert!(text(&refused, "message").contains("main.ts was changed here"), "{refused}");
    let done = tell(&mut app, json!({"type": "plugin_update", "plugin": "clock", "anyway": true}));
    assert_eq!(done["new"], true, "{done}");
    let now = clock(&mut app);
    // It can do all that the user can, so what is new in it has to be allowed again.
    assert_eq!((text(&now, "version"), text(&now, "state")), ("2", "new"), "{now}");
    assert!(now["newer"] == false && now["before"] == true, "{now}");
    tell(&mut app, json!({"type": "plugin_back", "plugin": "clock"}));
    assert_eq!(std::fs::read_to_string(&mine).unwrap(), "// mine");
    assert_eq!(clock(&mut app)["version"], "1");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn ours_from_the_gallery_work() {
    if !has("node") || !has("python3") {
        return eprintln!("no Node or Python here");
    }
    let bridge = Bridge::start();
    let folder = bridge.project("a");
    std::fs::write(folder.join("large.bin"), vec![1; 300_000]).unwrap();
    let make = "import sqlite3; db = sqlite3.connect('shop.sqlite'); db.execute('create table orders (id integer primary key, who text)'); \
        db.executemany('insert into orders (who) values (?)', [(f'person {n}',) for n in range(2500)]); db.commit()";
    assert!(std::process::Command::new("python3").args(["-c", make]).current_dir(&folder).status().unwrap().success());
    let mut app = bridge.connect();
    let sid = app.new_chat(&folder).0;
    let mut number = 100;
    let mut ask = |app: &mut Client, mut command: Value| {
        number += 1;
        (command["id"], command["sid"]) = (number.into(), sid.clone().into());
        app.send(command);
        app.wait(0, "an answer", |frame| frame["id"] == number)
    };
    let there = ask(&mut app, json!({"type": "plugin_gallery"}));
    let ids: Vec<_> = there["plugins"].as_array().unwrap().iter().map(|one| text(one, "id").to_owned()).collect();
    // An agent can get one, and no more: the user has to allow it.
    let got = ask(&mut app, json!({"type": "plugin_get", "plugin": ids[0], "asks": true}));
    let stands = got["plugins"].as_array().unwrap().iter().find(|one| one["id"] == *ids[0]).unwrap();
    assert_eq!(stands["state"], "new");
    ask(&mut app, json!({"type": "plugin_remove", "plugin": ids[0]}));
    for id in &ids {
        let got = ask(&mut app, json!({"type": "plugin_get", "plugin": id}));
        assert!(
            got["plugins"].as_array().unwrap().iter().any(|one| one["id"] == **id && one["state"] == "on"),
            "{got}"
        );
    }

    let call = |method: &str, params: Value| json!({"type": "plugin_call", "plugin": "board", "method": method, "params": params});
    let view = ask(&mut app, json!({"type": "view_open", "plugin": "board"}));
    let mut board = Seen::look(&mut app, text(&view, "view"));
    board.until(&mut app, "the board", |tree| says(tree, "To review"));
    let card = ask(&mut app, call("add", json!({"title": "Fix the login"})))["result"].clone();
    board.until(&mut app, "the card", |tree| says(tree, "Fix the login"));
    board.act(&mut app, &board.part("board")["move"], json!({"id": card["id"], "to": "doing", "at": 0}));
    board.until(&mut app, "it moved", |tree| {
        find(tree, &|one| one["id"] == "doing").is_some_and(|one| says(one, "Fix the login"))
    });
    let kept = std::fs::read_to_string(folder.join(".tive/board.json")).unwrap();
    assert!(kept.contains("Fix the login"), "{kept}");
    // Given to an agent, it goes on by itself: somebody has to look at it once the agent is done.
    let given = find(&board.tree, &|one| one["id"] == card["id"]).unwrap()["menu"][0].clone();
    assert!(text(&given, "title").contains("agent"), "{given}");
    board.act(&mut app, &given["do"], Value::Null);
    board.until(&mut app, "it is to be reviewed", |tree| {
        find(tree, &|one| one["id"] == "review").is_some_and(|one| says(one, "Fix the login"))
    });

    // A file of a kind that nobody here knew a moment ago.
    let opened = ask(&mut app, json!({"type": "open_file", "path": "shop.sqlite"}));
    assert_eq!(text(&opened, "with"), "database");
    let mut rows = Seen::look(&mut app, text(&opened, "view"));
    rows.until(&mut app, "its rows", |tree| says(tree, "2,500 rows"));
    let list = rows.part("table")["id"].clone();
    let some =
        ask(&mut app, json!({"type": "view_rows", "view": opened["view"], "list": list, "from": 2499, "count": 5}));
    assert_eq!(some["rows"][0]["cells"], json!([2500, "person 2499"]));
    let asked = json!({"type": "plugin_call", "plugin": "database", "method": "query", "params": {"sql": "DELETE FROM orders"}});
    assert!(text(&ask(&mut app, asked), "message").contains("readonly"), "it can only look");
    // What an agent writes into it meanwhile is there by itself, and all of it can be copied.
    let more = "import sqlite3; db = sqlite3.connect('shop.sqlite'); db.execute('insert into orders (who) values (?)', ('Ada \"A\", late',)); db.commit()";
    assert!(std::process::Command::new("python3").args(["-c", more]).current_dir(&folder).status().unwrap().success());
    rows.until(&mut app, "the new row", |tree| says(tree, "2,501 rows"));
    let copy = find(&rows.tree, &|one| one["title"] == "Copy as CSV").unwrap()["do"].clone();
    let from = app.mark();
    rows.act(&mut app, &copy, Value::Null);
    let copied = app.wait(from, "what is copied", |frame| frame["type"] == "view_says" && frame["do"] == "copy");
    let lines: Vec<_> = text(&copied, "text").lines().map(str::to_owned).collect();
    assert_eq!((lines.len(), &*lines[0], &*lines[1]), (2502, "id,who", "1,person 0"));
    assert_eq!(lines[2501], "2501,\"Ada \"\"A\"\", late\"");

    let view = ask(&mut app, json!({"type": "view_open", "plugin": "space"}));
    let mut space = Seen::look(&mut app, text(&view, "view"));
    space.until(&mut app, "what is large", |tree| says(tree, "large.bin"));
    let view = ask(&mut app, json!({"type": "view_open", "plugin": "pulls"}));
    let mut pulls = Seen::look(&mut app, text(&view, "view"));
    pulls.until(&mut app, "why there are none", |tree| says(tree, "GitHub cannot be asked"));
    for id in &ids {
        let log = ask(&mut app, json!({"type": "plugin_log", "plugin": id}));
        assert!(!text(&log, "text").contains("tive:"), "{id}: {log}");
    }
}

/// Two kinds of view on the same thing, and a method that changes it.
const TALLY: &str = r#"import { serve, ui } from "tive";
const add = (view) => view.share(({ n = 0 }) => ({ n: n + 1 }));
serve({
  views: {
    main: { render: (view) => ui.column(ui.text(`N ${view.shared.n ?? 0} ${view.shared.who ?? ""}`), ui.button("Add", () => add(view))) },
    other: { render: (view) => ui.text(`Also ${view.shared.n ?? 0}`) },
  },
  methods: { add: async (_, { share, shared }) => { await share({ who: "agent" }, { live: true }); await share({ n: (shared.n ?? 0) + 1 }); return shared; } },
});
"#;

const TALLY_PYTHON: &str = r#"from tive import serve, ui
serve(
    render=lambda view: ui.column(ui.text(f"N {view.shared.get('n', 0)}"), ui.button("Add", lambda: view.share(n=view.shared.get("n", 0) + 1))),
    methods={"add": lambda params, view, here: (here.share(n=here.shared.get("n", 0) + 1), here.shared)[1]},
)
"#;

#[test]
fn views_devices_and_agents_share_what_the_bridge_keeps() {
    if !has("node") || !has("python3") {
        return eprintln!("no Node or Python here");
    }
    let mut bridge = Bridge::start();
    let folder = bridge.project("a");
    for (name, file, code) in [("tally", "main.ts", TALLY), ("snake", "main.py", TALLY_PYTHON)] {
        let place = bridge.dir.join("state/plugins").join(name);
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(place.join(file), code).unwrap();
        let manifest = json!({"name": name, "run": file, "views": [{"name": "main"}, {"name": "other"}], "methods": [{"name": "add"}]});
        std::fs::write(place.join("plugin.json"), manifest.to_string()).unwrap();
    }
    let mut app = bridge.connect();
    let mut number = 0;
    let mut ask = |app: &mut Client, mut command: Value| {
        number += 1;
        // Without a chat, as one that nobody wrote in is gone after a restart.
        (command["id"], command["cwd"]) = (number.into(), json!(folder));
        app.send(command);
        app.wait(0, "an answer", |frame| frame["id"] == number)
    };
    for name in ["tally", "snake"] {
        let of = |kind: &str| json!({"type": kind, "plugin": name});
        ask(&mut app, json!({"type": "plugin_set", "plugin": name, "allowed": true}));
        // Called before anyone looks.
        let called = ask(&mut app, json!({"type": "plugin_call", "plugin": name, "method": "add"}));
        assert_eq!(called["result"]["n"], 1, "{called}");
        let view = ask(&mut app, of("view_open"))["view"].clone();
        let mut main = Seen::look(&mut app, view.as_str().unwrap());
        main.until(&mut app, "what was called", |tree| says(tree, "N 1"));
        main.act(&mut app, &main.part("button")["do"], Value::Null);
        main.until(&mut app, "it to count", |tree| says(tree, "N 2"));

        let there = ask(&mut app, of("plugin_shared"));
        assert_eq!((&there["values"]["n"], &there["undo"]), (&json!(2), &json!(2)), "{there}");
        ask(&mut app, json!({"type": "plugin_share", "plugin": name, "set": {"n": 40}}));
        main.until(&mut app, "what an agent set", |tree| says(tree, "N 40"));
        app.send(json!({"type": "view_undo", "view": view}));
        main.until(&mut app, "that undone", |tree| says(tree, "N 2"));
        assert_eq!(ask(&mut app, json!({"type": "plugin_undo", "plugin": name, "redo": true}))["values"]["n"], 40);
        main.until(&mut app, "that done again", |tree| says(tree, "N 40"));
        let much = ask(&mut app, json!({"type": "plugin_share", "plugin": name, "set": {"n": "x".repeat(5 << 20)}}));
        assert!(text(&much, "message").contains("too much"));
    }
    let view = ask(&mut app, json!({"type": "view_open", "plugin": "tally", "name": "other"}))["view"].clone();
    let mut other = Seen::look(&mut app, view.as_str().unwrap());
    other.until(&mut app, "the same in another view", |tree| says(tree, "Also 40"));
    assert_eq!(ask(&mut app, json!({"type": "plugin_shared", "plugin": "tally"}))["values"]["who"], "agent");

    std::thread::sleep(std::time::Duration::from_millis(700));
    bridge.restart();
    let mut app = bridge.connect();
    let there = ask(&mut app, json!({"type": "plugin_shared", "plugin": "tally"}));
    assert_eq!(there["values"], json!({"n": 40}), "what was live is gone");
    ask(&mut app, json!({"type": "plugin_undo", "plugin": "tally"}));
    let mut other = Seen::look(&mut app, view.as_str().unwrap());
    other.until(&mut app, "undone after a restart", |tree| says(tree, "Also 2"));
}

const HELD: &str = r#"import { serve, ui } from "tive";
import fs from "node:fs";
import net from "node:net";
import { execFileSync } from "node:child_process";

const tried = (work) => { try { return work() ?? "done"; } catch (why) { return `no: ${why.code ?? why.message}`; } };
const reaches = (port) => new Promise((done) => {
  const line = net.connect(port, "127.0.0.1", () => done("done"));
  line.on("error", (why) => done(`no: ${why.code}`));
});
serve({
  render: (view) => ui.text(`In ${view.project}`),
  methods: {
    files: ({ secret }, { project }) => ({
      secret: tried(() => fs.readFileSync(secret, "utf8")),
      child: tried(() => execFileSync("cat", [secret], { stdio: "pipe" }).toString()),
      read: tried(() => fs.readFileSync(`${project}/a.txt`, "utf8")),
      write: tried(() => fs.writeFileSync(`${project}/b.txt`, "b")),
      hook: tried(() => fs.writeFileSync(`${project}/.git/hooks/pre-commit`, "b")),
      own: tried(() => fs.writeFileSync(new URL("./x", import.meta.url), "b")),
      data: tried(() => fs.writeFileSync(`${process.env.TIVE_DATA}/x`, "b")),
      env: process.env.CARGO_MANIFEST_DIR ?? "none",
    }),
    network: ({ port }) => reaches(port),
    run: (_, { view }) => view.run("echo hi").then(() => "done", (why) => `no: ${why.message}`),
    blocks: (_, { view }) => view.blocks().then(() => "done", (why) => `no: ${why.message}`),
  },
});
"#;

#[test]
fn a_plugin_can_do_what_was_agreed_to_and_no_more() {
    if !has("node") {
        return eprintln!("no Node here");
    }
    let mut bridge = Bridge::start();
    let (folder, second) = (bridge.project("a"), bridge.project("b"));
    for folder in [&folder, &second] {
        std::fs::write(Path::new(folder).join("a.txt"), folder.to_string_lossy().as_bytes()).unwrap();
        std::fs::create_dir_all(Path::new(folder).join(".git/hooks")).unwrap();
    }
    let mut app = bridge.connect();
    let (sid, other) = (app.new_chat(&folder).0, app.new_chat(&second).0);
    let from = app.mark();
    app.send(json!({"type": "plugin_new", "id": 1, "sid": sid, "name": "Held"}));
    let place = app.wait_type(from, "plugin_made");
    let place = Path::new(text(&place, "folder")).to_owned();
    // Beside it lies what is nobody's business.
    let secret = place.parent().unwrap().parent().unwrap().join("secret.txt");
    std::fs::write(&secret, "secret").unwrap();
    std::fs::write(place.join("main.ts"), HELD).unwrap();
    let write = |may: Value| {
        let methods = ["files", "network", "run", "blocks"].map(|name| json!({"name": name}));
        let mut manifest = json!({"name": "Held", "run": "main.ts", "methods": methods});
        if !may.is_null() {
            manifest["may"] = may;
        }
        std::fs::write(place.join("plugin.json"), manifest.to_string()).unwrap();
    };
    let about = |app: &mut Client| {
        let mark = app.mark();
        app.send(json!({"type": "plugins", "id": "about", "sid": sid}));
        let all = app.wait(mark, "all", |frame| frame["type"] == "plugins" && frame["id"] == "about");
        all["plugins"].as_array().unwrap().iter().find(|one| one["id"] == "held").unwrap().clone()
    };
    // What is asked next may be answered before this is done, unless one waits for it.
    let allow = |app: &mut Client, may: Value| {
        let mark = app.mark();
        app.send(
            json!({"type": "plugin_set", "id": "allow", "sid": sid, "plugin": "held", "allowed": true, "may": may}),
        );
        app.wait(mark, "it is set", |frame| frame["id"] == "allow");
    };
    let mut asked = 10;
    let mut call = |app: &mut Client, sid: &str, method: &str, params: Value| {
        asked += 1;
        let (mark, id) = (app.mark(), asked);
        app.send(
            json!({"type": "plugin_call", "id": id, "sid": sid, "plugin": "held", "method": method, "params": params}),
        );
        app.wait(mark, method, |frame| frame["id"] == id)
    };

    write(json!(["project"]));
    let asks = about(&mut app);
    let is_held = !text(&asks, "asks").contains("cannot hold");
    assert!(text(&asks, "asks").contains("files of projects") && asks["state"] == "new", "{asks}");
    assert!(!cfg!(target_os = "macos") || is_held);
    // What the user saw is what counts, also if it was changed meanwhile.
    allow(&mut app, json!([]));
    assert_eq!(about(&mut app)["state"], "new");
    allow(&mut app, json!(["project"]));
    assert_eq!(about(&mut app)["state"], "on");

    let said = call(&mut app, &sid, "files", json!({"secret": secret}));
    println!("{said}");
    let files = &said["result"];
    assert_eq!((&files["read"], &files["write"], &files["data"]), (&json!(folder), &json!("done"), &json!("done")));
    assert_eq!(files["env"], "none");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = json!({"port": listener.local_addr().unwrap().port()});
    let network = call(&mut app, &sid, "network", port.clone());
    if is_held {
        for refused in [&files["secret"], &files["child"], &files["hook"], &files["own"], &network["result"]] {
            assert!(refused.as_str().unwrap().starts_with("no: "), "{said} {network}");
        }
    }
    // In another project as well, where it was not open before.
    let said = call(&mut app, &other, "files", json!({"secret": secret}));
    assert_eq!(said["result"]["read"], json!(second), "{said}");
    app.send(json!({"type": "view_open", "id": 2, "sid": sid, "plugin": "held"}));
    app.wait(from, "the view", |frame| frame["id"] == 2);
    for (method, missing) in [("run", "terminals"), ("blocks", "blocks")] {
        let said = call(&mut app, &sid, method, json!({}));
        assert!(text(&said, "result").contains(missing), "{said}");
    }

    // It wants more: nothing of it runs until the user agrees again.
    write(json!(["project", "network", "blocks"]));
    let asks = about(&mut app);
    assert!(asks["state"] == "new" && text(&asks, "asks").starts_with("It wants more than before."), "{asks}");
    let said = call(&mut app, &sid, "blocks", json!({}));
    assert!(text(&said, "message").contains("not allowed"), "{said}");
    allow(&mut app, asks["may"].clone());
    let said = call(&mut app, &sid, "blocks", json!({}));
    assert_eq!(said["result"], "done", "{said}");
    let said = call(&mut app, &sid, "network", port);
    assert_eq!(said["result"], "done", "{said}");

    // And so for one that says nothing any more, which can do everything.
    write(Value::Null);
    let asks = about(&mut app);
    assert!(asks["state"] == "new" && text(&asks, "asks").contains("all that you can"), "{asks}");
    allow(&mut app, Value::Null);
    let said = call(&mut app, &sid, "files", json!({"secret": secret}));
    assert_eq!((&said["result"]["secret"], &said["result"]["child"]), (&json!("secret"), &json!("secret")));
    bridge.restart();
    let mut app = bridge.connect();
    assert_eq!(
        app.wait_type(0, "plugins")["plugins"].as_array().unwrap().iter().find(|one| one["id"] == "held").unwrap()["state"],
        "on"
    );
}

#[test]
fn a_whiteboard_a_canvas_and_chess_are_for_devices_and_agents_alike() {
    if !has("node") {
        return eprintln!("no Node here");
    }
    let bridge = Bridge::start();
    let folder = bridge.project("a");
    // One stands for the Mac, the other for a phone. What an agent does comes by the methods.
    let (mut mac, mut phone) = (bridge.connect(), bridge.connect());
    let sid = mac.new_chat(&folder).0;
    let mut number = 100;
    let mut ask = |app: &mut Client, mut command: Value| {
        number += 1;
        (command["id"], command["sid"]) = (number.into(), sid.clone().into());
        app.send(command);
        app.wait(0, "an answer", |frame| frame["id"] == number)
    };
    for plugin in ["chess", "whiteboard", "canvas"] {
        ask(&mut mac, json!({"type": "plugin_get", "plugin": plugin}));
        let said = ask(&mut mac, json!({"type": "plugin_check", "plugin": plugin}));
        assert_eq!(said["health"]["wrong"], json!([]), "{plugin}");
    }
    let call = |plugin: &str, method: &str, params: Value| json!({"type": "plugin_call", "plugin": plugin, "method": method, "params": params});
    let named =
        |seen: &Seen, name: &str| find(&seen.tree, &|part| part["name"] == name).unwrap_or(&Value::Null).clone();

    // Fool's mate: white by taps on the Mac and the phone, black by an agent.
    let view = ask(&mut mac, json!({"type": "view_open", "plugin": "chess"}));
    let mut here = Seen::look(&mut mac, text(&view, "view"));
    let mut there = Seen::look(&mut phone, text(&view, "view"));
    here.until(&mut mac, "the board", |tree| says(tree, "White to move"));
    here.act(&mut mac, &named(&here, "white pawn on f2")["do"], Value::Null);
    here.until(&mut mac, "where it can go", |tree| find(tree, &|part| part["name"] == "to f3").is_some());
    here.act(&mut mac, &named(&here, "to f3")["do"], Value::Null);
    there.until(&mut phone, "the move on the phone", |tree| says(tree, "Black to move"));
    let refused = ask(&mut mac, call("chess", "move", json!({"move": "e2e4", "as": "white"})));
    assert!(text(&refused, "message").contains("not the turn"), "{refused}");
    let played = ask(&mut mac, call("chess", "move", json!({"move": "e5", "as": "black"})));
    assert_eq!(played["result"]["stands"], "White to move", "{played}");
    there.until(&mut phone, "what the agent did", |tree| {
        find(tree, &|part| part["name"] == "black pawn on e5").is_some()
    });
    let drawing = there.part("drawing").clone();
    let pawn = named(&there, "white pawn on g2");
    there.act(&mut phone, &drawing["move"], json!({"id": pawn["id"], "x": 6 * 48 + 5, "y": 4 * 48 - 9}));
    there.until(&mut phone, "it dropped", |tree| says(tree, "Black to move"));
    let played = ask(&mut mac, call("chess", "move", json!({"move": "Qh4", "as": "black"})));
    assert_eq!(played["result"], json!({"played": "Qh4#", "stands": "Black wins by checkmate"}));
    here.until(&mut mac, "the end", |tree| says(tree, "Black wins by checkmate"));

    // An agent puts two things on the whiteboard and joins them; one is dragged, and taken back.
    let view = ask(&mut mac, json!({"type": "view_open", "plugin": "whiteboard"}));
    let mut board = Seen::look(&mut mac, text(&view, "view"));
    let mut put = |params: Value| ask(&mut mac, call("whiteboard", "add", params))["result"]["id"].clone();
    let (one, two) = (put(json!({"text": "Phone"})), put(json!({"kind": "box", "text": "Bridge", "color": "green"})));
    put(json!({"kind": "arrow", "from": one, "to": two}));
    board.until(&mut mac, "the arrow", |tree| find(tree, &|part| part["name"] == "Arrow").is_some());
    let drawing = board.part("drawing").clone();
    board.act(&mut mac, &drawing["move"], json!({"id": two, "x": 400, "y": 300}));
    board.until(&mut mac, "it moved", |tree| find(tree, &|part| part["id"] == two && part["x"] == 400).is_some());
    let all = ask(&mut mac, call("whiteboard", "read", json!({})));
    assert_eq!(
        (&all["result"][two.as_str().unwrap()]["y"], all["result"].as_object().unwrap().len()),
        (&json!(300), 3)
    );
    mac.send(json!({"type": "view_undo", "view": view["view"], "sid": sid}));
    board.until(&mut mac, "it is back", |tree| find(tree, &|part| part["id"] == two && part["x"] != 400).is_some());

    // A canvas has the chat, a file, and refuses what is no block.
    let view = ask(&mut mac, json!({"type": "view_open", "plugin": "canvas"}));
    let mut canvas = Seen::look(&mut mac, text(&view, "view"));
    canvas.until(&mut mac, "what could lie there", |tree| find(tree, &|part| part["detail"] == "chat").is_some());
    for block in [format!("chat:{sid}"), "file:a.txt".into()] {
        ask(&mut mac, call("canvas", "put", json!({"block": block})));
        canvas.until(&mut mac, "it lies there", |tree| {
            find(tree, &|part| part["shape"] == "block" && part["block"] == *block).is_some()
        });
    }
    let refused = ask(&mut mac, call("canvas", "put", json!({"block": "nothing"})));
    assert!(text(&refused, "message").contains("terminal:ID"), "{refused}");
    for plugin in ["chess", "whiteboard", "canvas"] {
        let log = ask(&mut mac, json!({"type": "plugin_log", "plugin": plugin}));
        assert!(!text(&log, "text").contains("tive:"), "{plugin}: {log}");
    }
}

/// What a guide says has to be true: its examples are written down as an author would, and work.
#[test]
fn the_examples_of_the_guide_work() {
    if !has("node") || !has("python3") {
        return eprintln!("no Node or Python here");
    }
    let guide = include_str!("../src/plugins/GUIDE.md");
    let block = |after: &str| {
        let rest = &guide[guide.find(after).unwrap_or_else(|| panic!("the guide has no “{after}”")) + after.len()..];
        let lines =
            rest.trim_start_matches('\n').lines().take_while(|line| line.starts_with("    ") || line.is_empty());
        lines.map(|line| line.strip_prefix("    ").unwrap_or(line)).collect::<Vec<_>>().join("\n")
    };
    let looks = block("as whoever looks at it likes:");
    let in_looks = format!(
        "import {{ draw, serve, ui }} from \"tive\";\nconst items = [draw.rect({{ x: 0, y: 0, w: 90, h: 50, text: \"One\" }})];\nconst rows = [{{ id: 1, title: \"One\" }}];\n\
         serve({{ render: (view) => {looks} }});"
    );
    let python = "from tive import draw, serve, ui\nserve(render=lambda view: ui.looks([{\"id\": \"a\", \"title\": \"A\", \"part\": ui.list(items=[{\"id\": 1, \"title\": \"One\"}])}, \
                  {\"id\": \"b\", \"title\": \"B\", \"part\": \"In words\"}], first=\"b\"))";
    let manifest = |run: &str| json!({"run": run, "may": []}).to_string();
    let bridge = Bridge::start();
    let folder = bridge.project("a");
    let mut app = bridge.connect();
    let sid = app.new_chat(&folder).0;
    let mut number = 100;
    let mut ask = |app: &mut Client, mut command: Value| {
        number += 1;
        (command["id"], command["sid"]) = (number.into(), sid.clone().into());
        app.send(command);
        app.wait(0, "an answer", |frame| frame["id"] == number)
    };
    let all = [
        ("todo", block("\n`plugin.json`\n"), "main.ts", block("\n`main.ts`\n")),
        ("load", manifest("main.ts"), "main.ts", block("Something live, whole:")),
        ("looks", manifest("main.ts"), "main.ts", in_looks),
        ("words", manifest("main.py"), "main.py", python.to_owned()),
    ];
    let place = ask(&mut app, json!({"type": "plugin_new", "name": "first"}));
    let plugins = Path::new(text(&place, "folder")).parent().unwrap().to_owned();
    for (id, manifest, file, main) in all {
        std::fs::create_dir_all(plugins.join(id)).unwrap();
        std::fs::write(plugins.join(id).join(file), main).unwrap();
        std::fs::write(plugins.join(id).join("plugin.json"), manifest).unwrap();
        ask(&mut app, json!({"type": "plugin_set", "plugin": id, "allowed": true}));
        let said = ask(&mut app, json!({"type": "plugin_check", "plugin": id}));
        assert_eq!(said["health"]["wrong"], json!([]), "{id}: {said}");
        let views = said["health"]["views"].as_array().unwrap();
        assert!(views.len() == 2 && views.iter().all(|view| view["wrong"].is_null()), "{id}: {said}");
    }
    let add = json!({"type": "plugin_call", "plugin": "todo", "method": "add", "params": {"title": "Fix the login"}});
    ask(&mut app, json!({"type": "view_open", "plugin": "todo"}));
    ask(&mut app, add);
    let list = ask(&mut app, json!({"type": "plugin_call", "plugin": "todo", "method": "list"}));
    assert_eq!(list["result"][0]["title"], "Fix the login", "{list}");
    // What one does not see on a screen that is light, or dark, is told.
    let gone = r#"import { draw, serve, ui } from "tive";
        serve({ render: () => ui.column(ui.drawing({ items: [draw.text("King", { x: 0, y: 0, tone: "white" })] })) });"#;
    std::fs::write(plugins.join("todo/main.ts"), gone).unwrap();
    let said = ask(&mut app, json!({"type": "plugin_check", "plugin": "todo"}));
    let wrong = said["health"]["wrong"].as_array().unwrap();
    assert!(wrong.len() == 1 && wrong[0].as_str().unwrap().starts_with("in the light, words"), "{said}");
}
