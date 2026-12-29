//! A command that goes on for a while without anything to see is a block as well:
//! in the lists of the app and of `tive`, with how far it is, and to be ended there.

use std::sync::OnceLock;

use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use super::bridge::Bridge;

static SAYS: OnceLock<UnboundedSender<Value>> = OnceLock::new();

/// From here on this command is such a block. Without a bridge it does its work all the same.
pub fn start(kind: &'static str, title: String) {
    let (says, mut said) = unbounded_channel::<Value>();
    if SAYS.set(says).is_err() {
        return;
    }
    tokio::spawn(async move {
        let Ok(mut bridge) = Bridge::here().await else { return };
        let Ok(opened) = bridge.ask("quiet_open", json!({"kind": kind, "title": title})).await else { return };
        let block = opened["block"].clone();
        loop {
            tokio::select! {
                Some(mut next) = said.recv() => {
                    (next["type"], next["block"]) = ("quiet_says".into(), block.clone());
                    if bridge.say(next).await.is_err() {
                        return;
                    }
                }
                heard = bridge.hear() => match heard {
                    Ok(Some(frame)) if frame["type"] == "quiet_end" && frame["block"] == block => {
                        eprintln!("\nended from Tive");
                        // As Ctrl-C does it.
                        std::process::exit(130);
                    }
                    Ok(Some(_)) => {}
                    _ => return,
                },
            }
        }
    });
}

pub fn says(detail: Option<String>, progress: Option<u64>) {
    if let Some(says) = SAYS.get() {
        says.send(json!({"detail": detail, "progress": progress})).ok();
    }
}
