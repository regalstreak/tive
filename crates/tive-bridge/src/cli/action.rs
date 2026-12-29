//! `tive action`: whatever one can do in the window, by its name.

use serde_json::{Value, json};

use super::bridge::Bridge;
use super::out::{Cell, Out};
use super::words::Words;
use crate::failure::{Code, Failure};

pub async fn run(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let is_list = words.first().is_none_or(|word| word == "list");
    if !is_list {
        let action = words.rest();
        let said = bridge.ask("action", json!({"action": action})).await?["answer"].take();
        out.value(&said);
        out.line(said["done"].as_str().unwrap_or("done"));
        return Ok(());
    }
    if !words.0.is_empty() {
        words.0.remove(0);
    }
    let about = words.rest().to_lowercase();
    let all = bridge.ask("action", json!({})).await?["answer"]["actions"].take();
    let text = |one: &Value, key: &str| one[key].as_str().unwrap_or_default().to_owned();
    let fits = |one: &&Value| (text(one, "id") + " " + &text(one, "label").to_lowercase()).contains(&about);
    let all: Vec<_> = all.as_array().into_iter().flatten().filter(fits).cloned().collect();
    out.value(&json!(all));
    if all.is_empty() {
        return Err(Failure::new(Code::NotFound, format!("no action is about “{about}”")).into());
    }
    let rows = all.iter().map(|one| {
        let keys = one["keys"].as_array().into_iter().flatten();
        // The usual ones need no word about where they are from.
        let keys = keys.map(|keys| match text(keys, "from") {
            from if from == "usual" => text(keys, "keys"),
            from => format!("{} ({from})", text(keys, "keys")),
        });
        let takes = text(one, "takes");
        let label = if takes.is_empty() { text(one, "label") } else { format!("{}: {takes}", text(one, "label")) };
        vec![Cell::new(text(one, "id")), Cell::dim(label), Cell::new(keys.collect::<Vec<_>>().join(", "))]
    });
    out.table(&rows.collect::<Vec<_>>(), 1);
    Ok(())
}
