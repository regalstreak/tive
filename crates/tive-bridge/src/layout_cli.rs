//! `tive block`: the tabs and the blocks of a project, from the command line.
//! The change is made in the bridge, so it works whether or not an app is open,
//! and every device follows. An agent may only arrange the project it works in.

use anyhow::{Context as _, ensure};
use serde_json::{Value, json};

use crate::cli::Bridge;

const HELP: &str = "\
tive block: where the blocks of this project are

  tive block list [--json]                  what there is, and where
  tive block open BLOCK [--edge SIDE | --beside BLOCK [--side SIDE] | --with BLOCK | --float]
  tive block move BLOCK ...                 the same, for one that is already there
  tive block split BLOCK [--anchor BLOCK] [--side SIDE]
  tive block float BLOCK [--bounds X,Y,W,H] above the others, in fractions of the window
  tive block fill BLOCK                     all of the window, or back beside the others
  tive block focus BLOCK                    its tab and stack in front
  tive block swap BLOCK OTHER               the two change places
  tive block resize BLOCK PART              how much of its split it gets, 0.1 to 0.9
  tive block close BLOCK

  tive block tab new [--name NAME]          another tab, after this one
  tive block tab show N | close N | name N NAME | move FROM TO
  tive block tab move-block BLOCK --to N

SIDE is left, right, top or bottom. BLOCK is as in `tive list`: files, terminal,
browser, changes, plugins, a view, a terminal ID or a page ID. The project is that
of the chat, or else of the current folder.";

/// Whether `--name` was said, taking it out of the words.
fn flag(words: &mut Vec<String>, name: &str) -> bool {
    let at = words.iter().position(|word| word == name);
    at.map(|at| words.remove(at)).is_some()
}

fn option(words: &mut Vec<String>, name: &str) -> anyhow::Result<Option<String>> {
    let Some(at) = words.iter().position(|word| word == name) else { return Ok(None) };
    ensure!(at + 1 < words.len(), "{name} needs something after it");
    words.remove(at);
    Ok(Some(words.remove(at)))
}

fn one(words: &mut Vec<String>, what: &str) -> anyhow::Result<String> {
    ensure!(!words.is_empty(), "say {what}; see: tive block help");
    Ok(words.remove(0))
}

/// Turns `--edge`, `--beside`, `--with` and `--float` into what the bridge wants.
fn spot(words: &mut Vec<String>, fields: &mut Value) -> anyhow::Result<()> {
    let side = option(words, "--side")?.unwrap_or_else(|| "right".into());
    if flag(words, "--float") {
        fields["at"] = "float".into();
    } else if flag(words, "--edge") {
        fields["at"] = "edge".into();
    } else if let Some(anchor) = option(words, "--with")? {
        fields["at"] = "with".into();
        fields["anchor"] = anchor.into();
    } else if let Some(anchor) = option(words, "--beside")? {
        fields["at"] = "beside".into();
        fields["anchor"] = anchor.into();
    }
    fields["side"] = side.into();
    Ok(())
}

