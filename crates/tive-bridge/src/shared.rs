//! One process for all chats of an agent that can hold many, as most of its
//! memory is not for a chat. Every chat has a translator of its own and thinks
//! it is alone: its calls are numbered anew here, and what the agent says goes
//! to the chat whose session it names.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::sync::mpsc;

use crate::agent::{Child, DRAIN, exit_of};
use crate::transcript::string;

pub enum Line {
    Said(Value),
    Exited(String, String),
}

enum Msg {
    Join(u64, mpsc::UnboundedSender<Line>),
    Say(u64, Value),
    Leave(u64),
}

/// The process ends with the last of its chats.
#[derive(Clone)]
pub struct Shared(mpsc::UnboundedSender<Msg>);

/// Finds the process again as long as a chat uses it.
pub struct Handle(mpsc::WeakUnboundedSender<Msg>);

impl Handle {
    pub fn get(&self) -> Option<Shared> {
        self.0.upgrade().filter(|sender| !sender.is_closed()).map(Shared)
    }
}

/// The place of one chat.
pub struct Seat {
    id: u64,
    shared: Shared,
    pub lines: mpsc::UnboundedReceiver<Line>,
}

impl Seat {
    pub fn say(&self, line: Value) {
        self.shared.0.send(Msg::Say(self.id, line)).ok();
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.shared.0.send(Msg::Leave(self.id)).ok();
    }
}

impl Shared {
    pub fn start(child: Child) -> Self {
        let (sender, messages) = mpsc::unbounded_channel();
        tokio::spawn(run(child, messages));
        Self(sender)
    }

    pub fn handle(&self) -> Handle {
        Handle(self.0.downgrade())
    }

    pub fn join(&self) -> Seat {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let (sender, lines) = mpsc::unbounded_channel();
        self.0.send(Msg::Join(id, sender)).ok();
        Seat { id, shared: self.clone(), lines }
    }
}

struct Call {
    seat: u64,
    id: Value,
    method: String,
    session: Option<String>,
}

/// Kept for a session nobody has claimed yet: it can speak before we are told its name.
const EARLY: usize = 64;

/// Who said what, apart from any process.
#[derive(Default)]
struct Switch {
    calls: HashMap<u64, Call>,
    called: u64,
    /// The seat of each session.
    owners: HashMap<String, u64>,
    early: Vec<(String, Value)>,
    /// The answer to `initialize`, which an agent takes only once.
    hello: Option<Value>,
    /// Who waits for that.
    waiting: Vec<(u64, Value)>,
}

#[derive(Default)]
struct Routed {
    to_agent: Vec<Value>,
    to_seats: Vec<(u64, Value)>,
}

impl Switch {
    fn call(&mut self, call: Call, mut line: Value, out: &mut Routed) {
        self.called += 1;
        line["id"] = self.called.into();
        self.calls.insert(self.called, call);
        out.to_agent.push(line);
    }

    /// Stops what a session is doing for a seat that is gone.
    fn cancel(&mut self, session: &str, out: &mut Routed) {
        let is_busy = |call: &Call| call.method == "session/prompt" && call.session.as_deref() == Some(session);
        if self.calls.values().any(is_busy) {
            self.calls.retain(|_, call| !is_busy(call));
            let params = json!({"sessionId": session});
            out.to_agent.push(json!({"jsonrpc": "2.0", "method": "session/cancel", "params": params}));
        }
    }

    fn seat_says(&mut self, seat: u64, line: Value, out: &mut Routed) {
        let (Some(method), Some(id)) = (string(&line, "method").map(str::to_owned), line.get("id").cloned()) else {
            // An answer, or something nobody answers.
            return out.to_agent.push(line);
        };
        if method == "initialize" {
            if let Some(hello) = &self.hello {
                let mut hello = hello.clone();
                hello["id"] = id;
                return out.to_seats.push((seat, hello));
            }
            self.waiting.push((seat, id.clone()));
            if self.waiting.len() > 1 {
                return;
            }
        }
        let session = string(&line["params"], "sessionId").map(str::to_owned);
        if let Some(session) = session.as_ref().filter(|_| matches!(&*method, "session/load" | "session/resume")) {
            // Its chat may have started over, faster than it left.
            if self.owners.insert(session.clone(), seat).is_some_and(|before| before != seat) {
                self.cancel(session, out);
            }
        }
        self.call(Call { seat, id, method, session }, line, out);
    }

