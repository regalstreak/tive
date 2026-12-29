//! The other computers of this phone, while someone looks at one of them: what
//! needs the user there, and what works. Each has a small connection of its own,
//! over the same way to the network, which ends when the app leaves the screen.

use std::sync::Arc;

use serde_json::{Value, json};
use tive_core::client::Event;
use tive_core::remote::{self, Bridge};
use tive_core::replica::{Replica, SessionRow};
use tokio::sync::mpsc::UnboundedSender;

use crate::{App, State};

/// So many chats of each are told of, those that need the user first.
const MOST: usize = 12;

pub struct Other {
    pub id: String,
    commands: tive_core::client::Commands,
    wake: UnboundedSender<()>,
    replica: Replica,
}

/// How much a chat matters, most first. None if there is nothing to say.
fn rank(row: &SessionRow) -> Option<u8> {
    let says = [row.blocked, row.busy, row.unread];
    says.iter().position(|says| *says).map(|at| at as u8).filter(|_| !row.archived && row.by.is_none())
}

fn chats(replica: &Replica) -> Vec<Value> {
    let mut rows: Vec<_> = replica.sessions.iter().filter_map(|row| Some((rank(row)?, row))).collect();
    rows.sort_by(|(one, a), (other, b)| one.cmp(other).then(b.mtime.total_cmp(&a.mtime)));
    rows.into_iter().take(MOST).map(|(_, row)| json!(row)).collect()
}

impl State {
    /// The same at every start, and nothing that tells its key.
    pub fn device(&self) -> String {
        let mut id = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&("tive device", self.stored.key), &mut id);
        format!("phone {:016x}", std::hash::Hasher::finish(&id))
    }

    /// All other computers, in the order of the settings.
    pub fn others_told(&self) -> Value {
        let all = self.stored.computers.iter().filter(|computer| Some(&computer.id) != self.stored.current.as_ref());
        let all = all.map(|computer| {
            let known = self.others.iter().find(|other| other.id == computer.id);
            json!({"id": computer.id, "name": computer.name,
                "connected": known.is_some_and(|known| known.replica.connected),
                "sessions": known.map(|known| chats(&known.replica)).unwrap_or_default(),
                "roster": known.map(|known| crate::draw::roster(&known.replica.sessions))})
        });
        json!({"t": "others", "computers": all.collect::<Vec<_>>()})
    }

    /// Nobody looks any more, or something else is looked at.
    pub fn leave_others(&mut self) {
        self.others.clear();
    }

    pub fn wake_others(&self) {
        self.others.iter().for_each(|other| {
            other.wake.send(()).ok();
        });
    }
}

impl App {
    /// Follows the computers that are not looked at, as long as the app is on screen.
    pub fn follow_others(self: &Arc<Self>) {
        let mut state = self.lock();
        let is_calm = self.is_calm.load(std::sync::atomic::Ordering::Relaxed);
        if !state.is_seen || is_calm {
            return state.leave_others();
        }
        let (current, key) = (state.stored.current.clone(), state.stored.key);
        let wanted = state.stored.computers.iter().filter(|computer| Some(&computer.id) != current.as_ref());
        // One that never let us in needs its code, which works once.
        let wanted: Vec<_> = wanted.filter(|computer| computer.code.is_none()).cloned().collect();
        state.others.retain(|other| wanted.iter().any(|computer| computer.id == other.id));
        for computer in wanted {
            let Some(key) = key.filter(|_| state.others.iter().all(|other| other.id != computer.id)) else { continue };
            let id = computer.id.clone();
            let bridge = Bridge {
                id: computer.id,
                relay: computer.relay,
                key,
                name: self.name.clone(),
                code: None,
                from_computer: false,
                also: Vec::new(),
            };
            let _inside = self.runtime.enter();
            let (mut client, wake, _) = remote::connect_sharing(bridge, &self.shared);
            let other = Other { id: id.clone(), commands: client.commands, wake, replica: Replica::default() };
            state.others.push(other);
            let app = Arc::downgrade(self);
            self.runtime.spawn(async move {
                while client.events.ready().await {
                    let goes_on = app.upgrade().is_some_and(|app| app.other_said(&id, &mut client.events));
                    if !goes_on {
                        break;
                    }
                }
            });
        }
    }

    /// False once it is not followed any more.
    fn other_said(&self, id: &str, events: &mut tive_core::client::Events) -> bool {
        let mut state = self.lock();
        let Ok(event) = events.try_recv() else { return true };
        let push = match event {
            Event::Connected => state.push_command(id),
            _ => None,
        };
        let introduction = Replica::introduction(&state.device(), &self.name, "phone", &[]);
        let Some(other) = state.others.iter_mut().find(|other| other.id == id) else { return false };
        match event {
            Event::Connected => {
                other.replica.set_connected(true);
                // With it, only what changes in the list of chats comes from there.
                other.commands.send(introduction).ok();
            }
            Event::Disconnected(_) | Event::Refused(_) => {
                other.replica.set_connected(false);
            }
            // The rest is only of interest for the one that is looked at.
            Event::Frame(frame) if matches!(frame["type"].as_str(), Some("sessions" | "rows" | "status")) => {
                other.replica.apply(frame);
            }
            Event::Frame(_) => return true,
        }
        for command in other.replica.take_outbox().into_iter().chain(push) {
            other.commands.send(command).ok();
        }
        let told = state.others_told();
        let is_new = state.others_last != told;
        if is_new {
            state.others_last = told.clone();
        }
        drop(state);
        if is_new {
            self.tell(vec![told]);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_matters_there_comes_first_and_the_rest_not_at_all() {
        let mut replica = Replica::default();
        replica.apply(json!({"type": "sessions", "sessions": [
            {"sid": "old", "name": "Old", "mtime": 1.0}, {"sid": "new", "name": "New", "unread": true, "mtime": 9.0},
            {"sid": "works", "busy": true, "mtime": 5.0}, {"sid": "asks", "blocked": true, "busy": true, "mtime": 2.0},
            {"sid": "helper", "blocked": true, "by": "works"}, {"sid": "away", "unread": true, "archived": true}]}));
        let ids: Vec<_> = chats(&replica).into_iter().map(|row| row["sid"].as_str().unwrap().to_owned()).collect();
        assert_eq!(ids, ["asks", "works", "new"]);
    }
}
