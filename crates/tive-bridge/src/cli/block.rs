//! `tive block`: the tabs and the blocks of a project, from the command line.
//! The change is made in the bridge, so it works whether or not an app is open,
//! and every device follows. An agent may only arrange the project it works in.

use anyhow::{Context as _, ensure};
use serde_json::{Value, json};

use super::bridge::Bridge;
use super::out::Out;
use super::{Words, help};

/// Turns `--edge`, `--beside`, `--with` and `--float` into what the bridge wants.
fn spot(words: &mut Words, fields: &mut Value) -> anyhow::Result<()> {
    let side = words.option("--side")?.unwrap_or_else(|| "right".into());
    if words.flag("--float") {
        fields["at"] = "float".into();
    } else if words.flag("--edge") {
        fields["at"] = "edge".into();
    } else if let Some(anchor) = words.option("--with")? {
        fields["at"] = "with".into();
        fields["anchor"] = anchor.into();
    } else if let Some(anchor) = words.option("--beside")? {
        fields["at"] = "beside".into();
        fields["anchor"] = anchor.into();
    }
    fields["side"] = side.into();
    Ok(())
}

/// Those that are there without anyone making them.
const BUILT_IN: [&str; 7] = ["files", "changes", "pull", "browser", "terminal", "plugins", "chats"];

pub async fn run(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let action = words.next("what to do")?;
    let mut fields = json!({"op": action});
    match &*action {
        "list" => {}
        "open" | "move" => {
            let block = words.next("which block")?;
            // One of the user's own kinds, by its name.
            if action == "open"
                && bridge.ask("plugins", json!({})).await?["plugins"].as_array().is_some_and(|all| {
                    let is_it = |one: &Value| one["id"].as_str().and_then(|id| id.split('@').next()) == Some(&*block);
                    !BUILT_IN.contains(&&*block) && all.iter().any(is_it)
                })
            {
                words.0.splice(0..0, [action, block]);
                return super::plugin::run(bridge, words, out).await;
            }
            fields["block"] = block.into();
            spot(&mut words, &mut fields)?;
        }
        "split" => {
            fields["block"] = words.next("which block")?.into();
            fields["side"] = words.option("--side")?.unwrap_or_else(|| "right".into()).into();
            if let Some(anchor) = words.option("--anchor")? {
                fields["anchor"] = anchor.into();
            }
        }
        "float" => {
            fields["block"] = words.next("which block")?.into();
            if let Some(bounds) = words.option("--bounds")? {
                let numbers: Vec<f64> = bounds.split(',').filter_map(|n| n.trim().parse().ok()).collect();
                ensure!(numbers.len() == 4, "--bounds wants four numbers: X,Y,W,H");
                fields["bounds"] = json!(numbers);
            }
        }
        "even" | "all-small" => fields["op"] = action.replace('-', "_").into(),
        "fill" | "focus" | "close" | "front" | "back" | "small" | "only" => {
            fields["block"] = words.next("which block")?.into();
        }
        "swap" => {
            fields["block"] = words.next("which block")?.into();
            fields["other"] = words.next("which other block")?.into();
        }
        "resize" => {
            fields["block"] = words.next("which block")?.into();
            let part: f64 = words.next("how much of the split")?.parse().context("a number from 0.1 to 0.9")?;
            ensure!((0.05..=0.95).contains(&part), "that is not a part of a split (0.1 to 0.9)");
            fields["part"] = part.into();
        }
        "tab" => return tab(&mut bridge, words, out).await,
        "save" | "use" | "forget" | "saved" => return saved(&mut bridge, &action, words, out).await,
        other => return Err(help::no_such("block", other)),
    }
    words.nothing_left("block help")?;
    answer(&mut bridge, fields, out).await
}

