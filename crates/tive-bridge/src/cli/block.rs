//! `tive block`: the tabs and the blocks of a project, from the command line.
//! The change is made in the bridge, so it works whether or not an app is open,
//! and every device follows. An agent may only arrange the project it works in.

use anyhow::{Context as _, bail, ensure};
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

pub async fn run(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let action = words.next("what to do")?;
    let mut fields = json!({"op": action});
    match &*action {
        "list" => {}
        "open" | "move" => {
            fields["block"] = words.next("which block")?.into();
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
        "fill" | "focus" | "close" => {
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
        other => return Err(help::no_such("block", other)),
    }
    words.nothing_left("block help")?;
    answer(&mut bridge, fields, out).await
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
    let blocks = &frame["blocks"];
    let tabs = blocks["tabs"].as_array().cloned().unwrap_or_default();
    for (ix, tab) in tabs.iter().enumerate() {
        let name = tab["name"].as_str().unwrap_or_default();
        let what = tab["blocks"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let what: Vec<_> = what.collect();
        out.line(format!(
            "{ix}: {}{}",
            if name.is_empty() { String::new() } else { format!("{name}: ") },
            what.join(", ")
        ));
    }
    if let Some(stacks) = blocks["stacks"].as_array() {
        for stack in stacks.iter().filter(|stack| stack["layer"].is_number()) {
            out.line(format!("floating: {}", stack["shown"].as_str().unwrap_or_default()));
        }
    }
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
