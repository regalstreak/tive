//! The plugins of the user: what they can do, calling a method of one, showing
//! and reading a view of one, and making a first one.

use anyhow::{Context as _, ensure};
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
    if !help::actions("plugin").contains(&&*action) {
        return Err(help::no_such("plugin", &action));
    }
    words.0.remove(0);
    match &*action {
        "guide" => out.line(crate::plugins::GUIDE),
        // One of our own, started by the bridge.
        "own" => {
            let which = words.next("which one")?;
            tokio::task::spawn_blocking(move || crate::plugins::own::run(&which)).await??;
        }
        "list" => {
            let all = bridge.ask("plugins", json!({})).await?["plugins"].as_array().cloned().unwrap_or_default();
            out.value(&json!({"plugins": all}));
            for one in &all {
                let text = |key: &str| plain(one[key].as_str().unwrap_or_default());
                let id = text("id");
                let state = match &*text("state") {
                    "on" => String::new(),
                    "new" => " (the user has not allowed it yet)".into(),
                    "broken" => format!(" (does not work: {})", text("problem")),
                    state => format!(" ({state})"),
                };
                out.line(format!("{}{state}  {}", id.split('@').next().unwrap_or_default(), text("description")));
                let mut rows: Vec<Vec<Cell>> = Vec::new();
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
                    rows.push(vec![
                        Cell::dim(method["name"].as_str().unwrap_or_default()),
                        Cell::new(method["description"].as_str().unwrap_or_default()),
                        Cell::dim(params),
                    ]);
                }
                out.table(&rows, 1);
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
            let id = made["view"].as_str().unwrap_or_default().to_owned();
            out.value(&json!({"id": id}));
            out.line(out.id(&id));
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
                        .with_next("show one with: tive plugin open NAME")
                })?;
            // What was just changed may still be on its way.
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            let said = bridge.ask("view_text", json!({"view": view["id"]})).await?;
            out.value(&json!({"id": view["id"], "text": said["text"]}));
            out.line(said["text"].as_str().unwrap_or_default());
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
            let name = words.rest();
            ensure!(!name.trim().is_empty(), "say what it is called");
            let made = bridge.ask("plugin_new", json!({"name": name, "python": python, "project": project})).await?;
            out.value(&json!({"folder": made["folder"]}));
            out.line(made["folder"].as_str().unwrap_or_default());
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
