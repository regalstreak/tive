//! What happens, as it happens: blocks opened, changed state, closed, renamed,
//! one line each, until Ctrl-C or the reader goes away. An agent hears of its own
//! project only; a person at this computer can follow everything.

use std::io::Write as _;

use futures_util::StreamExt as _;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use super::bridge::Bridge;
use super::out::Out;
use super::words::Words;

pub async fn run(mut bridge: Bridge, mut words: Words, out: &Out) -> anyhow::Result<()> {
    let wanted = words.option("--block")?;
    let project = words.flag("--project");
    let all = words.flag("--all");
    words.nothing_left("events")?;
    // What to follow: one block, this project, or everything there is.
    let mut what = json!({});
    if let Some(wanted) = wanted {
        what["block"] = bridge.block_id(&wanted).await?.into();
    } else if all {
        // An agent gets its own project and nothing else.
        let sid = bridge.project["sid"].as_str().unwrap_or_default();
        if !sid.is_empty() {
            return Err(crate::failure::Failure::new(
                crate::failure::Code::NotAllowed,
                "only of this project: an agent hears nothing of other projects",
            )
            .with_next("tive events follows the project of your chat")
            .into());
        }
        what["all"] = true.into();
    } else {
        // `--project`, or nothing at all: the project of this chat, or of this folder.
        what["cwd"] = json!(bridge.folder().await?);
        let _ = project;
    }
    // The answer to this first, then one frame each time something happens.
    let started = bridge.answer("events_follow", json!({"what": what})).await?;
    if started["type"] != "events_started" {
        return Err(crate::failure::Failure::new(
            crate::failure::Code::Failed,
            "the bridge does not follow events: it is older than this `tive`",
        )
        .into());
    }
    let mut said = std::io::stdout();
    loop {
        let next = tokio::select! {
            _ = tokio::signal::ctrl_c() => return Ok(()),
            frame = bridge.socket.next() => frame,
        };
        let Some(message) = next else { return Ok(()) };
        let Message::Text(text) = message? else { continue };
        let Ok(frame) = serde_json::from_str::<Value>(&text) else { continue };
        if frame["type"] != "event" {
            continue;
        }
        // A pipe that was closed is a reader that went away, not a failure.
        let written = match out.json {
            true => writeln!(said, "{frame}"),
            false => writeln!(said, "{}", line(&frame, out)),
        };
        if written.is_err() {
            return Ok(());
        }
        said.flush().ok();
    }
}

/// One event, as a line for a person.
fn line(frame: &Value, out: &Out) -> String {
    let block = &frame["block"];
    let at = frame["at"].as_i64().unwrap_or_default();
    let time =
        chrono::DateTime::from_timestamp_millis(at).map(|at| at.format("%H:%M:%S").to_string()).unwrap_or_default();
    let text = |key: &str| block[key].as_str().unwrap_or_default();
    let event = frame["event"].as_str().unwrap_or_default();
    let mut said = format!(
        "{time}  {:<7}  {:<8}  {}  {}",
        event,
        text("kind"),
        out.id(text("id")),
        block["title"].as_str().unwrap_or_default()
    );
    if event == "state" {
        said += &format!(" → {}", out.state(text("state")));
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_is_one_short_line() {
        let out = Out::new(false);
        let frame = json!({"type": "event", "event": "state", "at": 0,
            "block": {"id": "1a2b3c4d5e6f", "kind": "chat", "title": "Fix the login", "state": "waiting"}});
        let said = line(&frame, &out);
        assert!(said.contains("1a2b3c4d") && said.contains("Fix the login") && said.contains("waiting"), "{said}");
        assert!(!said.contains("5e6f"), "the short id only: {said}");
    }
}
