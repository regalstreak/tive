//! Who may come in: `tive pair` lets a phone or another computer connect to this
//! one, for a computer that has no screen to show the code on.

use std::time::{Duration, Instant};

use anyhow::{Context as _, bail, ensure};
use serde_json::{Value, json};

use super::bridge::{Bridge, pick};
use super::help;
use super::out::{Cell, Ink, Out};
use super::words::Words;
use crate::failure::{Code, Failure};

/// As long as the code works.
const LASTS: Duration = Duration::from_secs(5 * 60);

/// That is never up to an agent, whatever else it may do.
fn only_a_person() -> anyhow::Result<()> {
    if super::far::is_agent() {
        bail!(Failure::new(Code::NotAllowed, "only the user decides who may connect"));
    }
    Ok(())
}

async fn devices(bridge: &mut Bridge) -> anyhow::Result<Vec<Value>> {
    Ok(bridge.ask("devices", json!({})).await?["devices"].as_array().cloned().unwrap_or_default())
}

pub async fn pair(words: Words, out: &Out) -> anyhow::Result<()> {
    words.nothing_left("pair")?;
    only_a_person()?;
    let mut bridge = Bridge::connect().await?;
    let known = devices(&mut bridge).await?;
    let link = bridge.ask("pair", json!({})).await?["link"].as_str().context("no code")?.to_owned();
    let key = link.split_once("bridge=").map_or("", |(_, rest)| rest.split('&').next().unwrap_or_default());
    out.value(&json!({"link": link}));
    if out.json {
        return Ok(());
    }
    println!("{}\n", square(&link)?);
    println!("Scan it with Tive on a phone, or on another computer say:\n\n  tive computer add '{link}'\n");
    println!("It works once, for five minutes. The other one should show this key first:");
    println!("  {}\n", tive_core::remote::fingerprint(key).unwrap_or_default());
    let since = Instant::now();
    while since.elapsed() < LASTS {
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(1)) => {}
            _ = tokio::signal::ctrl_c() => {
                // Nobody can use it any more.
                bridge.answer("unpair", json!({"quiet": true})).await.ok();
                return Ok(());
            }
        }
        let new = devices(&mut bridge).await?.into_iter().find(|one| !known.iter().any(|old| old["id"] == one["id"]));
        if let Some(new) = new {
            out.line(format!("{} is connected", new["name"].as_str().unwrap_or_default()));
            return Ok(());
        }
    }
    bail!(Failure::new(Code::Timeout, "nobody came; say `tive pair` for a new code"))
}

/// Two rows of it in each line, dark on light whatever the terminal looks like.
fn square(link: &str) -> anyhow::Result<String> {
    let code = qrcode::QrCode::with_error_correction_level(link, qrcode::EcLevel::L)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let drawn = code.render::<qrcode::render::unicode::Dense1x2>().quiet_zone(true).build();
    Ok(drawn.lines().map(|line| format!("\x1b[30;107m{line}\x1b[0m")).collect::<Vec<_>>().join("\n"))
}

pub async fn run(mut words: Words, out: &Out) -> anyhow::Result<()> {
    let action = if words.0.is_empty() { "list".into() } else { words.0.remove(0) };
    if !["list", "remove", "let"].contains(&&*action) {
        return Err(help::no_such("device", &action));
    }
    let mut bridge = Bridge::connect().await?;
    let all = devices(&mut bridge).await?;
    if action == "remove" {
        only_a_person()?;
        let gone = pick(&all, &words.rest(), "device")?;
        bridge.ask("remove_device", json!({"device": gone["id"]})).await?;
        out.value(&json!({"id": gone["id"], "removed": true}));
        out.line(format!("{} cannot connect any more", gone["name"].as_str().unwrap_or_default()));
        return Ok(());
    }
    if action == "let" {
        only_a_person()?;
        let rights = words.0.pop().unwrap_or_default();
        let (rights, told) = match &*rights {
            "look" | "looks" => (json!("looks"), "may only look"),
            "chat" | "chats" => (json!("chats"), "may see all and chat, but gets no terminals, ports or settings"),
            "all" | "everything" => (Value::Null, "may do everything you can do here"),
            _ => bail!(Failure::new(Code::BadRequest, "say what it may do: tive device let NAME look | chat | all")),
        };
        let one = pick(&all, &words.rest(), "device")?;
        bridge.ask("device_rights", json!({"device": one["id"], "rights": rights})).await?;
        out.value(&json!({"id": one["id"], "rights": rights}));
        out.line(format!("{} {told}", one["name"].as_str().unwrap_or_default()));
        return Ok(());
    }
    ensure!(words.0.is_empty(), "no idea what “{}” means; see: tive help device", words.rest());
    out.value(&json!({"devices": all}));
    if all.is_empty() {
        out.line("Nobody can connect to this computer yet: tive pair");
    }
    let rows: Vec<_> = all
        .iter()
        .map(|one| {
            let text = |key: &str| one[key].as_str().unwrap_or_default().to_owned();
            let seen = one["seenAt"].as_i64().and_then(chrono::DateTime::from_timestamp_millis);
            let state = match one["online"] == true {
                true => Cell { text: "connected".into(), ink: Ink::Good },
                false => Cell::dim(seen.map_or_else(String::new, |at| at.format("last on %-d %b %Y").to_string())),
            };
            let kind = if text("kind").is_empty() { "phone".into() } else { text("kind") };
            let rights = match &*text("rights") {
                "looks" => "only looks",
                "chats" => "only chats",
                _ => "may do everything",
            };
            let id = Cell::dim(super::bridge::short(&text("id")));
            vec![id, Cell::new(text("name")), Cell::dim(kind), Cell::dim(rights), state]
        })
        .collect();
    out.table(&rows, 1);
    Ok(())
}
