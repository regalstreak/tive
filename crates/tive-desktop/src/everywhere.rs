//! The chats of the other computers, for “go to anything”: each is asked once when
//! that opens, over a connection of its own that ends with the answer. One that is
//! reached by ssh and wants a password says nothing, and can still be switched to.
//! While the page with all agents is open the connections stay, so that it shows what
//! they do now, and questions are answered over them.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{Context, Global, Task};
use serde_json::{Value, json};
use tive_core::client::Event;
use tive_core::replica::{Change, Replica, SessionRow, Update};
use tokio::sync::mpsc::UnboundedSender;

use crate::computers::{Computers, connect_quietly};
use crate::workspace::{Page, Workspace};

/// How long one may take, and how long its answer is good for.
const PATIENCE: Duration = Duration::from_secs(12);
const FRESH: Duration = Duration::from_secs(60);
/// A little more than the bridge gives an update.
const LONGEST: Duration = Duration::from_secs(9 * 60);

/// By computer; none is the one this runs on.
#[derive(Default)]
pub struct Everywhere {
    chats: HashMap<Option<String>, (Instant, Vec<SessionRow>)>,
    asked: HashMap<Option<String>, Instant>,
    /// Connections that stay, by which something can be said there. Each ends with its task.
    open: HashMap<Option<String>, (UnboundedSender<Value>, Task<()>)>,
}

impl Global for Everywhere {}

impl Everywhere {
    pub fn others(&self, here: &Option<String>) -> impl Iterator<Item = (&Option<String>, &SessionRow)> {
        let others = self.chats.iter().filter(move |(computer, _)| *computer != here);
        others.flat_map(|(computer, (_, rows))| rows.iter().map(move |row| (computer, row)))
    }

    /// Those with a connection right now: what others said last may be long over.
    pub fn followed(&self, here: &Option<String>) -> impl Iterator<Item = (&Option<String>, &SessionRow)> {
        self.others(here).filter(|(computer, _)| self.open.contains_key(*computer))
    }

    pub fn say(&self, computer: &Option<String>, command: Value) -> bool {
        self.open.get(computer).is_some_and(|(commands, _)| commands.send(command).is_ok())
    }
}

async fn within<T>(longest: Duration, what: impl Future<Output = T>, cx: &gpui::AsyncApp) -> Option<T> {
    let timer = cx.background_executor().timer(longest);
    futures::pin_mut!(timer, what);
    match futures::future::select(what, timer).await {
        futures::future::Either::Left((came, _)) => Some(came),
        futures::future::Either::Right(_) => None,
    }
}

