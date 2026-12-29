//! `tive secret`: keys and passwords of the user, used without being seen.

use std::time::{Duration, Instant};

use anyhow::{Context as _, ensure};
use base64::Engine as _;
use serde_json::{Value, json};

use super::bridge::{Bridge, plain};
use super::help;
use super::out::{Cell, Out};
use super::words::Words;
use crate::failure::{Code, Failure};

/// Agents give up on a command after two minutes.
const PATIENCE: Duration = Duration::from_secs(100);

pub async fn run(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    match &*words.next("what to do with it")? {
        "ask" => ask(bridge, words, out).await,
        "request" => request(bridge, words, out).await,
        "list" => {
            words.nothing_left("secret")?;
            let said = bridge.ask("secrets", json!({})).await?;
            let all = said["secrets"].as_array().cloned().unwrap_or_default();
            out.value(&json!({"secrets": all}));
            if all.is_empty() {
                out.line("The user gave no secrets here. tive secret ask asks for one.");
            }
            let of = |one: &Value, key: &str| one[key].as_str().unwrap_or_default().to_owned();
            let row =
                |one: &Value| vec![Cell::new(of(one, "name")), Cell::new(of(one, "host")), Cell::dim(of(one, "how"))];
            out.table(&all.iter().map(row).collect::<Vec<_>>(), 1);
            Ok(())
        }
        "forget" => {
            let name = words.next("which one")?;
            words.nothing_left("secret")?;
            bridge.ask("secret_forget", json!({"name": name})).await?;
            out.value(&json!({"name": name, "forgotten": true}));
            out.line(format!("{name} is forgotten"));
            Ok(())
        }
        other => Err(help::no_such("secret", other)),
    }
}

/// Has the user type it, where the agent cannot see it.
async fn ask(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let (host, how, why) = (words.option("--host")?, words.option("--as")?, words.option("--why")?);
    let patience = words.number("--seconds")?.map_or(PATIENCE, Duration::from_secs);
    let name = words.next("what to call it, as in STRIPE_KEY")?;
    if let Some(more) = words.first() {
        // Most likely the value itself, which is not to be said again.
        let _ = more;
        let why = Failure::new(Code::BadRequest, "say only the name: the user types the value, and you never have it");
        return Err(why.with_next("as in: tive secret ask STRIPE_KEY --host api.stripe.com").into());
    }
    let host = host.context("say which server it is for, as in --host api.stripe.com")?;
    let mut fields = json!({"name": name, "host": host, "how": how.unwrap_or_default(), "why": why});
    let started = Instant::now();
    loop {
        let said = bridge.ask("secret_ask", fields.clone()).await?;
        let state = said["state"].as_str().unwrap_or_default().to_owned();
        let is_over = state != "asked" || started.elapsed() > patience;
        if is_over {
            let refused = || Failure::new(Code::NotAllowed, format!("the user does not want to give “{name}”"));
            if !matches!(&*state, "given" | "asked") {
                return Err(refused().with_next("go on without it, or ask them why").into());
            }
            out.value(&json!({"name": name, "state": state}));
            out.line(match &*state {
                "given" => format!("The user gave it. As in: tive secret request {name} GET https://{host}/"),
                _ => "The user has not answered yet. You will be told: go on with something else, or end your turn."
                    .into(),
            });
            return Ok(());
        }
        fields["again"] = true.into();
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

/// A request that the bridge makes with it.
async fn request(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let mut headers = serde_json::Map::new();
    while let Some(line) = words.option("--header")? {
        let (name, value) = line.split_once(':').context("a header is written as in --header 'Accept: text/plain'")?;
        headers.insert(name.trim().to_owned(), value.trim().into());
    }
    let output = words.option("--output")?;
    let mut body = words.option("--data")?;
    if let Some(file) = body.as_deref().and_then(|body| body.strip_prefix('@')) {
        body = Some(std::fs::read_to_string(file).with_context(|| format!("no file {file}"))?);
    }
    let name = words.next("which secret")?;
    let first = words.next("the address")?;
    let (method, url) = match first.contains("://") {
        true => (if body.is_some() { "POST".into() } else { "GET".into() }, first),
        false => (first, words.next("the address")?),
    };
    words.nothing_left("secret")?;
    let is_json = body.as_deref().is_some_and(|body| serde_json::from_str::<Value>(body).is_ok());
    if is_json && !headers.keys().any(|name| name.eq_ignore_ascii_case("content-type")) {
        headers.insert("content-type".into(), "application/json".into());
    }
    let fields =
        json!({"name": name, "method": method, "url": url, "headers": headers, "body": body, "file": output.is_some()});
    let mut said = bridge.ask("secret_request", fields).await?;
    if let Some(said) = said.as_object_mut() {
        ["type", "id"].iter().for_each(|key| drop(said.remove(*key)));
    }
    let status = said["status"].as_u64().unwrap_or(0);
    let is_good = (200..300).contains(&status);
    // What went wrong is to be read, not kept.
    if let Some(file) = output.filter(|_| is_good) {
        ensure!(said["cut"] != true, "it is larger than Tive takes for a file, so nothing was saved");
        let bytes = match said["base64"].as_str() {
            Some(packed) => base64::prelude::BASE64_STANDARD.decode(packed)?,
            None => said["body"].as_str().unwrap_or_default().as_bytes().to_vec(),
        };
        std::fs::write(&file, &bytes).with_context(|| format!("cannot write {file}"))?;
        out.value(&json!({"status": status, "headers": said["headers"], "file": file, "size": bytes.len()}));
        out.line(format!("Saved {} bytes to {file}. For the user: tive show {file}", bytes.len()));
        return Ok(());
    }
    out.value(&said);
    match said["body"].as_str() {
        Some(body) => out.line(plain(body)),
        None => out.line("(not text; --output FILE saves it)"),
    }
    if said["cut"] == true && !out.json {
        eprintln!("tive: this is only the first part of it");
    }
    if !is_good {
        if !out.json {
            eprintln!("tive: the server answered {status}");
        }
        std::process::exit(1);
    }
    Ok(())
}
