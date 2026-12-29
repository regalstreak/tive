//! `tive app`: who is connected, and asking one of them to show something; and
//! `tive guest`: the apps of others that the user lets in.

use serde_json::{Value, json};

use super::bridge::Bridge;
use super::help;
use super::out::{Cell, Out};
use super::words::Words;

pub async fn run(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let action = if words.0.is_empty() { "list".into() } else { words.0.remove(0) };
    let ask = match &*action {
        "list" => {
            words.nothing_left("app")?;
            let all = bridge.ask("clients", json!({})).await?["clients"].take();
            out.value(&json!({"apps": all}));
            let empty = Vec::new();
            let all = all.as_array().unwrap_or(&empty);
            let rows = all.iter().map(|one| {
                let of = |key: &str| one[key].as_str().unwrap_or_default().to_owned();
                let all = |key: &str| {
                    let all = one[key].as_array().into_iter().flatten().filter_map(Value::as_str);
                    all.collect::<Vec<_>>().join(", ")
                };
                let lacks = Some(all("lacks")).filter(|lacks| !lacks.is_empty());
                let lacks = lacks.map(|lacks| format!("older: lacks {lacks}")).unwrap_or_default();
                vec![
                    Cell::new(of("name")),
                    Cell::dim(of("kind")),
                    Cell::dim(of("version")),
                    Cell::new(all("does")),
                    Cell::dim(lacks),
                ]
            });
            out.table(&rows.collect::<Vec<_>>(), 0);
            if all.is_empty() {
                out.line("no app is connected");
            }
            return Ok(());
        }
        "show" => json!({"block": words.next_two("which app", "which block")?}),
        "open" => json!({"what": words.next_two("which app", "a file or an address")?}),
        "tell" => {
            let device = words.next("which app")?;
            json!({"text": [device, words.rest()]})
        }
        other => return Err(help::no_such("app", other)),
    };
    let (key, said) = ask
        .as_object()
        .and_then(|all| all.iter().next())
        .map(|(key, said)| (key.clone(), said.clone()))
        .unwrap_or_default();
    let (device, mut what) = (said[0].clone(), said[1].clone());
    // The app does not know where the command was run.
    if action == "open"
        && let Some(path) = what.as_str().filter(|what| !what.contains("://"))
    {
        what = json!(std::path::absolute(path)?);
    }
    let mut fields = json!({"device": device, "do": action});
    fields[key.as_str()] = what;
    let told = bridge.ask("device_ask", fields).await?;
    out.value(&json!({"device": told["device"]}));
    out.line(format!("{} was asked", told["device"].as_str().unwrap_or_default()));
    Ok(())
}

pub async fn guest(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let action = if words.0.is_empty() { "list".into() } else { words.0.remove(0) };
    let said = match &*action {
        "list" => bridge.ask("guests", json!({})).await?,
        "add" => {
            let (page, acts) = (words.option("--page")?, words.flag("--acts"));
            let project = words.flag("--project");
            let name = words.rest();
            bridge.ask("guest_add", json!({"name": name, "page": page, "acts": acts, "project": project})).await?
        }
        "remove" => bridge.ask("guest_remove", json!({"guest": words.rest()})).await?,
        other => return Err(help::no_such("guest", other)),
    };
    out.value(&json!({"guests": said["guests"], "added": said["added"], "key": said["key"]}));
    if let Some(key) = said["key"].as_str() {
        out.line(format!("its key, which is not shown again: {key}"));
        if let Some(folder) = said["added"]["folder"].as_str() {
            out.line(format!("it speaks MCP, for {folder} alone: http://127.0.0.1:{}/mcp", said["port"]));
            out.line("with the header Authorization: Bearer KEY. From elsewhere, lead a tunnel of yours there");
            return Ok(());
        }
        out.line(format!("it connects to ws://127.0.0.1:{}/ws?token=KEY", said["port"]));
        return Ok(());
    }
    let empty = Vec::new();
    let rows = said["guests"].as_array().unwrap_or(&empty).iter().map(|guest| {
        vec![
            Cell::dim(guest["id"].as_str().unwrap_or_default()),
            Cell::new(guest["name"].as_str().unwrap_or_default()),
            Cell::new(if guest["acts"] == true { "looks and acts" } else { "only looks" }),
            Cell::dim(guest["page"].as_str().or(guest["folder"].as_str()).unwrap_or_default()),
        ]
    });
    let rows: Vec<_> = rows.collect();
    out.table(&rows, 1);
    if rows.is_empty() {
        out.line("no app of others may come in; tive guest add NAME lets one in");
    }
    Ok(())
}