/// In one line: what is new, and what did not work.
fn came_of(updates: &[Update]) -> String {
    let named = |state: &str| {
        let those = updates.iter().filter(|one| one.state == state).map(|one| &*one.name);
        those.collect::<Vec<_>>().join(", ")
    };
    let (new, failed) = (named("updated"), named("failed"));
    let parts = [
        (!new.is_empty()).then(|| format!("{new} updated")),
        (!failed.is_empty()).then(|| format!("{failed} could not be updated")),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    if parts.is_empty() { "all agents are up to date".into() } else { parts.join("; ") }
}

impl Workspace {
    /// Keeps up with all but the one looked at as long as the page with all agents is open.
    pub fn follow_everywhere(&mut self, cx: &mut Context<Self>) {
        let others = if self.page == Page::Agents { self.other_computers(cx) } else { Vec::new() };
        let is_done = cx.try_global::<Everywhere>().map_or(others.is_empty(), |all| {
            all.open.len() == others.len() && others.iter().all(|computer| all.open.contains_key(computer))
        });
        if is_done {
            return;
        }
        let open = &mut cx.global_mut::<Everywhere>().open;
        open.retain(|computer, _| others.contains(computer));
        let new: Vec<_> = others.into_iter().filter(|computer| !open.contains_key(computer)).collect();
        for computer in new {
            let connected = connect_quietly(computer.as_deref(), cx);
            let commands = connected.client.commands.clone();
            let there = computer.clone();
            let follows = cx.spawn(async move |this, cx| {
                // All of it stays until this ends, its way there too.
                let mut connected = connected;
                let mut replica = Replica::default();
                while let Some(event) = connected.client.events.recv().await {
                    let rows = match &event {
                        Event::Connected => {
                            connected.client.commands.send(json!({"type": "list_sessions"})).ok();
                            None
                        }
                        // What it did there is not known any more.
                        Event::Disconnected(_) | Event::Refused(_) => Some(Vec::new()),
                        Event::Frame(_) => None,
                    };
                    let changes = replica.hear(event);
                    let is_news = changes.iter().any(|change| matches!(change, Change::Sessions));
                    let Some(rows) = rows.or_else(|| is_news.then(|| replica.sessions.clone())) else { continue };
                    let told = this.update(cx, |_, cx| {
                        cx.global_mut::<Everywhere>().chats.insert(there.clone(), (Instant::now(), rows));
                        cx.notify();
                    });
                    if told.is_err() {
                        return;
                    }
                }
            });
            cx.global_mut::<Everywhere>().open.insert(computer, (commands, follows));
        }
    }

    fn other_computers(&self, cx: &mut Context<Self>) -> Vec<Option<String>> {
        if !cx.has_global::<Everywhere>() {
            cx.set_global(Everywhere::default());
        }
        let known = cx.global::<Computers>().all().iter();
        let known = known.map(|computer| Some(computer.id.clone()));
        known.chain([None]).filter(|computer| *computer != self.computer).collect()
    }

    pub fn has_others(&self, cx: &gpui::App) -> bool {
        self.computer.is_some() || !cx.global::<Computers>().all().is_empty()
    }

    /// Has the agents of every computer updated. What came of it on the others is told here.
    pub fn update_everywhere(&mut self, cx: &mut Context<Self>) {
        self.request(json!({"type": "agents_update"}), cx);
        for computer in self.other_computers(cx) {
            let known = cx.global::<Computers>().find(computer.as_deref()).map(|one| one.name.clone());
            let name = known.unwrap_or_else(crate::computers::own_name);
            let mut connected = connect_quietly(computer.as_deref(), cx);
            cx.spawn(async move |this, cx| {
                let events = &mut connected.client.events;
                let is_there = async {
                    while let Some(event) = events.recv().await {
                        match event {
                            Event::Connected => return true,
                            Event::Refused(_) => return false,
                            _ => {}
                        }
                    }
                    false
                };
                let is_there = within(PATIENCE, is_there, cx).await == Some(true);
                let tell = |cx: &mut gpui::AsyncApp, said: String| {
                    this.update(cx, |this, cx| this.show_toast(said, cx)).ok();
                };
                if !is_there {
                    return tell(cx, format!("{name} cannot be reached, so its agents stay as they are"));
                }
                connected.client.commands.send(json!({"type": "agents_update"})).ok();
                let events = &mut connected.client.events;
                let came_of = async {
                    let (mut replica, mut has_begun) = (Replica::default(), false);
                    while let Some(event) = events.recv().await {
                        if matches!(event, Event::Disconnected(_)) {
                            return None;
                        }
                        let is_news = replica.hear(event).iter().any(|change| matches!(change, Change::Updates));
                        let runs = replica.updates.iter().any(|one| one.state == "running");
                        has_begun |= runs;
                        if is_news && has_begun && !runs {
                            return Some(came_of(&replica.updates));
                        }
                    }
                    None
                };
                match within(LONGEST, came_of, cx).await.flatten() {
                    Some(said) => tell(cx, format!("{name}: {said}")),
                    None => tell(cx, format!("{name} did not say what came of the updates")),
                }
            })
            .detach();
        }
    }

    /// Asks all but the one looked at, unless they said it a moment ago.
    pub fn ask_everywhere(&mut self, cx: &mut Context<Self>) {
        let others = self.other_computers(cx);
        let is_known: Vec<_> =
            cx.global::<Computers>().all().iter().map(|computer| Some(computer.id.clone())).collect();
        cx.global_mut::<Everywhere>().chats.retain(|computer, _| computer.is_none() || is_known.contains(computer));
        for computer in others {
            let asked = &mut cx.global_mut::<Everywhere>().asked;
            if asked.get(&computer).is_some_and(|asked| asked.elapsed() < FRESH) {
                continue;
            }
            asked.insert(computer.clone(), Instant::now());
            let mut connected = connect_quietly(computer.as_deref(), cx);
            cx.spawn(async move |this, cx| {
                let answer = async {
                    let mut replica = Replica::default();
                    while let Some(event) = connected.client.events.recv().await {
                        if matches!(event, Event::Connected) {
                            connected.client.commands.send(json!({"type": "list_sessions"})).ok()?;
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
                let rows = within(PATIENCE, answer, cx).await.flatten();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_came_of_updates_is_one_line() {
        let one = |name: &str, state: &str| Update { name: name.into(), state: state.into(), ..Update::default() };
        let all = [one("Pi", "updated"), one("Codex", "current"), one("Claude Code", "failed")];
        assert_eq!(came_of(&all), "Pi updated; Claude Code could not be updated");
        assert_eq!(came_of(&all[1..2]), "all agents are up to date");
    }
}
