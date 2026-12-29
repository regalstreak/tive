//! The browser the user sees: pages opened, read, clicked and typed in, as an
//! agent has to do to check its own work.

use std::path::PathBuf;

use anyhow::ensure;
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde_json::json;

use super::bridge::{Bridge, plain};
use super::out::Out;
use super::words::Words;
use super::{help, json_of};
use crate::failure::{Code, Failure};

pub async fn run(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let Some(action) = words.0.first().cloned() else {
        let their = help::actions("browser").join(", ");
        let why = Failure::new(Code::BadRequest, format!("say which: {their}"));
        return Err(why.with_next("tive help browser says what each one is").into());
    };
    let asks = |word: &str| matches!(word, "help" | "--help" | "-h" | "?");
    if asks(&action) {
        out.line(help::on("browser"));
        return Ok(());
    }
    if !help::actions("browser").contains(&&*action) {
        return Err(help::no_such("browser", &action));
    }
    words.0.remove(0);
    let mut ask = json!({"action": action});
    if let Some(tab) = words.number("--tab")? {
        ask["tab"] = tab.into();
    }
    let mut file = None;
    match &*action {
        "open" => {
            let wanted = words.next("which address")?;
            // The browser takes no files, but there is a way to those of the project.
            ask["address"] = match crate::opener::file(&wanted) {
                Some(path) => bridge.ask("page_file", json!({"path": path})).await?["address"].take(),
                None => wanted.into(),
            };
        }
        "read" => ask["find"] = words.option("--find")?.into(),
        "click" => ask["ref"] = number(&words.next("the number of what to click")?)?.into(),
        "type" => {
            ask["enter"] = words.flag("--enter").into();
            ask["ref"] = number(&words.next("the number of a field")?)?.into();
            ask["text"] = words.rest().into();
        }
        "key" => ask["key"] = words.next("which key")?.into(),
        "scroll" => ask["to"] = words.next("where to")?.into(),
        "eval" => ask["script"] = words.rest().into(),
        "picture" => {
            let usual = || std::env::temp_dir().join(format!("tive-page-{}.png", crate::now_ms()));
            file = Some(words.next("a file").map_or_else(|_| usual(), PathBuf::from));
        }
        "console" | "network" => ask["failed"] = words.flag("--errors").into(),
        "size" => {
            let wanted = words.next("which size: phone, tablet, computer or 390x844")?;
            let (size, phone) = match &*wanted {
                "phone" => (Some((390, 844)), true),
                "tablet" => (Some((820, 1180)), true),
                "computer" => (None, false),
                other => {
                    let sides =
                        other.split_once(['x', '×']).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                    let why = || Failure::new(Code::BadRequest, format!("a size is like 390x844, not “{other}”"));
                    (Some(sides.ok_or_else(why)?), words.flag("--phone"))
                }
            };
            (ask["size"], ask["phone"]) = (json!(size), phone.into());
        }
        "tabs" | "back" | "reload" | "close" => {}
        _ => return Err(help::no_such("browser", &action)),
    }
    let answer = bridge.ask("browser", ask).await?["answer"].take();
    // A program gets the answer as it is; a person gets what is worth reading.
    out.value(&answer);
    let of = |key: &str| plain(answer[key].as_str().unwrap_or_default());
    match &*action {
        "tabs" => {
            for tab in answer.as_array().into_iter().flatten() {
                let mark = if tab["chosen"] == true { "*" } else { " " };
                let of = |key: &str| plain(tab[key].as_str().unwrap_or_default());
                out.line(format!("{mark} {}  {}  {}", tab["tab"], of("address"), of("title")));
            }
        }
        "read" => {
            out.line(format!("{}\n{}\n\n{}", of("title"), of("address"), of("text")));
            if answer["cut"] == true {
                out.line("(the text goes on; use --find)");
            }
            out.line("\nCan be used:");
            for one in answer["controls"].as_array().into_iter().flatten() {
                let of = |key: &str| plain(one[key].as_str().unwrap_or_default());
                let value = if of("value").is_empty() { String::new() } else { format!(" = {}", of("value")) };
                let off = if one["off"] == true { " (off)" } else { "" };
                out.line(format!("[{}] {} {}{value}{off}", one["ref"], of("kind"), of("name")));
            }
            if answer["more"].as_u64().unwrap_or(0) > 0 {
                out.line(format!("({} more; use --find)", answer["more"]));
            }
        }
        "eval" => out.line(of("result")),
        "console" => {
            for one in answer["all"].as_array().into_iter().flatten() {
                let of = |key: &str| plain(one[key].as_str().unwrap_or_default());
                out.line(format!("{:5} {}", of("kind"), of("text")));
            }
            if answer["all"].as_array().is_none_or(Vec::is_empty) {
                out.line("nothing was said since the page loaded");
            }
        }
        "network" => {
            for one in answer["all"].as_array().into_iter().flatten() {
                let of = |key: &str| plain(one[key].as_str().unwrap_or_default());
                let status = match (one["waits"] == true, one["status"].as_u64()) {
                    (true, _) => "...".to_owned(),
                    (_, Some(status)) if status > 0 => status.to_string(),
                    _ if one["failed"] == true => "failed".to_owned(),
                    // The browser only says so of what comes from the same place.
                    _ => "?".to_owned(),
                };
                let time = one["ms"].as_u64().map(|ms| format!("  {ms} ms")).unwrap_or_default();
                let why = if of("why").is_empty() { String::new() } else { format!("  {}", of("why")) };
                out.line(format!("{status:6} {:5} {}  ({}){time}{why}", of("method"), of("address"), of("kind")));
            }
            if answer["all"].as_array().is_none_or(Vec::is_empty) {
                out.line("nothing");
            }
        }
        "picture" => {
            let file = file.unwrap_or_default();
            // Never over something else that happens to have the name.
            let is_png = |start: Vec<u8>| start.starts_with(b"\x89PNG");
            ensure!(!file.exists() || std::fs::read(&file).is_ok_and(is_png), "{} is no picture", file.display());
            let written = BASE64_STANDARD.decode(of("png"));
            let written = written.map_err(|_| Failure::new(Code::Failed, "the picture came out wrong"))?;
            std::fs::write(&file, written)?;
            out.line(std::path::absolute(&file)?.display().to_string());
        }
        "close" => out.line("closed"),
        _ if answer["closed"] == true => out.line("The page closed itself"),
        _ if answer["loading"] == true => out.line(format!("tab {}: still loading", answer["tab"])),
        _ => out.line(format!("tab {}: {}  {}", answer["tab"], of("address"), of("title"))),
    }
    let _ = json_of;
    Ok(())
}

/// A number that the page gave.
fn number(wanted: &str) -> anyhow::Result<u64> {
    wanted.parse().map_err(|_| Failure::new(Code::BadRequest, format!("a number, not “{wanted}”")).into())
}
