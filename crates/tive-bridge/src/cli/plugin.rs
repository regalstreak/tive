//! The plugins of the user: what they can do, calling a method of one, showing
//! and reading a view of one, and making a first one.

use anyhow::{Context as _, ensure};
use base64::Engine as _;
use serde_json::{Value, json};

use super::bridge::{Bridge, pick, plain};
use super::out::{Cell, Out};
use super::words::Words;
use super::{help, json_of};
use crate::failure::{Code, Failure};

pub async fn run(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let Some(action) = words.0.first().cloned() else {
        let their = help::actions("plugin").join(", ");
        let why = Failure::new(Code::BadRequest, format!("say which: {their}"));
        return Err(why.with_next("tive help plugin says what each one is").into());
    };
    let asks = |word: &str| matches!(word, "help" | "--help" | "-h" | "?");
    if asks(&action) {
        out.line(help::on("plugin"));
        return Ok(());
    }
    if action != "list" && !help::actions("plugin").contains(&&*action) {
        return Err(help::no_such("plugin", &action));
    }
    words.0.remove(0);
    let action = if action == "list" { "kinds".to_owned() } else { action };
    match &*action {
        "guide" => out.line(crate::plugins::GUIDE),
        // One of our own, started by the bridge.
        "own" => {
            let which = words.next("which one")?;
            tokio::task::spawn_blocking(move || crate::plugins::own::run(&which)).await??;
        }
        "kinds" => {
            let all = bridge.ask("plugins", json!({})).await?["plugins"].as_array().cloned().unwrap_or_default();
            out.value(&json!({"plugins": all}));
            for one in &all {
                let text = |key: &str| plain(one[key].as_str().unwrap_or_default());
                let id = text("id");
                let state = match &*text("state") {
                    "on" => String::new(),
                    "new" => format!(" (the user has not allowed it yet. {})", text("asks")),
                    "broken" => format!(" (does not work: {})", text("problem")),
                    state => format!(" ({state})"),
                };
                out.line(format!("{}{state}  {}", id.split('@').next().unwrap_or_default(), text("description")));
                for method in one["methods"].as_array().into_iter().flatten() {
                    let params = method["params"].as_object().map(|params| {
                        params
                            .iter()
                            .map(|(name, about)| format!("{name}: {}", about.as_str().unwrap_or_default()))
                            .collect::<Vec<_>>()
                            .join("; ")
                    });
                    let params = params
                        .filter(|params| !params.is_empty())
                        .map(|params| format!("({params})"))
                        .unwrap_or_default();
                    // Whole, as agents read this to know what they can call.
                    let about = plain(method["description"].as_str().unwrap_or_default());
                    let said = format!("  {}  {about}  {params}", plain(method["name"].as_str().unwrap_or_default()));
                    out.line(said.trim_end());
                }
            }
        }
        "call" => {
            let (name, method) = (words.next("which plugin")?, words.next("which method")?);
            let view = words.option("--view")?;
            let params = json_of(words.0.first().cloned())?;
            let answer = bridge
                .ask("plugin_call", json!({"plugin": name, "method": method, "params": params, "view": view}))
                .await?;
            out.value(&json!({"result": answer["result"]}));
            match &answer["result"] {
                Value::String(text) => out.line(plain(text)),
                Value::Null => out.line("Done"),
                other => out.line(serde_json::to_string_pretty(other)?),
            }
        }
        "open" => {
            let name = words.next("which plugin")?;
            let view = words.0.first().filter(|word| !word.starts_with(['{', '['])).cloned();
            if view.is_some() {
                words.0.remove(0);
            }
            let key = words.option("--key")?;
            let params = json_of(words.0.first().cloned())?;
            let made = bridge
                .ask(
                    "view_open",
                    json!({"plugin": name, "name": view, "params": params, "show": true,
                    "key": key}),
                )
                .await?;
            let id = made["view"].as_str().or(made["terminal"].as_str()).unwrap_or_default().to_owned();
            out.value(&json!({"id": id, "waits": made["waits"]}));
            out.line(out.id(&id));
            // Beside the id, which a script may read.
            if let Some(why) = made["waits"].as_str().filter(|_| !out.json) {
                eprintln!("{name} is open, but shows nothing: {why}");
            }
        }
        "look" => {
            let wanted = words.next("which one")?;
            let views = bridge.views().await?;
            let folder = bridge.ask("project", json!({})).await?["folder"].clone();
            let is_it = |view: &&Value| {
                let plugin = view["plugin"].as_str().unwrap_or_default().split('@').next().unwrap_or_default();
                view["id"].as_str().is_some_and(|id| id.starts_with(&wanted))
                    || (plugin.eq_ignore_ascii_case(&wanted) && view["folder"] == folder)
            };
            let view = views
                .iter()
                .rfind(is_it)
                .or_else(|| pick(&views, &wanted, "view").ok())
                .with_context(|| format!("no view of “{wanted}” is open here"))
                .map_err(|_| {
                    crate::failure::Failure::new(Code::NotFound, format!("no view of “{wanted}” is open here"))
                        .with_next("show one with: tive block open NAME")
                })?;
            // What was just changed may still be on its way.
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            let said = bridge.ask("view_text", json!({"view": view["id"]})).await?;
            out.value(&json!({"id": view["id"], "text": said["text"]}));
            out.line(said["text"].as_str().unwrap_or_default());
        }
        // --- those of others ---
        "find" => {
            let wanted = words.rest().to_lowercase();
            let there = bridge.ask("plugin_gallery", json!({"now": true})).await?;
            let is_it = |one: &&Value| {
                let said = ["id", "name", "description", "by"].map(|key| one[key].as_str().unwrap_or_default());
                wanted.split_whitespace().all(|word| said.iter().any(|said| said.to_lowercase().contains(word)))
            };
            let found: Vec<_> = there["plugins"].as_array().into_iter().flatten().filter(is_it).cloned().collect();
            out.value(&json!({"plugins": found}));
            for one in &found {
                let of = |key: &str| plain(one[key].as_str().unwrap_or_default());
                let there = if one["there"] == true { "  (you have it)" } else { "" };
                let from = if of("from").is_empty() { "Tive".to_owned() } else { of("from") };
                out.line(format!("{}  {}  ·  {from}{there}", of("id"), of("description")));
            }
            if found.is_empty() {
                out.line("Nothing of the kind. One from elsewhere: tive block add ADDRESS");
            }
        }
        "add" => {
            let (path, name) = (words.option("--path")?, words.option("--as")?);
            let from = words.next("where it is: an address, a folder, an archive, or a name from `tive block find`")?;
            let there = bridge.ask("plugin_gallery", json!({})).await?;
            let is_known = there["plugins"].as_array().into_iter().flatten().any(|one| one["id"] == *from);
            if is_known && path.is_none() && name.is_none() {
                let is_agent = std::env::var("TIVE_CHAT").is_ok_and(|chat| !chat.is_empty());
                bridge.ask("plugin_get", json!({"plugin": from, "asks": is_agent})).await?;
                out.value(&json!({"plugin": from}));
                if is_agent {
                    out.line(format!("Got {from}. It does not run until the user allows it, in Tive. Show it with: tive block open {from}"));
                    return Ok(());
                }
                out.line(format!("Got {from}. Show it with: tive block open {from}"));
                return Ok(());
            }
            // Of the folder one is in, which the bridge does not know.
            let whole = if cfg!(windows) { std::path::absolute(&from) } else { std::fs::canonicalize(&from) };
            let here = whole.ok().filter(|here| here.exists());
            let from = here.map_or(from, |here| here.to_string_lossy().into_owned());
            let made = bridge.ask("plugin_add", json!({"from": from, "path": path, "as": name})).await?;
            out.value(&made);
            let of = |key: &str| plain(made[key].as_str().unwrap_or_default());
            out.line(format!("Added {} as {}. {}", of("name"), of("plugin"), of("asks")));
            out.line("It does not run until the user allows it, in Tive.");
        }
        "update" => {
            let anyway = words.flag("--anyway");
            let mut names: Vec<_> = words.0.drain(..).collect();
            if names.is_empty() {
                bridge.ask("plugin_gallery", json!({"now": true})).await?;
                let all = bridge.ask("plugins", json!({})).await?;
                let newer = all["plugins"].as_array().into_iter().flatten().filter(|one| one["newer"] == true);
                names = newer.filter_map(|one| Some(one["id"].as_str()?.to_owned())).collect();
                if names.is_empty() {
                    out.line("All blocks are the newest there are");
                }
            }
            let (mut done, mut failed) = (Vec::new(), None);
            for name in names {
                match bridge.ask("plugin_update", json!({"plugin": name, "anyway": anyway})).await {
                    Ok(told) if told["new"] == true => {
                        out.line(format!("{name} is the newest now. Back to the one before: tive block back {name}"));
                        done.push(name);
                    }
                    Ok(_) => out.line(format!("{name} is the newest already")),
                    // The others can still be done.
                    Err(why) => {
                        eprintln!("{name}: {why:#}");
                        failed = Some(
                            Failure::new(Code::BadRequest, format!("{name} was not updated"))
                                .with_next("with --anyway it is, and `tive block back` brings back what you have now"),
                        );
                    }
                }
            }
            out.value(&json!({"updated": done}));
            if let Some(failed) = failed {
                return Err(failed.into());
            }
        }
        "back" => {
            let name = words.next("which block")?;
            bridge.ask("plugin_back", json!({"plugin": name})).await?;
            out.line(format!("{name} is as it was before. The same again undoes this"));
        }
        "remove" => {
            let name = words.next("which block")?;
            bridge.ask("plugin_remove", json!({"plugin": name})).await?;
            out.line(format!("{name} is in the trash. What it kept is still there"));
        }
        "pack" => {
            let to = words.option("--to")?;
            let to = to.map(|to| std::path::absolute(&to).map_or(to, |to| to.to_string_lossy().into_owned()));
            let name = words.next("which block")?;
            let made = bridge.ask("plugin_pack", json!({"plugin": name, "to": to})).await?;
            out.value(&json!({"path": made["path"]}));
            out.line(made["path"].as_str().unwrap_or_default());
        }
        "lists" => {
            let (add, remove) = (words.option("--add")?, words.option("--remove")?);
            let told = bridge.ask("plugin_list", json!({"add": add, "remove": remove})).await?;
            out.value(&json!({"lists": told["lists"]}));
            let lists: Vec<_> = told["lists"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            lists.iter().for_each(|list| out.line(plain(list)));
            if lists.is_empty() {
                out.line("None. Whoever keeps one tells you its address: tive block lists --add ADDRESS");
            }
        }
        "log" => {
            let all = words.flag("--all");
            let name = words.next("which plugin")?;
            let text = bridge.ask("plugin_log", json!({"plugin": name, "all": all})).await?;
            let text = plain(text["text"].as_str().unwrap_or_default());
            out.value(&json!({"text": text}));
            out.line(if text.is_empty() { "Nothing yet" } else { &text });
        }
        "new" => {
            let (python, project) = (words.flag("--python"), words.flag("--project"));
            let (terminal, icon) = (words.option("--terminal")?, words.option("--icon")?);
            let name = words.rest();
            ensure!(!name.trim().is_empty(), "say what it is called");
            let made = bridge
                .ask(
                    "plugin_new",
                    json!({"name": name, "python": python, "project": project, "terminal": terminal, "icon": icon}),
                )
                .await?;
            out.value(&json!({"folder": made["folder"]}));
            out.line(made["folder"].as_str().unwrap_or_default());
        }
        "health" => {
            let said = bridge.ask("plugin_health", json!({"plugin": words.0.first()})).await?;
            out.value(&json!({"plugins": said["plugins"]}));
            let mut rows: Vec<Vec<Cell>> = Vec::new();
            let all = said["plugins"].as_array().into_iter().flatten();
            for one in all.filter(|one| one["state"] == "on") {
                let number = |key: &str| one[key].as_u64().unwrap_or_default();
                let runs = if one["runs"].is_null() { "rests" } else { "runs" };
                rows.push(vec![
                    Cell::new(one["id"].as_str().unwrap_or_default().split('@').next().unwrap_or_default()),
                    Cell::dim(runs),
                    Cell::dim(if number("memory") > 0 {
                        format!("{} MB", number("memory") >> 20)
                    } else {
                        String::new()
                    }),
                    Cell::dim(if number("slowest") > 0 {
                        format!("slowest {} ms", number("slowest"))
                    } else {
                        String::new()
                    }),
                    Cell::new(match one["wrong"].as_array().map(Vec::len) {
                        None | Some(0) => String::new(),
                        Some(count) => format!("{count} wrong; see: tive block check"),
                    }),
                ]);
            }
            out.table(&rows, 4);
        }
        "check" => {
            let name = words.next("which plugin")?;
            let params = json_of(words.0.first().cloned())?;
            let said = bridge.ask("plugin_check", json!({"plugin": name, "params": params})).await?;
            let health = &said["health"];
            out.value(&json!({"check": health}));
            let mut wrong = 0;
            for view in health["views"].as_array().into_iter().flatten() {
                let kind = if view["wide"] == true { "wide" } else { "narrow" };
                let shows = view["shows"].as_str().unwrap_or_default();
                let why = view["wrong"].as_str().map(plain);
                wrong += usize::from(why.is_some());
                let says = why.unwrap_or_else(|| format!("{} lines after {} ms", shows.lines().count(), view["after"]));
                out.line(format!("{} {kind}: {says}", view["view"].as_str().unwrap_or_default()));
            }
            for why in health["wrong"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                wrong += 1;
                out.line(format!("- {}", plain(why)));
            }
            if wrong > 0 {
                return Err(Failure::new(Code::Failed, format!("{wrong} wrong")).into());
            }
            out.line("Nothing is wrong. See how it looks: tive block picture");
        }
        "picture" => {
            let asked = |words: &mut Words, one: &str, other: &str| match (words.flag(one), words.flag(other)) {
                (true, false) => vec![true],
                (false, true) => vec![false],
                _ => vec![true, false],
            };
            let (wides, darks) = (asked(&mut words, "--wide", "--phone"), asked(&mut words, "--dark", "--light"));
            let folder = words.option("--to")?.map_or_else(std::env::temp_dir, std::path::PathBuf::from);
            let name = words.next("which plugin")?;
            let view = words.0.first().filter(|word| !word.starts_with(['{', '['])).cloned();
            if view.is_some() {
                words.0.remove(0);
            }
            let params = json_of(words.0.first().cloned())?;
            // As it is on screen, if it is; or as it would be.
            let views = bridge.views().await?;
            let here = bridge.ask("project", json!({})).await?["folder"].clone();
            let is_it = |one: &&Value| {
                let plugin = one["plugin"].as_str().unwrap_or_default().split('@').next().unwrap_or_default();
                let is_named = view.as_ref().is_none_or(|view| one["name"] == **view);
                one["id"].as_str() == Some(&*name)
                    || (plugin.eq_ignore_ascii_case(&name) && one["folder"] == here && is_named && params.is_null())
            };
            let open = views.iter().rfind(is_it).map(|one| one["id"].clone());
            let mut made = Vec::new();
            for wide in &wides {
                for dark in &darks {
                    let ask = json!({"plugin": name, "name": view, "params": params, "view": open, "wide": wide, "dark": dark});
                    let answer = bridge.ask("plugin_picture", ask).await?;
                    let data = base64::engine::general_purpose::STANDARD
                        .decode(answer["data"].as_str().unwrap_or_default())?;
                    let kind = (if *wide { "wide" } else { "phone" }, if *dark { "dark" } else { "light" });
                    let plain: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
                    let path = folder.join(format!("tive-{plain}-{}-{}.png", kind.0, kind.1));
                    std::fs::write(&path, data).with_context(|| format!("could not write {}", path.display()))?;
                    out.line(path.display().to_string());
                    made.push(json!({"path": path, "wide": wide, "dark": dark}));
                }
            }
            out.value(&json!({"pictures": made}));
        }
        "state" => {
            let name = words.next("which plugin")?;
            let one = words.0.first().cloned();
            let said = bridge.ask("plugin_shared", json!({"plugin": name, "name": one})).await?;
            out.value(&json!({"values": said["values"], "undo": said["undo"], "redo": said["redo"]}));
            match one {
                Some(one) => out.line(serde_json::to_string_pretty(&said["values"][&one])?),
                None if said["values"].as_object().is_none_or(|all| all.is_empty()) => {
                    out.line("Its blocks share nothing here");
                }
                None => out.line(serde_json::to_string_pretty(&said["values"])?),
            }
        }
        "set" => {
            let (name, key) = (words.next("which plugin")?, words.next("which value")?);
            let value = words.next("what it is to be, as JSON")?;
            let value: Value = serde_json::from_str(&value).map_err(|why| {
                Failure::new(Code::BadRequest, format!("that is not JSON: {why}"))
                    .with_next("a text needs quotes of its own, as in: '\"Fix the login\"'")
            })?;
            let said = bridge.ask("plugin_share", json!({"plugin": name, "set": {&*key: value}})).await?;
            out.value(&json!({"values": said["values"]}));
            out.line("Done");
        }
        "undo" => {
            let redo = words.flag("--redo");
            let name = words.next("which plugin")?;
            let said = bridge.ask("plugin_undo", json!({"plugin": name, "redo": redo})).await?;
            out.value(&json!({"values": said["values"]}));
            let names: Vec<_> = said["values"].as_object().into_iter().flatten().map(|(name, _)| &**name).collect();
            out.line(format!("{} {}", if redo { "Did again:" } else { "Undone:" }, names.join(", ")));
        }
        "restart" => {
            let name = words.next("which plugin")?;
            bridge.ask("plugin_restart", json!({"plugin": name})).await?;
            out.value(&json!({"plugin": name, "restarted": true}));
            out.line("Restarted.");
        }
        _ => return Err(help::no_such("plugin", &action)),
    }
    Ok(())
}