/// Tabs to use again: `save NAME`, `use NAME`, `forget NAME`, and `saved`, which lists them.
async fn saved(bridge: &mut Bridge, action: &str, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let kind = match action {
        "save" => "tab_save",
        "use" => "tab_use",
        "forget" => "tab_forget",
        _ => "saved_tabs",
    };
    let name = if action == "saved" { String::new() } else { words.next("its name")? };
    words.nothing_left("block help")?;
    let said = bridge.ask(kind, json!({"name": name})).await?;
    if out.json {
        out.value(&said["tabs"]);
        return Ok(());
    }
    let all = said["tabs"].as_array().cloned().unwrap_or_default();
    if all.is_empty() {
        out.line("nothing is saved; tive block save NAME keeps the tab in front");
    }
    for tab in &all {
        let runs: Vec<_> = tab["runs"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let runs = if runs.is_empty() { String::new() } else { format!("  runs {}", runs.join(", ")) };
        out.line(format!("{}  {} blocks{runs}", tab["name"].as_str().unwrap_or_default(), tab["blocks"]));
    }
    Ok(())
}

async fn tab(bridge: &mut Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let action = words.next("new, show, close, name or move")?;
    let mut fields = json!({"op": match &*action {
        "new" => "tab_new",
        "show" => "tab_show",
        "close" => "tab_close",
        "name" => "tab_name",
        "move" => "tab_move",
        "move-block" => "move_to_tab",
        other => return Err(help::no_such("block", other)),
    }});
    if action == "move-block" {
        fields["block"] = words.next("which block")?.into();
        let to: u64 = words.option("--to")?.context("say --to N")?.parse()?;
        fields["at"] = to.into();
    } else if matches!(&*action, "show" | "close") {
        fields["at"] = words.next("which tab")?.parse::<u64>()?.into();
    } else if action == "name" {
        fields["at"] = words.next("which tab")?.parse::<u64>()?.into();
        fields["name"] = words.next("what to call it")?.into();
    } else if action == "move" {
        fields["from"] = words.next("from which tab")?.parse::<u64>()?.into();
        fields["at"] = words.next("to which tab")?.parse::<u64>()?.into();
    }
    if let Some(name) = words.option("--name")? {
        fields["name"] = name.into();
    }
    words.nothing_left("block help")?;
    answer(bridge, fields, out).await
}

async fn answer(bridge: &mut Bridge, fields: Value, out: &Out) -> anyhow::Result<()> {
    let frame = bridge.ask("layout_op", fields).await?;
    if out.json {
        out.value(&frame["blocks"]);
        return Ok(());
    }
    let (blocks, names) = (&frame["blocks"], &frame["names"]);
    // As it can be typed again, and what it is called.
    let said = |id: &Value| {
        let id = id.as_str().unwrap_or_default();
        let name = names[id].as_str().unwrap_or_default();
        match id.split_once(':') {
            Some(("chat", _)) => "chat".to_owned(),
            Some((_, rest)) => format!("{} {name}", super::out::short(rest)).trim().to_owned(),
            None => id.to_owned(),
        }
    };
    let empty = Vec::new();
    for (ix, tab) in blocks["tabs"].as_array().unwrap_or(&empty).iter().enumerate() {
        let mark = if blocks["active"] == ix { "*" } else { " " };
        let name = tab["name"].as_str().filter(|name| !name.is_empty()).map(|name| format!("{name}: "));
        let all: Vec<_> = tab["blocks"].as_array().unwrap_or(&empty).iter().map(said).collect();
        let all = if all.is_empty() { "(empty)".into() } else { all.join(", ") };
        out.line(format!("{mark} {ix}  {}{all}", name.unwrap_or_default()));
    }
    let floats = blocks["stacks"].as_array().unwrap_or(&empty).iter().filter(|stack| stack["layer"].is_number());
    floats.for_each(|stack| out.line(format!("floating: {}", said(&stack["shown"]))));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spot_comes_out_of_the_words() {
        let mut words = Words(["files", "--side", "left"].map(str::to_owned).to_vec());
        let mut fields = json!({"op": "open"});
        spot(&mut words, &mut fields).unwrap();
        assert_eq!(
            (&words.0[..], &fields["side"], &fields["at"]),
            (&["files".to_owned()][..], &json!("left"), &json!(null))
        );
    }
}
