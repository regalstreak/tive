//! What was started here: a command of its own, another agent, a file for the
//! user, and the few verbs for everything: list, read, wait, tell, close, undo.

use std::time::{Duration, Instant};

use anyhow::{Context as _, ensure};
use serde_json::{Value, json};

use super::bridge::{Bridge, one_of, plain, short};
use super::out::{Cell, Ink, Out};
use super::words::{Options, Words};
use super::{help, line};
use crate::failure::{Code, Failure};

/// Agents give up on a command after two minutes.
const PATIENCE: Duration = Duration::from_secs(100);

/// `tive run -- COMMAND`: a command in a terminal of its own.
pub async fn start(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let command = line(&words.split_at_task("tive run -- COMMAND")?);
    ensure!(!command.trim().is_empty(), "say which command");
    let (name, again, key) = (words.option("--name")?, words.flag("--again"), words.option("--key")?);
    let waits = words.flag("--wait");
    let patience = words.number("--seconds")?.map(Duration::from_secs);
    words.nothing_left("run")?;
    let made = bridge.ask("terminal_new", json!({"run": command, "name": name, "again": again, "key": key})).await?;
    let id = made["terminal"].as_str().unwrap_or_default().to_owned();
    // One value for a program, with the end of it if it waits.
    if !(waits && out.json) {
        out.value(&json!({"id": id}));
    }
    out.line(out.id(&id));
    if !waits {
        return Ok(());
    }
    let started = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_millis(150)).await;
        let all = bridge.terminals().await?;
        let job = &all.iter().find(|one| one["id"] == *id).context("the terminal was closed")?["job"];
        if job["has_ended"] == true {
            let (code, text) = (job["code"].as_i64().unwrap_or(130) as i32, bridge.text(&id, 200).await?);
            out.value(&json!({"id": id, "code": code, "output": text}));
            out.line(&text);
            std::process::exit(code);
        }
        ensure!(
            patience.is_none_or(|most| started.elapsed() < most),
            "it still runs; see: tive terminal read {}",
            short(&id)
        );
    }
}

/// `tive agent -- TASK`: another agent for a part of the task.
pub async fn agent(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let task = words.split_at_task("tive agent -- TASK")?.join(" ");
    ensure!(!task.trim().is_empty(), "say what it is to do");
    let (name, agent) = (words.option("--name")?, words.option("--agent")?);
    let (model, thinking) = (words.option("--model")?, words.option("--thinking")?);
    let (copy, fresh, key) = (words.flag("--copy"), words.flag("--fresh"), words.option("--key")?);
    let waits = words.flag("--wait");
    let patience = words.number("--seconds")?;
    words.nothing_left("agent")?;
    let ask = json!({"text": task, "name": name, "agent": agent, "copy": copy, "fresh": fresh, "tells": true,
        "key": key, "wants": model, "thinking": thinking});
    let made =
        bridge.ask("start_beside", ask).await.context("only an agent in a chat of Tive can start another").map_err(
            |why| {
                Failure::new(crate::failure::code_for(&why), format!("{why:#}"))
                    .with_next("tive agent works through a chat of Tive itself")
            },
        )?;
    let id = made["block"].as_str().unwrap_or_default().to_owned();
    if !(waits && out.json) {
        out.value(&json!({"id": id}));
    }
    out.line(out.id(&id));
    if waits {
        return until_done(&mut bridge, &id, patience, out).await;
    }
    out.line("You will be told when it is done.");
    Ok(())
}

/// `tive show FILE...`: files for the user, in this chat.
pub async fn show(mut bridge: Bridge, words: Words, out: &Out) -> anyhow::Result<()> {
    if words.0.is_empty() {
        let why = Failure::new(Code::BadRequest, "say which file to show the user");
        return Err(why.with_next("as in: tive show report.pdf").into());
    }
    let folder = std::env::current_dir()?;
    let files =
        words.0.iter().map(|file| crate::config::real(&folder.join(file)).with_context(|| format!("no file {file}")));
    let files = files.collect::<anyhow::Result<Vec<_>>>()?;
    let shown = bridge.ask("show_file", json!({"paths": files})).await?;
    // Apps read this to show them; see `ChatMessage::shows`.
    if !out.json {
        println!("{}", tive_proto::SHOWN);
    }
    out.value(&json!({"files": shown["files"]}));
    for file in shown["files"].as_array().into_iter().flatten() {
        out.line(format!("- {} bytes: {}", file["size"], file["path"].as_str().unwrap_or_default()));
    }
    Ok(())
}

