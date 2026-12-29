//! `tive returns`: what comes back after a restart of the computer, and why the
//! rest does not; and `tive again`: a program in a terminal says how it does.

use serde_json::{Value, json};

use super::bridge::Bridge;
use super::help;
use super::out::{Cell, Ink, Out};
use super::words::Words;
use crate::failure::{Code, Failure};

pub async fn run(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let action = if words.0.is_empty() { "list".into() } else { words.0.remove(0) };
    let now = bridge.ask("returns", json!({})).await?;
    let programs = || now["programs"].as_array().cloned().unwrap_or_default();
    let change = match &*action {
        "list" => Value::Null,
        "all" | "still" | "none" => json!({"how": action}),
        "agents" => match &*words.next("on or off")? {
            "on" => json!({"agents": true}),
            "off" => json!({"agents": false}),
            other => return Err(Failure::new(Code::BadRequest, format!("on or off, and not “{other}”")).into()),
        },
        "add" => {
            let line = std::mem::take(&mut words.0).join(" ");
            json!({"programs": programs().into_iter().filter(|one| *one != *line).chain([line.clone().into()]).collect::<Vec<Value>>()})
        }
        "remove" => {
            let line = std::mem::take(&mut words.0).join(" ");
            if !programs().iter().any(|one| *one == *line) {
                return Err(Failure::new(Code::NotFound, format!("“{line}” is not in the list")).into());
            }
            json!({"programs": programs().into_iter().filter(|one| *one != *line).collect::<Vec<_>>()})
        }
        other => return Err(help::no_such("returns", other)),
    };
    words.nothing_left("returns")?;
    let said = if change.is_null() { now } else { bridge.ask("returns_set", change).await? };
    let mut value = said.clone();
    ["type", "id", "sid"].iter().for_each(|key| drop(value.as_object_mut().and_then(|all| all.remove(*key))));
    out.value(&value);
    out.line(match said["how"].as_str() {
        Some("still") => "After a restart of the computer everything is there, but nothing starts by itself.",
        Some("none") => "After a restart of the computer all terminals are gone.",
        _ => "After a restart of the computer this comes back:",
    });
    let empty = Vec::new();
    let rows = said["terminals"].as_array().unwrap_or(&empty).iter().map(|one| {
        let of = |key: &str| one[key].as_str().unwrap_or_default().to_owned();
        let (what, ink) = match &*of("comes") {
            "program" => (of("command"), Ink::Good),
            "shell" => ("a new shell".to_owned(), Ink::Plain),
            "text" => ("only its text".to_owned(), Ink::Plain),
            _ => ("nothing".to_owned(), Ink::Bad),
        };
        vec![
            Cell::dim(super::out::short(&of("id"))),
            Cell::new(of("name")),
            Cell { text: what, ink },
            Cell::dim(of("why")),
        ]
    });
    out.table(&rows.collect::<Vec<_>>(), 3);
    for chat in said["working"].as_array().unwrap_or(&empty) {
        out.line(format!(
            "“{}” works now. It would stop in the middle, and offer to go on.",
            chat["name"].as_str().unwrap_or_default()
        ));
    }
    let listed: Vec<_> = said["programs"].as_array().unwrap_or(&empty).iter().filter_map(Value::as_str).collect();
    if !listed.is_empty() {
        out.line(format!("may start again: {}", listed.join(", ")));
    }
    Ok(())
}

pub async fn again(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let terminal = match words.option("--terminal")? {
        Some(wanted) => bridge.terminal(&wanted).await?,
        None => std::env::var(crate::servers::TERMINAL).ok().filter(|id| !id.is_empty()).ok_or_else(|| {
            Failure::new(Code::BadRequest, "tive again is for programs in a terminal of Tive")
                .with_next("say which one: tive again --terminal ID -- COMMAND")
        })?,
    };
    let command = match words.flag("--never") {
        true => String::new(),
        false => super::line(&words.split_at_task("tive again -- COMMAND")?),
    };
    bridge.ask("terminal_again", json!({"terminal": terminal, "command": command})).await?;
    out.value(&json!({"terminal": terminal, "command": Some(&command).filter(|line| !line.is_empty())}));
    Ok(())
}
