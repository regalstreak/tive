//! The terminals of this project, from the command line: what there is, a new
//! one, typing, keys, reading them back, and closing them.

use serde_json::{Value, json};

use super::bridge::{Bridge, plain, short};
use super::out::{Cell, Out};
use super::words::{Options, Words};
use super::{help, key};
use crate::failure::{Code, Failure};

/// What a terminal is to show, as `tive terminal read` asks for it.
pub struct Showing {
    /// How many lines from the end; 0 is all that is kept.
    pub lines: u64,
    pub format: String,
    pub trim: bool,
    pub unwrap: bool,
}

impl Showing {
    /// What to send for it.
    pub fn ask(&self) -> Value {
        json!({"lines": self.lines, "format": self.format, "trim": self.trim, "unwrap": self.unwrap})
    }
}

pub async fn run(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let Some(action) = words.0.first().cloned() else {
        let their = help::actions("terminal").join(", ");
        let why = Failure::new(Code::BadRequest, format!("say which: {their}"));
        return Err(why.with_next("tive help terminal says what each one is").into());
    };
    let asks = |word: &str| matches!(word, "help" | "--help" | "-h" | "?");
    if asks(&action) {
        out.line(help::on("terminal"));
        return Ok(());
    }
    if !help::actions("terminal").contains(&&*action) {
        return Err(help::no_such("terminal", &action));
    }
    words.0.remove(0);
    match &*action {
        "list" => {
            let all = bridge.terminals().await?;
            if all.is_empty() {
                out.line("This project has no terminals. Start one with: tive terminal new");
            }
            out.value(&json!({"terminals": all}));
            let mut rows = Vec::new();
            for one in &all {
                let id = one["id"].as_str().unwrap_or_default().to_owned();
                // What it says last is what one looks at first.
                let last = bridge.text(&id, 1).await.unwrap_or_default();
                let name = one["name"].as_str().map_or_else(|| format!("Terminal {}", one["number"]), str::to_owned);
                rows.push(vec![Cell::dim(short(&id)), Cell::new(plain(&name)), Cell::dim(last.trim())]);
            }
            out.table(&rows, 2);
            return Ok(());
        }
        "new" => {
            let down = words.flag("--down");
            let key = words.option("--key")?;
            let attaches = words.flag("--attach");
            let beside = match words.option("--beside")? {
                Some(start) => Some(bridge.terminal(&start).await?),
                None => None,
            };
            words.nothing_left("terminal new")?;
            let made = bridge.ask("terminal_new", json!({"beside": beside, "column": down, "key": key})).await?;
            let id = made["terminal"].as_str().unwrap_or_default().to_owned();
            if attaches {
                return super::attach::run(bridge, id, out).await;
            }
            out.value(&json!({"id": id}));
            out.line(out.id(&id));
            return Ok(());
        }
        _ => {}
    }
    let mut options = Options::default();
    options.take(&mut words)?;
    let id = bridge.terminal(&words.next("which terminal")?).await?;
    let showing = options.shown();
    match &*action {
        "attach" => return super::attach::run(bridge, id, out).await,
        "send" => {
            let only_types = words.flag("--no-enter");
            let text = words.rest() + if only_types { "" } else { "\r" };
            bridge.ask("terminal_type", json!({"terminal": id, "text": text})).await?;
            out.value(&json!({"id": id, "typed": true, "enter": !only_types}));
        }
        "key" => {
            let text = key(&words.next("which key")?)?;
            bridge.ask("terminal_type", json!({"terminal": id, "text": text})).await?;
            out.value(&json!({"id": id, "keyed": true}));
        }
        "read" => {
            let mut ask = showing.ask();
            ask["terminal"] = id.as_str().into();
            let said = bridge.ask("terminal_text", ask).await?;
            out.value(&json!({"id": id, "text": said["text"]}));
            out.line(said["text"].as_str().unwrap_or_default());
        }
        "wait" => {
            let patience = std::time::Duration::from_secs(options.seconds.unwrap_or(30));
            let wanted = words.rest();
            if wanted.is_empty() {
                return Err(Failure::new(Code::BadRequest, "say what to wait for").into());
            }
            let started = std::time::Instant::now();
            let count = |text: &str| text.lines().filter(|line| line.contains(&wanted)).count();
            // Not what was there before, nor the command that was typed for it.
            let before = count(&bridge.text(&id, 2000).await?);
            loop {
                let text = bridge.text(&id, 2000).await?;
                if count(&text) > before || (before > 0 && started.elapsed() > std::time::Duration::from_millis(1500)) {
                    let rows: Vec<_> = text.lines().collect();
                    let end = rows[rows.len().saturating_sub(20)..].join("\n");
                    out.value(&json!({"id": id, "found": true, "text": end}));
                    out.line(&end);
                    return Ok(());
                }
                if started.elapsed() >= patience {
                    return Err(Failure::new(Code::Timeout, format!("“{wanted}” did not show up"))
                        .with_next(format!("read it with: tive terminal read {id}"))
                        .into());
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
        }
        "clear" => {
            let reset = words.flag("--reset");
            bridge.ask("terminal_clear", json!({"terminal": id, "reset": reset})).await?;
            out.value(&json!({"id": id, "cleared": true}));
        }
        "close" => {
            let undo = words.flag("--undo");
            bridge.ask("terminal_close", json!({"terminal": id, "undo": undo})).await?;
            out.value(&json!({"id": id, "closed": true, "undo": undo}));
            out.line(format!("{} closed", out.id(&id)));
        }
        _ => return Err(help::no_such("terminal", &action)),
    }
    Ok(())
}