/// `tive open FILE [--with PLUGIN]`: beside the chat, in what shows such files.
pub async fn open(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let with = words.option("--with")?;
    let wanted = words.next("which file, folder or address")?;
    words.nothing_left("open")?;
    let is_address =
        wanted.starts_with("http://") || wanted.starts_with("https://") || wanted.starts_with("localhost:");
    if is_address && !std::path::Path::new(&wanted).exists() {
        let opened =
            bridge.ask("browser", json!({"action": "open", "address": wanted, "show": true})).await?["answer"].take();
        out.value(&json!({"address": wanted, "shown": "browser"}));
        out.line(plain(opened["address"].as_str().unwrap_or(&wanted)));
        return Ok(());
    }
    let path = std::path::absolute(&wanted)?;
    ensure!(path.exists(), "no file {wanted}");
    // For a person it is the project they want to work in; an agent has one, and shows what is in it.
    if path.is_dir() && with.is_none() && !super::far::is_agent() {
        return open_folder(bridge, &path, out).await;
    }
    let shown = bridge.ask("open_file", json!({"path": path, "with": with, "show": true})).await?;
    let shown_with = shown["with"].as_str().unwrap_or("tive").to_owned();
    out.value(&json!({"path": path, "shown": shown_with}));
    out.line(format!("Shown with {shown_with}"));
    Ok(())
}

