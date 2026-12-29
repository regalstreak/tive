//! The chats of the other computers, for “go to anything”: each is asked once when
//! that opens, over a connection of its own that ends with the answer.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{Context, Global};
use tive_core::client::Event;
use tive_core::replica::{Change, Replica, SessionRow};

use crate::computers::{Computers, connect};
use crate::workspace::Workspace;

/// How long one may take, and how long its answer is good for.
const PATIENCE: Duration = Duration::from_secs(12);
const FRESH: Duration = Duration::from_secs(60);

/// By computer; none is the one this runs on.
#[derive(Default)]
pub struct Everywhere {
    chats: HashMap<Option<String>, (Instant, Vec<SessionRow>)>,
    asked: HashMap<Option<String>, Instant>,
}

impl Global for Everywhere {}

impl Everywhere {
    pub fn others(&self, here: &Option<String>) -> impl Iterator<Item = (&Option<String>, &SessionRow)> {
        let others = self.chats.iter().filter(move |(computer, _)| *computer != here);
        others.flat_map(|(computer, (_, rows))| rows.iter().map(move |row| (computer, row)))
    }
}

impl Workspace {
    /// Asks all but the one looked at, unless they said it a moment ago.
    pub fn ask_everywhere(&mut self, cx: &mut Context<Self>) {
        let known = cx.global::<Computers>().all().iter();
        // One that is reached by ssh may ask for a password, which nobody wants to be asked just now.
        let known = known.filter(|computer| computer.ssh().is_none()).map(|computer| Some(computer.id.clone()));
        let others: Vec<_> = known.chain([None]).filter(|computer| *computer != self.computer).collect();
        if !cx.has_global::<Everywhere>() {
            cx.set_global(Everywhere::default());
        }
        let is_known: Vec<_> =
            cx.global::<Computers>().all().iter().map(|computer| Some(computer.id.clone())).collect();
        cx.global_mut::<Everywhere>().chats.retain(|computer, _| computer.is_none() || is_known.contains(computer));
        for computer in others {
            let asked = &mut cx.global_mut::<Everywhere>().asked;
            if asked.get(&computer).is_some_and(|asked| asked.elapsed() < FRESH) {
                continue;
            }
            asked.insert(computer.clone(), Instant::now());
            let mut connected = connect(computer.as_deref(), cx);
            cx.spawn(async move |this, cx| {
                let timer = cx.background_executor().timer(PATIENCE);
                let answer = async {
                    let mut replica = Replica::default();
                    while let Some(event) = connected.client.events.recv().await {
                        if matches!(event, Event::Connected) {
                            connected.client.commands.send(serde_json::json!({"type": "list_sessions"})).ok()?;
                        }
                        if matches!(event, Event::Refused(_)) {
                            return None;
                        }
                        if replica.hear(event).iter().any(|change| matches!(change, Change::Sessions)) {
                            return Some(replica.sessions);
                        }
                    }
                    None
                };
                futures::pin_mut!(timer, answer);
                let rows = match futures::future::select(answer, timer).await {
                    futures::future::Either::Left((rows, _)) => rows,
                    futures::future::Either::Right(_) => None,
                };
                let Some(rows) = rows else { return };
                this.update(cx, |this, cx| {
                    cx.global_mut::<Everywhere>().chats.insert(computer, (Instant::now(), rows));
                    this.refill_anywhere(cx);
                })
                .ok();
            })
            .detach();
        }
    }
}
