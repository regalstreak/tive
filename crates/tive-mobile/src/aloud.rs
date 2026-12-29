//! Talking back and forth: the app has the microphone and the voice, `tive_core::talk` says what comes next.

use std::time::Instant;

use serde_json::{Value, json};
use tive_core::markdown;
use tive_core::replica::Replica;
use tive_core::talk::{Next, Seen, Talk};
use tive_proto::Role;

use crate::State;

fn last_answer(replica: &Replica) -> Option<(String, String)> {
    let last = replica.messages.iter().rfind(|one| one.role == Role::Assistant && !one.text.trim().is_empty())?;
    Some((last.id.clone(), markdown::spoken(&last.text)))
}

/// `step` is `start`, `next` with what the app hears, `sent`, `now` if the user wants to speak, or `end`.
pub fn talk(state: &mut State, call: &Value) -> Value {
    let (now, replica) = (Instant::now(), &state.replica);
    let step = call["step"].as_str().unwrap_or_default();
    match step {
        "start" => state.talk = Some(Talk::new(now, last_answer(replica).map(|(id, _)| id))),
        "end" => state.talk = None,
        _ => {}
    }
    let Some(talk) = &mut state.talk else { return json!({"next": "end"}) };
    let next = match step {
        "now" => talk.interrupt(now),
        "next" => talk.next(
            now,
            Seen {
                level: call["level"].as_f64().map(|level| level as f32),
                writes: call["writes"] == true || replica.unsent() > 0 || replica.is_creating(),
                speaks: call["speaks"] == true,
                busy: replica.meta.busy,
                asks: replica.meta.dialog.as_ref().map(|dialog| (dialog.id.clone(), dialog.title.clone())),
                answer: last_answer(replica),
            },
        ),
        _ => {
            if step == "sent" {
                talk.sent();
            }
            Next::Wait
        }
    };
    let (next, text) = match next {
        Next::Wait => ("wait", None),
        Next::Listen => ("listen", None),
        Next::Send => ("send", None),
        Next::Say(text) => ("say", Some(text)),
        Next::End(why) => ("end", why.map(str::to_owned)),
    };
    let answer = json!({"next": next, "text": text, "doing": talk.doing()});
    if next == "end" {
        state.talk = None;
    }
    answer
}