/// The app with a new chat in that folder. It is started if it is not there.
async fn open_folder(mut bridge: Bridge, folder: &std::path::Path, out: &Out) -> anyhow::Result<()> {
    let folder = crate::config::real(folder)?;
    let started = Instant::now();
    let mut is_starting = false;
    loop {
        let why = match bridge.ask("folder_open", json!({"path": folder})).await {
            Ok(_) => break,
            Err(why) => why,
        };
        let is_away = crate::failure::code_for(&why) == Code::Away;
        if !is_away || started.elapsed() > Duration::from_secs(20) {
            return Err(why);
        }
        if !std::mem::replace(&mut is_starting, true) {
            // Only a Mac knows an app by its name.
            let ran = std::process::Command::new("/usr/bin/open").args(["-a", "Tive"]).output();
            if !cfg!(target_os = "macos") || !ran.is_ok_and(|ran| ran.status.success()) {
                return Err(why);
            }
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    out.value(&json!({"path": folder, "shown": "app"}));
    out.line(format!("Opened {}", folder.display()));
    Ok(())
}

/// `tive list`: what there is in this project, and how it stands.
pub async fn list(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let only = words.option("--kind")?;
    words.nothing_left("list")?;
    let mut all = bridge.blocks().await?;
    if let Some(kind) = only {
        let kind = one_of(&kind, &["chat", "terminal", "page", "view"]).ok_or_else(|| {
            Failure::new(Code::BadRequest, format!("a kind is chat, terminal, page or view, not “{kind}”"))
        })?;
        all.retain(|one| one["kind"] == kind);
    }
    if all.is_empty() {
        out.line("Nothing was started here.");
    }
    out.value(&json!({"blocks": all}));
    let rows: Vec<Vec<Cell>> = all
        .iter()
        .map(|one| {
            let of = |key: &str| one[key].as_str().unwrap_or_default().to_owned();
            let kind = match &*of("kind") {
                "chat" => of("agent"),
                other => other.to_owned(),
            };
            vec![
                Cell::dim(short(&of("id"))),
                Cell { text: one["state"].as_str().unwrap_or_default().into(), ink: ink_of(&of("state")) },
                Cell::dim(kind),
                Cell::new(plain(&of("title"))),
            ]
        })
        .collect();
    out.table(&rows, 3);
    Ok(())
}

/// `tive agents`: every agent that needs the user, works, or is done and was not read.
pub async fn agents(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let needs = words.flag("--needs");
    words.nothing_left("agents")?;
    let said = bridge.ask("agents", json!({})).await?;
    let mut all = said["agents"].as_array().cloned().unwrap_or_default();
    all.retain(|one| !needs || matches!(one["state"].as_str(), Some("waiting" | "failed")));
    out.value(&json!({"agents": all}));
    if all.is_empty() {
        out.line(if needs { "Nobody waits for you." } else { "Nothing going on." });
    }
    let rows: Vec<Vec<Cell>> = all
        .iter()
        .map(|one| {
            let of = |key: &str| one[key].as_str().unwrap_or_default().to_owned();
            let folder = of("folder");
            let project =
                folder.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
            vec![
                Cell::dim(short(&of("id"))),
                Cell { text: of("state"), ink: ink_of(&of("state")) },
                Cell::dim(of("agent")),
                Cell::dim(project),
                Cell::new(plain(&match (of("title"), of("says")) {
                    (title, says) if says.is_empty() => title,
                    (title, says) => format!("{title}: {says}"),
                })),
            ]
        })
        .collect();
    out.table(&rows, 4);
    Ok(())
}

/// How a state is drawn.
fn ink_of(state: &str) -> Ink {
    match state {
        "working" | "open" => Ink::Busy,
        "waiting" => Ink::Warn,
        "done" => Ink::Good,
        "failed" => Ink::Bad,
        _ => Ink::Dim,
    }
}

/// The verbs that take one block: read, wait, tell, close, rename.
pub async fn block(mut bridge: Bridge, action: &str, mut words: Words, out: &Out) -> anyhow::Result<()> {
    // Before the id or right after it, but not in what is said.
    let mut options = Options::default();
    options.take(&mut words)?;
    let wanted = words.next("which one")?;
    let one = bridge.block(&wanted).await?;
    let id = one["id"].as_str().unwrap_or_default().to_owned();
    let kind = one["kind"].as_str().unwrap_or_default().to_owned();
    options.take(&mut words)?;
    let for_ = words.option("--for")?;
    let for_ = for_.clone();
    let undo = words.flag("--undo");
    match action {
        "read" => {
            let text = bridge.said(&id, options.lines.unwrap_or(100)).await?;
            out.value(&json!({"id": id, "kind": kind, "title": one["title"], "text": text,
                "pictures": one["pictures"]}));
            out.line(&text);
        }
        "wait" => {
            wait_for(&mut bridge, &id, &kind, for_.as_deref(), &mut words, options.seconds, out).await?;
            return Ok(());
        }
        "tell" => {
            let text = words.rest();
            ensure!(!text.trim().is_empty(), "say what to tell it");
            bridge.ask("block_tell", json!({"block": id, "text": text, "tells": true})).await?;
            if !(options.waits && out.json) {
                out.value(&json!({"id": id, "told": true}));
            }
            if options.waits {
                until_done(&mut bridge, &id, options.seconds, out).await?;
            }
        }
        "close" => {
            if undo {
                bridge.ask("terminal_close", json!({"terminal": id, "undo": true})).await?;
            } else {
                bridge.ask("block_close", json!({"block": id})).await?;
            }
            out.value(&json!({"id": id, "closed": true, "undo": undo}));
            out.line(format!(
                "{} {}",
                out.id(&id),
                if undo { "goes on for a minute: tive undo brings it back" } else { "closed" }
            ));
        }
        "rename" => {
            let name = words.rest();
            ensure!(!name.trim().is_empty(), "say the name");
            let made = bridge.ask("rename", json!({"block": id, "name": name})).await?;
            out.value(&json!({"id": id, "name": made["name"]}));
            out.line(format!("{} {}", out.id(&id), made["name"].as_str().unwrap_or_default()));
        }
        _ => return Err(help::no_such("", action)),
    }
    Ok(())
}

/// `tive call ID METHOD JSON`: whatever a block of that kind can do, or without a method the list of it.
pub async fn call(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let wanted = words.next("which block")?;
    let board = bridge.ask("board", json!({})).await?["blocks"].as_array().cloned().unwrap_or_default();
    // A tool is called by its kind, whatever else has such a name.
    let tool = board.iter().find(|one| one["id"] == *wanted && one["kind"] == *wanted);
    let block = match tool {
        Some(tool) => tool.clone(),
        None => super::bridge::pick(&board, &wanted, "block")?.clone(),
    };
    if words.0.is_empty() {
        let kinds = bridge.ask("kinds", json!({})).await?["kinds"].take();
        let kind = kinds.as_array().into_iter().flatten().find(|kind| kind["kind"] == block["kind"]).cloned();
        let mut methods = kind.map(|mut kind| kind["methods"].take()).unwrap_or_default();
        if block["kind"] == "view" {
            let plugins = bridge.ask("plugins", json!({})).await?["plugins"].take();
            let plugin = plugins.as_array().into_iter().flatten().find(|plugin| plugin["id"] == block["agent"]);
            let more = plugin.and_then(|plugin| plugin["methods"].as_array()).cloned().unwrap_or_default();
            methods.as_array_mut().into_iter().for_each(|all| all.extend(more.clone()));
        }
        out.value(&json!({"block": block, "methods": methods}));
        let rows: Vec<Vec<Cell>> = methods
            .as_array()
            .into_iter()
            .flatten()
            .map(|method| {
                let about = method["about"].as_str().or(method["description"].as_str()).unwrap_or_default();
                let takes = method["params"].as_object().into_iter().flatten().map(|(name, _)| name.as_str());
                vec![
                    Cell::new(method["name"].as_str().unwrap_or_default()),
                    Cell::new(about),
                    Cell::dim(takes.collect::<Vec<_>>().join(", ")),
                ]
            })
            .collect();
        out.table(&rows, 1);
        return Ok(());
    }
    let method = words.next("which method")?;
    let params = super::json_of(words.0.first().cloned())?;
    let mut answer =
        bridge.ask("block_call", json!({"block": block["id"], "method": method, "params": params})).await?;
    if out.json {
        ["id", "sid"].iter().for_each(|key| drop(answer.as_object_mut().and_then(|all| all.remove(*key))));
        out.value(&answer);
        return Ok(());
    }
    match answer["text"].as_str() {
        Some(text) => out.line(text),
        None if !answer["result"].is_null() => out.line(serde_json::to_string_pretty(&answer["result"])?),
        None => {
            // What it is about is known to who asked. All else is the answer.
            const ABOUT: [&str; 8] = ["type", "id", "sid", "block", "terminal", "view", "page", "folder"];
            let said = answer.as_object().into_iter().flatten().filter(|(key, _)| !ABOUT.contains(&&***key));
            let said: serde_json::Map<_, _> = said.map(|(key, value)| (key.clone(), value.clone())).collect();
            out.line(if said.is_empty() { "done".into() } else { serde_json::to_string_pretty(&said)? });
        }
    }
    Ok(())
}

/// Until the block is done, or until what was asked for is true.
async fn wait_for(
    bridge: &mut Bridge,
    id: &str,
    kind: &str,
    for_: Option<&str>,
    words: &mut Words,
    seconds: Option<u64>,
    out: &Out,
) -> anyhow::Result<()> {
    let wanted = match for_.map(str::to_lowercase).as_deref() {
        None | Some("done") => return until_done(bridge, id, seconds, out).await,
        Some("text") => "text",
        Some("port") => "port",
        Some("waiting") => "waiting",
        Some("idle") => "idle",
        Some(other) => {
            return Err(Failure::new(
                Code::BadRequest,
                format!("wait for done, waiting, idle, text or port, not “{other}”"),
            )
            .into());
        }
    };
    let patience = Duration::from_secs(seconds.unwrap_or(if wanted == "port" { 120 } else { 60 }));
    let started = Instant::now();
    match wanted {
        "text" => {
            ensure!(kind == "terminal", "--for text is for a terminal's output");
            let wanted = words.rest();
            ensure!(!wanted.is_empty(), "say what to wait for");
            let count = |text: &str| text.lines().filter(|line| line.contains(&wanted)).count();
            // Not what was there before, nor the command that was typed for it.
            let before = count(&bridge.text(id, 2000).await?);
            loop {
                let text = bridge.text(id, 2000).await?;
                if count(&text) > before || (before > 0 && started.elapsed() > Duration::from_millis(1500)) {
                    let rows: Vec<_> = text.lines().collect();
                    let end = rows[rows.len().saturating_sub(20)..].join("\n");
                    out.value(&json!({"id": id, "found": true, "text": end}));
                    out.line(&end);
                    return Ok(());
                }
                ensure!(started.elapsed() < patience, "“{wanted}” did not show up");
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
        "port" => {
            let is_mine = |server: &Value| server["ours"] == true;
            let ports = |frame: &Value| -> Vec<u64> {
                frame["servers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|s| is_mine(s))
                    .filter_map(|s| s["port"].as_u64())
                    .collect()
            };
            let before = ports(&bridge.ask("servers", json!({})).await?);
            loop {
                let now = ports(&bridge.ask("servers", json!({})).await?);
                if let Some(port) = now.iter().find(|port| !before.contains(port)) {
                    out.value(&json!({"id": id, "port": port}));
                    out.line(format!("listening on {port}"));
                    return Ok(());
                }
                ensure!(started.elapsed() < patience, "nothing of this project listens yet");
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
        }
        "waiting" => loop {
            let state = state_of(bridge, id).await?;
            if state == "waiting" {
                out.value(&json!({"id": id, "state": "waiting"}));
                out.line("It waits for an answer of the user.");
                return Ok(());
            }
            ensure!(started.elapsed() < patience, "it did not wait for the user");
            ensure!(state == "working", "it is done, and did not wait for the user");
            tokio::time::sleep(Duration::from_millis(300)).await;
        },
        _ => loop {
            let state = state_of(bridge, id).await?;
            if state != "working" {
                out.value(&json!({"id": id, "state": state}));
                out.line(format!("It is {state}."));
                return Ok(());
            }
            ensure!(started.elapsed() < patience, "it still works; see: tive read {id}");
            tokio::time::sleep(Duration::from_millis(300)).await;
        },
    }
}

/// How one block stands now.
async fn state_of(bridge: &mut Bridge, id: &str) -> anyhow::Result<String> {
    let all = bridge.blocks().await?;
    let one = all.iter().find(|one| one["id"] == *id).context("it was closed")?;
    Ok(one["state"].as_str().unwrap_or_default().to_owned())
}

/// Waits, and says what came of it. Ends as a failure if that is what it was.
pub async fn until_done(bridge: &mut Bridge, id: &str, patience: Option<u64>, out: &Out) -> anyhow::Result<()> {
    let started = Instant::now();
    let mut told = false;
    loop {
        // Whoever waits is not told once more.
        let gives_up = started.elapsed() > patience.map_or(PATIENCE, Duration::from_secs);
        let answer = bridge.ask("blocks", json!({"for": id, "left": gives_up})).await?;
        let block =
            answer["blocks"].as_array().into_iter().flatten().find(|one| one["id"] == *id).context("it was closed")?;
        let kind = block["kind"].as_str().unwrap_or_default().to_owned();
        match block["state"].as_str().unwrap_or_default() {
            "working" => {}
            "waiting" if told => {}
            "waiting" => {
                if !out.json {
                    eprintln!("It waits for an answer of the user: {}", block["activity"].as_str().unwrap_or_default());
                }
                told = true;
            }
            state => {
                let text = bridge.said(id, 200).await?;
                out.value(&json!({"id": id, "state": state, "code": block["code"], "text": text}));
                out.line(&text);
                std::process::exit(if state == "failed" { block["code"].as_i64().unwrap_or(1) as i32 } else { 0 });
            }
        }
        if gives_up && kind == "chat" {
            out.value(&json!({"id": id, "state": "working"}));
            out.line("It still works. You will be told when it is done: go on with something else, or end your turn.");
            return Ok(());
        }
        ensure!(
            kind == "chat" || patience.is_none_or(|most| started.elapsed() < Duration::from_secs(most)),
            "it still works; see: tive read {}",
            short(id)
        );
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

/// `tive costs`: the memory of each block, the largest first.
pub async fn costs(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let all = words.flag("--all");
    if words.first() == Some("limit") {
        words.0.remove(0);
        let most = match &*words.next("how many gigabytes, or off")? {
            "off" => 0.,
            number => number.trim_end_matches("GB").trim().parse::<f64>().context("a number of gigabytes, or off")?,
        };
        words.nothing_left("costs")?;
        bridge.ask("costs_set", json!({"most": most})).await?;
        out.value(&json!({"most": most}));
        return Ok(());
    }
    words.nothing_left("costs")?;
    let said = bridge.ask("costs", json!({"all": all})).await?;
    out.value(&json!({"blocks": said["blocks"], "most": said["most"]}));
    let empty = Vec::new();
    let blocks = said["blocks"].as_array().unwrap_or(&empty);
    let rows = blocks.iter().map(|one| {
        let of = |key: &str| one[key].as_str().unwrap_or_default();
        vec![
            Cell::dim(super::out::short(of("block"))),
            Cell::new(crate::costs::said(one["memory"].as_u64().unwrap_or(0))),
            Cell::dim(of("kind")),
            Cell::new(of("title")),
            Cell::dim(format!("{} programs", one["programs"])),
        ]
    });
    out.table(&rows.collect::<Vec<_>>(), 3);
    if blocks.is_empty() {
        out.line("nothing runs here, or it is not known on this system");
    }
    Ok(())
}

/// `tive undo`: what was closed last here, back in its place.
pub async fn undo(mut bridge: Bridge, words: Words, out: &Out) -> anyhow::Result<()> {
    words.nothing_left("undo")?;
    let made = bridge.ask("undo", json!({})).await?;
    let known = [&made["terminal"], &made["view"], &made["blocks"][0]].into_iter().find_map(Value::as_str);
    let id = known.unwrap_or_default().to_owned();
    out.value(&json!({"id": id, "name": made["name"], "blocks": made["blocks"]}));
    out.line(format!("{} {} is back", out.id(&id), made["name"].as_str().unwrap_or_default()).trim_start());
    Ok(())
}

/// `tive status`: the bridge, and what it holds.
pub async fn status(mut bridge: Bridge, words: Words, out: &Out) -> anyhow::Result<()> {
    words.nothing_left("status")?;
    let said = bridge.ask("status", json!({})).await?;
    out.value(&said);
    let of = |key: &str| said[key].as_str().unwrap_or_default().to_owned();
    let count = |key: &str| said[key].as_u64().unwrap_or_default();
    let rows = vec![
        vec![Cell::dim("bridge"), Cell::new(format!("{} on port {} ({})", of("version"), count("port"), of("owner")))],
        vec![Cell::dim("up"), Cell::new(up(count("uptime")))],
        vec![Cell::dim("folder"), Cell::new(of("folder"))],
        vec![Cell::dim("clients"), Cell::new(count("clients").to_string())],
        vec![Cell::dim("chats"), Cell::new(format!("{}, {} working", count("chats"), count("working")))],
        vec![Cell::dim("terminals"), Cell::new(count("terminals").to_string())],
        vec![Cell::dim("pages"), Cell::new(format!("{}, and {} views", count("pages"), count("views")))],
    ];
    let mut rows = rows;
    if let Some(all) = said["readsAll"].as_bool() {
        let how = match all {
            true => "macOS lets agents and terminals read all of them",
            false => "macOS asks about Desktop, Documents and the like, one by one",
        };
        rows.push(vec![Cell::dim("files"), Cell::new(how)]);
    }
    out.table(&rows, 1);
    Ok(())
}

/// How long, in words.
fn up(seconds: u64) -> String {
    let (days, hours, minutes) = (seconds / 86_400, seconds % 86_400 / 3600, seconds % 3600 / 60);
    match (days, hours, minutes) {
        (0, 0, 0) => "less than a minute".into(),
        (0, 0, minutes) => format!("{minutes} minutes"),
        (0, hours, minutes) => format!("{hours} hours {minutes} minutes"),
        (days, hours, _) => format!("{days} days {hours} hours"),
    }
}

/// `tive report`: what helps to find out what is wrong.
pub async fn report(mut bridge: Bridge, words: Words, out: &Out) -> anyhow::Result<()> {
    words.nothing_left("report")?;
    let said = bridge.ask("report", json!({})).await?;
    out.value(&said);
    out.line(said["text"].as_str().unwrap_or_default());
    Ok(())
}

/// `tive usage`: what is left of the plans, and what chats cost.
pub async fn usage(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let agent = words.option("--agent")?;
    let least = words.number("--left")?;
    words.nothing_left("usage")?;
    let said = bridge.ask("usage", json!({})).await?;
    out.value(&said);
    let now = chrono::Utc::now().timestamp_millis();
    let plans: Vec<tive_core::replica::Plan> = serde_json::from_value(said["plans"].clone()).unwrap_or_default();
    let plans: Vec<_> = plans.into_iter().filter(|plan| agent.as_ref().is_none_or(|id| *id == plan.agent)).collect();
    if plans.is_empty() {
        out.line("no agent said yet how much is left; they do while they work");
    }
    let left = |limit: &tive_core::replica::Limit| ((1. - limit.now(now)) * 100.).round().max(0.) as u64;
    let rows = plans.iter().flat_map(|plan| {
        plan.limits.iter().map(move |limit| {
            let when = limit.starts_over(now).unwrap_or_default();
            vec![
                Cell::new(plan.name.clone()),
                Cell::dim(limit.name.clone()),
                Cell::new(format!("{}% left", left(limit))),
                Cell::dim(when),
            ]
        })
    });
    out.table(&rows.collect::<Vec<_>>(), 3);
    let cost = |span: &str| said["cost"][span]["all"].as_f64().unwrap_or(0.);
    if cost("month") > 0. {
        out.line(&format!(
            "cost: ${:.2} today, ${:.2} in 7 days, ${:.2} in 30 days",
            cost("today"),
            cost("week"),
            cost("month")
        ));
    }
    let lowest = plans.iter().flat_map(|plan| &plan.limits).map(left).min();
    if let Some((least, lowest)) = least.zip(lowest).filter(|(least, lowest)| lowest < &(*least as u64)) {
        anyhow::bail!("only {lowest}% is left, less than {least}%");
    }
    Ok(())
}

/// `tive setup`: tells agents of `tive` that were not started here.
pub async fn setup(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let hooks = words.flag("--hooks");
    let on = match words.0.first().map(String::as_str) {
        None => None,
        Some("add") => Some(true),
        Some("remove") => Some(false),
        Some("status") => None,
        Some(other) => return Err(help::no_such("setup", other)),
    };
    let agents: Vec<_> = words.0.drain(..).skip(1).collect();
    let said = bridge.ask("setup", json!({"agents": agents, "on": on, "hooks": hooks})).await?;
    let all = said["agents"].as_array().cloned().unwrap_or_default();
    out.value(&json!({"agents": all}));
    let rows = all.iter().map(|one| {
        let (state, ink) = match one["state"].as_str().unwrap_or_default() {
            "ready" => ("knows of it", Ink::Good),
            "old" => ("knows of an older one: tive setup add", Ink::Warn),
            "other" => ("has a skill of yours with that name", Ink::Dim),
            _ => ("does not know of it: tive setup add", Ink::Dim),
        };
        let hooks = if one["hooks"] == true { "says in terminals how it stands" } else { "" };
        vec![Cell::new(one["agent"].as_str().unwrap_or_default()), Cell { text: state.into(), ink }, Cell::dim(hooks)]
    });
    out.table(&rows.collect::<Vec<_>>(), 1);
    Ok(())
}

/// `tive logs`: what the bridge itself wrote down.
pub async fn logs(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let lines = words.number("--lines")?.unwrap_or(40);
    words.nothing_left("logs")?;
    let said = bridge.ask("logs", json!({"lines": lines})).await?;
    let all = said["lines"].as_array().cloned().unwrap_or_default();
    out.value(&json!({"lines": all}));
    for line in &all {
        out.line(line.as_str().unwrap_or_default());
    }
    Ok(())
}

/// `tive ids`: what there is here, as an id and a name on each line. For a script
/// or a completion script, which has no room for a table.
pub async fn ids(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let what = words.0.first().cloned().unwrap_or_else(|| "blocks".to_owned());
    words.0.remove(0);
    words.nothing_left("ids")?;
    let all = match &*what {
        "blocks" => bridge.blocks().await?,
        "terminals" => bridge.terminals().await?,
        "plugins" => {
            let all = bridge.ask("plugins", json!({})).await?["plugins"].as_array().cloned().unwrap_or_default();
            all.into_iter()
                .map(|one| {
                    json!({"id": one["id"].as_str().unwrap_or_default().split('@').next(),
                "name": one["name"]})
                })
                .collect()
        }
        "views" => bridge.views().await?,
        "pages" => bridge.pages().await?,
        other => {
            return Err(Failure::new(
                Code::BadRequest,
                format!("ids are of blocks, terminals, plugins, views or pages, not “{other}”"),
            )
            .into());
        }
    };
    let pairs: Vec<Value> = all
        .iter()
        .map(|one| {
            let name = ["title", "name", "address"]
                .iter()
                .find_map(|key| one[*key].as_str().filter(|name| !name.is_empty()))
                .unwrap_or_default();
            // The whole id: it is what a script tells us next time.
            json!({"id": one["id"].as_str().unwrap_or_default(), "name": plain(name), "kind": one["kind"]})
        })
        .collect();
    out.value(&json!({"ids": pairs}));
    for one in &pairs {
        out.line(format!("{}\t{}", one["id"].as_str().unwrap_or_default(), one["name"].as_str().unwrap_or_default()));
    }
    Ok(())
}

/// `tive words TOOL`: what can follow it, for a completion script.
pub fn words(mut words: Words, out: &Out) -> anyhow::Result<()> {
    let tool = words.next("which command")?;
    words.nothing_left("words")?;
    let all = help::actions(&tool);
    ensure!(help::find(&tool).is_some(), "there is no `tive {tool}`");
    out.line(all.join(" "));
    Ok(())
}
