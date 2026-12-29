//! `tive say` and `tive notice`: what a script in a terminal has to say to the user.
//! And `tive selected`: what the user looks at.

use serde_json::json;

use super::bridge::Bridge;
use super::out::Out;
use super::words::Words;
use crate::failure::{Code, Failure};

pub async fn run(mut bridge: Bridge, tool: &str, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let terminal = match words.option("--terminal")? {
        Some(wanted) => bridge.terminal(&wanted).await?,
        None => std::env::var(crate::servers::TERMINAL).ok().filter(|id| !id.is_empty()).ok_or_else(|| {
            Failure::new(Code::BadRequest, format!("tive {tool} is for scripts in a terminal of Tive"))
                .with_next(format!("say which one: tive {tool} --terminal ID ..."))
        })?,
    };
    if tool == "notice" {
        let title = words.option("--title")?;
        let message = words.rest();
        bridge.ask("terminal_notice", json!({"terminal": terminal, "title": title, "message": message})).await?;
        out.value(&json!({"terminal": terminal, "told": true}));
        return Ok(());
    }
    let progress = words.number("--progress")?;
    let stand = words.next("how it stands: working, waiting, done, failed or none")?;
    let message = words.rest();
    let says = json!({"terminal": terminal, "stand": stand, "progress": progress, "message": message});
    bridge.ask("terminal_says", says).await?;
    out.value(&json!({"terminal": terminal, "stand": stand}));
    Ok(())
}

pub async fn selected(mut bridge: Bridge, words: Words, out: &Out) -> anyhow::Result<()> {
    words.nothing_left("selected")?;
    let said = bridge.ask("selected", json!({})).await?;
    out.value(&json!({"path": said["path"], "lines": said["lines"]}));
    match (said["path"].as_str(), said["lines"][0].as_u64(), said["lines"][1].as_u64()) {
        (Some(path), Some(first), Some(last)) if last > first => out.line(format!("{path}:{first}-{last}")),
        (Some(path), Some(first), _) => out.line(format!("{path}:{first}")),
        (Some(path), ..) => out.line(path),
        _ => out.line("no file is open"),
    }
    Ok(())
}