    fn agent_says(&mut self, mut line: Value, out: &mut Routed) {
        if line["method"].is_string() {
            let session = string(&line["params"], "sessionId").unwrap_or_default().to_owned();
            if let Some(seat) = self.owners.get(&session) {
                out.to_seats.push((*seat, line));
            } else if let Some(id) = line.get("id") {
                let error = json!({"code": -32601, "message": "not supported"});
                out.to_agent.push(json!({"jsonrpc": "2.0", "id": id, "error": error}));
            } else if !session.is_empty() {
                if self.early.len() == EARLY {
                    self.early.remove(0);
                }
                self.early.push((session, line));
            }
            return;
        }
        let Some(call) = line["id"].as_u64().and_then(|id| self.calls.remove(&id)) else { return };
        if call.method == "initialize" {
            if line.get("error").is_none() {
                self.hello = Some(line.clone());
            }
            for (seat, id) in std::mem::take(&mut self.waiting) {
                line["id"] = id;
                out.to_seats.push((seat, line.clone()));
            }
            return;
        }
        let made = string(&line["result"], "sessionId").filter(|_| call.method == "session/new").map(str::to_owned);
        line["id"] = call.id;
        out.to_seats.push((call.seat, line));
        if let Some(session) = made {
            let (early, rest) = std::mem::take(&mut self.early).into_iter().partition(|(name, _)| *name == session);
            self.early = rest;
            let early: Vec<_> = early;
            out.to_seats.extend(early.into_iter().map(|(_, line)| (call.seat, line)));
            self.owners.insert(session, call.seat);
        }
    }

    fn leave(&mut self, seat: u64, out: &mut Routed) {
        let left: Vec<_> = self.owners.iter().filter(|(_, owner)| **owner == seat).map(|(s, _)| s.clone()).collect();
        for session in left {
            self.owners.remove(&session);
            self.cancel(&session, out);
            let can = &self.hello.as_ref().unwrap_or(&Value::Null)["result"]["agentCapabilities"];
            if can["sessionCapabilities"]["close"].is_object() {
                // Nobody hears the answer.
                self.called += 1;
                let params = json!({"sessionId": session});
                out.to_agent
                    .push(json!({"jsonrpc": "2.0", "id": self.called, "method": "session/close", "params": params}));
            }
        }
    }
}