pub async fn run(mut bridge: Bridge, words: Vec<String>) -> anyhow::Result<()> {
    let mut words = words;
    let action = words.first().cloned().unwrap_or_default();
    if action.is_empty() || action == "help" || action == "--help" {
        println!("{HELP}");
        return Ok(());
    }
    words.remove(0);
    let as_json = flag(&mut words, "--json");
    let mut fields = json!({"op": action});
    match &*action {
        "list" => {}
        "open" | "move" => {
            fields["block"] = one(&mut words, "which block")?.into();
            spot(&mut words, &mut fields)?;
        }
        "split" => {
            fields["block"] = one(&mut words, "which block")?.into();
            fields["side"] = option(&mut words, "--side")?.unwrap_or_else(|| "right".into()).into();
            if let Some(anchor) = option(&mut words, "--anchor")? {
                fields["anchor"] = anchor.into();
            }
        }
        "float" => {
            fields["block"] = one(&mut words, "which block")?.into();
            if let Some(bounds) = option(&mut words, "--bounds")? {
                let numbers: Vec<f64> = bounds.split(',').filter_map(|n| n.trim().parse().ok()).collect();
                ensure!(numbers.len() == 4, "--bounds wants four numbers: X,Y,W,H");
                fields["bounds"] = json!(numbers);
            }
        }
        "fill" | "focus" | "close" => {
            fields["block"] = one(&mut words, "which block")?.into();
        }
        "swap" => {
            fields["block"] = one(&mut words, "which block")?.into();
            fields["other"] = one(&mut words, "which other block")?.into();
        }
        "resize" => {
            fields["block"] = one(&mut words, "which block")?.into();
            let part: f64 = one(&mut words, "how much of the split")?.parse().context("a number from 0.1 to 0.9")?;
            ensure!((0.05..=0.95).contains(&part), "that is not a part of a split (0.1 to 0.9)");
            fields["part"] = part.into();
        }
        "tab" => return tab(&mut bridge, words, as_json).await,
        other => anyhow::bail!("no idea what “{other}” means; see: tive block help"),
    }
    ensure!(words.is_empty(), "no idea what {} means; see: tive block help", words[0]);
    answer(&mut bridge, fields, as_json).await
}

async fn tab(bridge: &mut Bridge, mut words: Vec<String>, as_json: bool) -> anyhow::Result<()> {
    let action = one(&mut words, "new, show, close, name or move")?;
    let mut fields = json!({"op": match &*action {
        "new" => "tab_new",
        "show" => "tab_show",
        "close" => "tab_close",
        "name" => "tab_name",
        "move" => "tab_move",
        "move-block" => "move_to_tab",
        other => anyhow::bail!("no idea what “{other}” means; see: tive block help"),
    }});
    if action == "move-block" {
        fields["block"] = one(&mut words, "which block")?.into();
        let to: u64 = option(&mut words, "--to")?.context("say --to N")?.parse()?;
        fields["at"] = to.into();
    } else if matches!(&*action, "show" | "close") {
        fields["at"] = one(&mut words, "which tab")?.parse::<u64>()?.into();
    } else if action == "name" {
        fields["at"] = one(&mut words, "which tab")?.parse::<u64>()?.into();
        fields["name"] = one(&mut words, "what to call it")?.into();
    } else if action == "move" {
        fields["from"] = one(&mut words, "from which tab")?.parse::<u64>()?.into();
        fields["at"] = one(&mut words, "to which tab")?.parse::<u64>()?.into();
    }
    if let Some(name) = option(&mut words, "--name")? {
        fields["name"] = name.into();
    }
    ensure!(words.is_empty(), "no idea what {} means; see: tive block help", words[0]);
    answer(bridge, fields, as_json).await
}

async fn answer(bridge: &mut Bridge, fields: Value, as_json: bool) -> anyhow::Result<()> {
    let frame = bridge.ask("layout_op", fields).await?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&frame["blocks"])?);
        return Ok(());
    }
    let blocks = &frame["blocks"];
    let tabs = blocks["tabs"].as_array().cloned().unwrap_or_default();
    for (ix, tab) in tabs.iter().enumerate() {
        let name = tab["name"].as_str().unwrap_or_default();
        let what = tab["blocks"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let what: Vec<_> = what.collect();
        println!("{ix}: {}{}", if name.is_empty() { String::new() } else { format!("{name}: ") }, what.join(", "));
    }
    if let Some(stacks) = blocks["stacks"].as_array() {
        for stack in stacks.iter().filter(|stack| stack["layer"].is_number()) {
            println!("floating: {}", stack["shown"].as_str().unwrap_or_default());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_come_out_of_the_words() {
        let mut words = vec!["files".into(), "--side".into(), "left".into()];
        let mut fields = json!({"op": "open"});
        spot(&mut words, &mut fields).unwrap();
        assert_eq!(words, ["files"]);
        assert_eq!(fields["side"], "left");
        assert_eq!(fields["at"], json!(null));
    }

    #[test]
    fn a_flag_is_taken_once() {
        let mut words = vec!["--float".into(), "files".into()];
        assert!(flag(&mut words, "--float"));
        assert_eq!(words, ["files"]);
    }
}