async fn run(mut child: Child, mut messages: mpsc::UnboundedReceiver<Msg>) {
    let mut switch = Switch::default();
    let mut seats: HashMap<u64, mpsc::UnboundedSender<Line>> = HashMap::new();
    let mut reader = BufReader::new(child.stdout);
    let mut line = Vec::new();
    let mut status = None;
    loop {
        let mut out = Routed::default();
        tokio::select! {
            message = messages.recv() => match message {
                Some(Msg::Join(id, seat)) => { seats.insert(id, seat); }
                Some(Msg::Say(id, line)) => switch.seat_says(id, line, &mut out),
                Some(Msg::Leave(id)) => {
                    seats.remove(&id);
                    switch.leave(id, &mut out);
                }
                // The last chat is gone, and with this the process.
                None => return,
            },
            read = reader.read_until(b'\n', &mut line) => match read {
                Ok(1..) => {
                    if let Ok(said @ Value::Object(_)) = serde_json::from_slice(&line) {
                        switch.agent_says(said, &mut out);
                    }
                    line.clear();
                }
                _ => break,
            },
            exited = child.process.wait(), if status.is_none() => status = Some(exited),
            // A grandchild can hold the pipe open long after.
            () = tokio::time::sleep(DRAIN), if status.is_some() => break,
        }
        for line in out.to_agent {
            child.lines.send(format!("{line}\n")).ok();
        }
        for (seat, line) in out.to_seats {
            if let Some(seat) = seats.get(&seat) {
                seat.send(Line::Said(line)).ok();
            }
        }
    }
    let (status, complaint) = exit_of(status, &mut child.process, child.complaint).await;
    // Whoever joined in this moment is told as well.
    messages.close();
    while let Some(message) = messages.recv().await {
        if let Msg::Join(id, seat) = message {
            seats.insert(id, seat);
        }
    }
    for seat in seats.values() {
        seat.send(Line::Exited(status.clone(), complaint.clone())).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(switch: &mut Switch, seat: u64, line: Value) -> Routed {
        let mut out = Routed::default();
        switch.seat_says(seat, line, &mut out);
        out
    }

    fn hear(switch: &mut Switch, line: Value) -> Vec<(u64, Value)> {
        let mut out = Routed::default();
        switch.agent_says(line, &mut out);
        out.to_seats
    }

    /// Two chats, `a` of seat 1 and `b` of seat 2, that both number from 1.
    fn two() -> Switch {
        let mut switch = Switch::default();
        assert_eq!(say(&mut switch, 1, json!({"id": 1, "method": "initialize"})).to_agent.len(), 1);
        assert!(say(&mut switch, 2, json!({"id": 1, "method": "initialize"})).to_agent.is_empty());
        let told = hear(&mut switch, json!({"id": 1, "result": {"agentCapabilities": {}}}));
        assert_eq!(told.iter().map(|(seat, _)| *seat).collect::<Vec<_>>(), [1, 2]);
        for (seat, name) in [(1, "a"), (2, "b")] {
            let asked = say(&mut switch, seat, json!({"id": 2, "method": "session/new"}));
            let early = json!({"method": "session/update", "params": {"sessionId": name}});
            assert!(hear(&mut switch, early.clone()).is_empty());
            let told = hear(&mut switch, json!({"id": asked.to_agent[0]["id"], "result": {"sessionId": name}}));
            assert_eq!(told, [(seat, json!({"id": 2, "result": {"sessionId": name}})), (seat, early)]);
        }
        switch
    }

    #[test]
    fn everyone_hears_only_their_own() {
        let mut switch = two();
        let prompt = |name| json!({"id": 3, "method": "session/prompt", "params": {"sessionId": name}});
        let first = say(&mut switch, 1, prompt("a")).to_agent[0]["id"].clone();
        let second = say(&mut switch, 2, prompt("b")).to_agent[0]["id"].clone();
        assert_ne!(first, second);
        let ask = json!({"id": 9, "method": "session/request_permission", "params": {"sessionId": "b"}});
        assert_eq!(hear(&mut switch, ask.clone()), [(2, ask)]);
        assert_eq!(hear(&mut switch, json!({"id": second, "result": {}})), [(2, json!({"id": 3, "result": {}}))]);
        assert_eq!(hear(&mut switch, json!({"id": first, "result": {}})), [(1, json!({"id": 3, "result": {}}))]);
    }

    #[test]
    fn a_chat_that_leaves_stops_only_itself() {
        let mut switch = two();
        for (seat, name) in [(1, "a"), (2, "b")] {
            say(&mut switch, seat, json!({"id": 3, "method": "session/prompt", "params": {"sessionId": name}}));
        }
        let mut out = Routed::default();
        switch.leave(1, &mut out);
        assert_eq!(out.to_agent.len(), 1);
        assert_eq!(
            (&out.to_agent[0]["method"], &out.to_agent[0]["params"]["sessionId"]),
            (&json!("session/cancel"), &json!("a"))
        );
        // And one that comes back before it left is not stopped by that.
        let mut out = say(&mut switch, 3, json!({"id": 1, "method": "session/resume", "params": {"sessionId": "b"}}));
        assert_eq!(out.to_agent[0]["method"], "session/cancel");
        out.to_agent.clear();
        switch.leave(2, &mut out);
        assert!(out.to_agent.is_empty());
        let update = json!({"method": "session/update", "params": {"sessionId": "b"}});
        assert_eq!(hear(&mut switch, update.clone()), [(3, update)]);
    }
}
