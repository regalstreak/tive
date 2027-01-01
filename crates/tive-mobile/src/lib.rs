//! The core for phones: one connection, one replica, and a door for JSON.
//!
//! The app calls [`App::call`] with what the user did, and is told what changed
//! through a callback. Everything it is told is ready to draw.

mod aloud;
#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "ios")]
mod apple;
mod blocks;
mod draw;
mod guard;
mod keys;
mod others;
mod tools;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tive_core::client::Event;
use tive_core::gate::Gate;
use tive_core::remote::{self, Bridge, Tunnels};
use tive_core::replica::{Change, Model, Replica, Start};
use tive_core::stream::{Live, seconds};
use tive_proto::link::Link;
use tive_proto::seal;
use tokio::sync::mpsc::UnboundedSender;

use crate::guard::Guard;
use crate::tools::{Forward, Viewed};

type Told = Arc<dyn Fn(String) + Send + Sync>;

/// A computer this phone was paired with.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Computer {
    id: String,
    name: String,
    #[serde(default)]
    relay: Option<String>,
    /// Until it has worked once.
    #[serde(default)]
    code: Option<String>,
    /// What it seals notifications with.
    #[serde(default)]
    seal: Option<seal::Key>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    key: Option<[u8; 32]>,
    computers: Vec<Computer>,
    current: Option<String>,
    /// Where Google finds this phone, if it wants to be woken.
    push: Option<String>,
}

#[derive(Default)]
struct State {
    stored: Stored,
    replica: Replica,
    /// The answer being written, and whether someone keeps showing more of it.
    live: Option<Live>,
    writing: bool,
    commands: Option<tive_core::client::Commands>,
    wake: Option<UnboundedSender<()>>,
    /// Counts connections, so that a late event of an old one is known as such.
    round: u64,
    /// Asked whether the connection still is one, and not answered yet.
    checking: bool,
    /// It will not be let in, or there is no such chat: nothing to wait for.
    refused: bool,
    gone: bool,
    /// What the screen was told last.
    behind: bool,
    open: Value,
    /// The project whose blocks the bridge tells.
    board_of: Option<String>,
    viewed: Option<Viewed>,
    /// How terminals are to be read; None as they are.
    clear: Option<tools::Clear>,
    tunnels: Option<Tunnels>,
    /// By the port on the computer.
    forwards: HashMap<u16, Forward>,
    /// The way to its files, once one was wanted.
    gate: Option<Gate>,
    /// Computers that are not looked at, and what was told of them last.
    others: Vec<others::Other>,
    others_last: Value,
    /// The user talks with the agent, without hands.
    talk: Option<tive_core::talk::Talk>,
    /// The app is on screen.
    is_seen: bool,
    /// The open chat is to be opened again once somebody looks: opening it is reading it, on all devices.
    owes_open: bool,
    /// When the computer last heard that the user does something here.
    used: Option<std::time::Instant>,
    /// Answers that were tapped on a notification, by what they were asked as.
    answers: HashMap<String, std::sync::mpsc::Sender<Value>>,
}

pub struct App {
    folder: PathBuf,
    /// What this phone is called.
    name: String,
    told: Told,
    guard: Arc<Guard>,
    /// See `guard.rs`. Another one each time the app starts.
    browser_key: Option<String>,
    state: Mutex<State>,
    /// One way to the network for all computers.
    shared: remote::Shared,
    /// The phone saves power.
    is_calm: std::sync::atomic::AtomicBool,
    runtime: tokio::runtime::Runtime,
}

/// How often more of an answer is shown. Its words take longer than this to
/// appear, which the phone draws by itself.
const FRAME: std::time::Duration = std::time::Duration::from_millis(33);

/// So many chats can be read without a connection.
const MOST_CHATS: usize = 40;

/// Whether an id can be the name of a file.
fn is_name(id: &str) -> bool {
    !id.is_empty() && id.len() < 100 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl State {
    fn follow_answer(&mut self, changes: &[Change]) {
        for change in changes {
            let messages = &self.replica.messages;
            match change {
                Change::Reset => self.live = None,
                Change::Inserted { at, count } if *count == 1 => {
                    Live::follow(&mut self.live, messages, *at, true, seconds());
                }
                Change::Updated(at) => Live::follow(&mut self.live, messages, *at, false, seconds()),
                _ => {}
            }
        }
    }

    /// What is on screen may be old, and something newer is on its way.
    fn is_behind(&self) -> bool {
        let waits = !self.replica.connected || self.checking || (self.replica.is_loading() && !self.gone);
        self.commands.is_some() && !self.refused && waits
    }

    fn tell_behind(&mut self, updates: &mut Vec<Value>) {
        let behind = self.is_behind();
        if std::mem::replace(&mut self.behind, behind) != behind {
            updates.push(json!({"t": "behind", "behind": behind}));
        }
    }

    /// Wants to hear of the blocks of the project that is open, and of no other, to save data.
    fn follow_board(&mut self) {
        let folder = self.replica.meta.cwd.clone().filter(|_| self.replica.can("board"));
        if folder.is_some() && folder != self.board_of {
            self.replica.request(json!({"type": "board_follow", "folder": folder}));
            self.board_of = folder;
        }
    }

    /// Says what is open in the project, if that is something else than before.
    fn tell_open(&mut self, arranged: bool, updates: &mut Vec<Value>) {
        if arranged || updates.iter().any(blocks::may_change) {
            let open = blocks::open(&self.replica);
            if open != self.open {
                self.open = open.clone();
                updates.push(open);
            }
        }
    }

    /// Tells the computer how to wake this phone. Returns whether there is
    /// something new to save.
    fn register_push(&mut self) -> bool {
        let Some(current) = self.stored.current.clone() else { return false };
        let is_new = self.stored.computers.iter().any(|computer| computer.id == current && computer.seal.is_none());
        let command = self.push_command(&current);
        let sent = self.commands.as_ref().zip(command).map(|(commands, command)| commands.send(command).is_ok());
        is_new && sent.is_some()
    }

    /// How a computer finds and wakes this phone.
    fn push_command(&mut self, id: &str) -> Option<Value> {
        let computer = self.stored.computers.iter_mut().find(|computer| computer.id == id)?;
        let key = seal::write_key(computer.seal.get_or_insert_with(remote::new_key));
        Some(json!({"type": "register_push", "token": self.stored.push, "key": key}))
    }
}

impl App {
    pub fn start(folder: PathBuf, name: String, told: impl Fn(String) + Send + Sync + 'static) -> Arc<Self> {
        let stored = std::fs::read(folder.join("computers.json")).ok();
        let mut stored: Stored = stored.and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        stored.key.get_or_insert_with(remote::new_key);
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
        let told: Told = Arc::new(told);
        let hex = |key: [u8; 32]| key.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        let browser_key = cfg!(target_os = "ios").then(|| hex(remote::new_key()));
        let app = Arc::new(Self {
            folder,
            name,
            guard: Arc::new(Guard::new(told.clone(), browser_key.clone())),
            browser_key,
            told,
            state: Mutex::new(State { stored, ..State::default() }),
            shared: remote::Shared::default(),
            is_calm: false.into(),
            runtime: runtime.expect("the system can start threads"),
        });
        app.save();
        app.connect();
        app
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self) {
        let body = serde_json::to_vec(&self.lock().stored).unwrap_or_default();
        let partial = self.folder.join("computers.json.tmp");
        std::fs::write(&partial, body)
            .and_then(|()| std::fs::rename(&partial, self.folder.join("computers.json")))
            .ok();
    }

    /// What to show of a computer before it answers.
    fn kept(&self, computer: &str) -> PathBuf {
        self.folder.join(format!("kept-{}.json", computer.get(..16).unwrap_or("none")))
    }

    /// Where the ends of its chats are, to be read without a connection.
    fn chats(&self, computer: &str) -> PathBuf {
        self.folder.join(format!("chats-{}", computer.get(..16).unwrap_or("none")))
    }

    /// Writes down the open chat before it is left, and lets go of the oldest ones.
    fn keep_chat(&self, state: &State) {
        let Some(folder) = state.stored.current.as_ref().map(|id| self.chats(id)) else { return };
        let Some(sid) = state.replica.open.as_deref().filter(|sid| is_name(sid)) else { return };
        if state.replica.is_loading() || state.replica.messages.is_empty() {
            return;
        }
        let (file, kept) = (folder.join(format!("{sid}.json")), state.replica.keep_chat());
        self.runtime.spawn_blocking(move || {
            std::fs::create_dir_all(&folder).ok();
            let partial = file.with_extension("tmp");
            std::fs::write(&partial, kept.to_string()).and_then(|()| std::fs::rename(&partial, &file)).ok();
            let all = std::fs::read_dir(&folder).into_iter().flatten().flatten();
            let mut all: Vec<_> =
                all.filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path()))).collect();
            all.sort();
            let many = all.len().saturating_sub(MOST_CHATS);
            all.into_iter().take(many).for_each(|(_, old)| drop(std::fs::remove_file(old)));
        });
    }

    fn kept_chat(&self, state: &State) -> Option<Value> {
        let sid = state.replica.open.as_deref().filter(|sid| is_name(sid))?;
        let file = self.chats(state.stored.current.as_ref()?).join(format!("{sid}.json"));
        serde_json::from_slice(&std::fs::read(file).ok()?).ok()
    }

    fn tell(&self, updates: Vec<Value>) {
        if !updates.is_empty() {
            (self.told)(Value::Array(updates).to_string());
        }
    }

    fn computers(state: &State) -> Value {
        json!({"t": "computers", "computers": state.stored.computers, "current": state.stored.current})
    }

    /// Connects to the chosen computer, leaving the one before.
    fn connect(self: &Arc<Self>) {
        self.connect_to(None);
    }

    fn connect_to(self: &Arc<Self>, begins: Option<Start>) {
        let mut state = self.lock();
        state.round += 1;
        let round = state.round;
        state.replica = Replica::default();
        let id = state.device();
        state.replica.introduce(&id, &self.name, "phone", &["open", "tell"]);
        state.live = None;
        if let Some(kept) = state.stored.current.as_ref().and_then(|id| std::fs::read(self.kept(id)).ok()) {
            state.replica.restore(serde_json::from_slice(&kept).unwrap_or_default());
        }
        if let Some(mut start) = begins {
            // What was used last may not be on that computer.
            let agents = &state.replica.agents;
            if !agents.is_empty() && !agents.iter().any(|a| a.id == start.agent && a.problem.is_none()) {
                let other = agents.iter().find(|a| a.problem.is_none()).map_or("pi", |a| &*a.id).to_owned();
                start = Start { agent: other, ..Start::default() };
            }
            state.replica.new_chat(start);
        }
        (state.commands, state.wake) = (None, None);
        (state.viewed, state.tunnels, state.gate) = (None, None, None);
        (state.checking, state.refused, state.gone) = (false, false, false);
        state.forwards.clear();
        self.guard.forget();
        let mut updates = vec![Self::computers(&state)];
        updates.extend(draw::everything(&state.replica, state.live.as_ref()));
        state.tell_open(true, &mut updates);
        let current = state.stored.current.clone();
        let computer = state.stored.computers.iter().find(|computer| Some(&computer.id) == current.as_ref());
        let Some((computer, key)) = computer.cloned().zip(state.stored.key) else {
            state.tell_behind(&mut updates);
            drop(state);
            return self.tell(updates);
        };
        let bridge = Bridge {
            id: computer.id,
            relay: computer.relay,
            key,
            name: self.name.clone(),
            code: computer.code,
            from_computer: false,
            also: Vec::new(),
        };
        let _inside = self.runtime.enter();
        let (mut client, wake, tunnels) = remote::connect_sharing(bridge, &self.shared);
        state.tunnels = Some(tunnels);
        (state.commands, state.wake) = (Some(client.commands), Some(wake));
        state.tell_behind(&mut updates);
        updates.push(state.others_told());
        drop(state);
        self.tell(updates);
        self.follow_others();
        let app = self.clone();
        self.runtime.spawn(async move {
            while client.events.ready().await {
                // Many frames can be waiting, as after a pause. They are taken while nobody else
                // can say anything, or that would seem to be for a connection not heard of yet.
                if !app.received(round, std::iter::from_fn(|| client.events.try_recv().ok())) {
                    break;
                }
            }
        });
    }

    /// Shows more of the answer being written, until there is no more of it.
    fn write_on(self: &Arc<Self>) {
        let app = self.clone();
        self.runtime.spawn(async move {
            loop {
                let calm = app.is_calm.load(std::sync::atomic::Ordering::Relaxed);
                tokio::time::sleep(if calm { FRAME * 3 } else { FRAME }).await;
                let mut state = app.lock();
                let State { live, replica, writing, .. } = &mut *state;
                let text = live.as_ref().and_then(|live| replica.messages.iter().rfind(|m| m.id == live.id));
                let (Some(current), Some(message)) = (live.as_mut(), text) else {
                    *writing = false;
                    return;
                };
                let from = current.stream.settled();
                let is_new = current.stream.step(&message.text, seconds());
                let update = if is_new { draw::written(replica, current, from) } else { None };
                let is_over = !current.stream.is_behind();
                if is_over {
                    *writing = false;
                    if current.stream.has_ended() {
                        *live = None;
                    }
                }
                drop(state);
                app.tell(update.into_iter().collect());
                if is_over {
                    return;
                }
            }
        });
    }

    fn received(self: &Arc<Self>, round: u64, events: impl IntoIterator<Item = Event>) -> bool {
        let mut state = self.lock();
        if state.round != round {
            return false;
        }
        let mut updates = Vec::new();
        let mut paired = false;
        let mut redrawn = false;
        let mut arranged = false;
        for event in events {
            let changes = match event {
                Event::Connected => {
                    (state.checking, state.refused, state.gone) = (false, false, false);
                    let current = state.stored.current.clone();
                    for computer in state.stored.computers.iter_mut().filter(|c| Some(&c.id) == current.as_ref()) {
                        paired |= computer.code.take().is_some();
                    }
                    paired |= state.register_push();
                    let changes = state.replica.set_connected(true);
                    if !state.is_seen {
                        state.owes_open |= state.replica.put_off_open();
                    }
                    state.view_again();
                    changes
                }
                Event::Disconnected(why) => {
                    updates.push(json!({"t": "lost", "why": why}));
                    state.replica.set_connected(false)
                }
                Event::Refused(why) => {
                    updates.push(json!({"t": "refused", "why": why}));
                    state.refused = true;
                    state.replica.set_connected(false)
                }
                Event::Frame(frame) => {
                    match frame["type"].as_str() {
                        Some("pong") => state.checking = false,
                        // What came of an answer that was given on a notification.
                        Some("answered") => {
                            let asked = frame["id"].as_str().unwrap_or_default().to_owned();
                            if let Some(waiter) = state.answers.remove(&asked) {
                                waiter.send(frame.clone()).ok();
                            }
                        }
                        Some("error") if frame["cmd"] == "open" => state.gone = true,
                        // A new connection, which follows nothing yet.
                        Some("hello") => state.board_of = None,
                        // Rows go on as they are; the rest of the view stays as it was.
                        Some("view_rows") => {
                            if !state.replica.apply(frame.clone()).is_empty() {
                                let mut rows = frame;
                                rows["t"] = "rows".into();
                                updates.push(rows);
                            }
                            continue;
                        }
                        _ => {}
                    }
                    state.replica.apply(frame)
                }
            };
            for change in &changes {
                if let Change::Terminal(frame) = change {
                    redrawn |= state.terminal(frame, &mut updates);
                }
                arranged |= matches!(change, Change::Layouts | Change::Layout(_) | Change::Board);
            }
            state.follow_answer(&changes);
            draw::changes(&state.replica, state.live.as_ref(), changes, &mut updates);
        }
        // Once for all that came at once.
        updates.extend(state.screen().filter(|_| redrawn));
        state.follow_board();
        state.tell_open(arranged, &mut updates);
        state.tell_behind(&mut updates);
        Self::flush(&mut state);
        let is_behind = state.live.as_ref().is_some_and(|live| live.stream.is_behind());
        let starts = is_behind && !std::mem::replace(&mut state.writing, is_behind);
        drop(state);
        if starts {
            self.write_on();
        }
        if paired {
            self.save();
        }
        self.tell(updates);
        true
    }

    /// Hands whatever the replica wants to say to the connection.
    fn flush(state: &mut State) {
        let commands = state.replica.take_outbox();
        if let Some(connection) = &state.commands {
            for command in commands {
                connection.send(command).ok();
            }
        }
    }

    /// What the user did. Most are answered through the callback.
    pub fn call(self: &Arc<Self>, call: &str) -> String {
        let Ok(call) = serde_json::from_str::<Value>(call) else { return "null".into() };
        let text = |key: &str| call[key].as_str().unwrap_or_default().to_owned();
        let optional = |key: &str| call[key].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
        match text("do").as_str() {
            // What a link says, before anything is done with it.
            "read_link" => {
                let link = Link::parse(&text("link"));
                let key = link.as_ref().and_then(|link| remote::fingerprint(&link.bridge));
                let Some((link, key)) = link.zip(key) else {
                    return json!({"error": "That is not a code of Tive"}).to_string();
                };
                let state = self.lock();
                let known = state.stored.computers.iter().find(|computer| computer.id == link.bridge);
                return json!({"name": link.name, "key": key, "known": known.map(|known| &known.name)}).to_string();
            }
            "pair" => {
                let Some(link) = Link::parse(&text("link")) else {
                    return json!({"error": "That is not a code of Tive"}).to_string();
                };
                let mut state = self.lock();
                state.stored.computers.retain(|computer| computer.id != link.bridge);
                state.stored.current = Some(link.bridge.clone());
                let computer = Computer {
                    id: link.bridge,
                    name: link.name.clone(),
                    relay: link.relay,
                    code: Some(link.code),
                    seal: None,
                };
                state.stored.computers.push(computer);
                drop(state);
                self.save();
                self.connect();
                return json!({"name": link.name}).to_string();
            }
            "select" => {
                self.lock().stored.current = optional("id");
                self.save();
                // With `new` a chat begins there, instead of the last one being shown again.
                self.connect_to(call.get("new").map(start_of));
            }
            "forget" => {
                let id = text("id");
                std::fs::remove_file(self.kept(&id)).ok();
                std::fs::remove_dir_all(self.chats(&id)).ok();
                let mut state = self.lock();
                state.stored.computers.retain(|computer| computer.id != id);
                if state.stored.current.as_ref() == Some(&id) {
                    state.stored.current = state.stored.computers.first().map(|computer| computer.id.clone());
                }
                drop(state);
                self.save();
                self.connect();
            }
            // Where Google finds this phone; without one it is left alone.
            "push" => {
                let mut state = self.lock();
                let token = optional("token");
                if state.stored.push != token {
                    state.stored.push = token;
                    if state.replica.connected {
                        state.register_push();
                    }
                    drop(state);
                    self.save();
                }
            }
            // A notification that only one of the computers can have sent.
            "open_seal" => {
                let state = self.lock();
                let opened = state.stored.computers.iter().find_map(|computer| {
                    let text = seal::open(computer.seal.as_ref()?, &text("sealed"))?;
                    let mut notice: Value = serde_json::from_str(&text).ok()?;
                    notice["computer"] = computer.id.clone().into();
                    Some(notice)
                });
                return opened.unwrap_or_default().to_string();
            }
            // An answer tapped or typed on a notification, before the app is open
            // at all. It waits, as nobody would see what came of it otherwise.
            "answer" => return self.answer(&call).to_string(),
            // How many agents need the user and work, for what shows it while the app is not open.
            "glance" => return self.glance().to_string(),
            "calm" => self.is_calm.store(call["on"] == true, std::sync::atomic::Ordering::Relaxed),
            // The app came to the front, or the network changed.
            "wake" => {
                let mut state = self.lock();
                let asked = state.wake.as_ref().is_some_and(|wake| wake.send(()).is_ok());
                state.checking = asked && state.replica.connected;
                state.is_seen = call["seen"] != false;
                if state.is_seen && std::mem::take(&mut state.owes_open) {
                    state.replica.open_again();
                    Self::flush(&mut state);
                }
                state.wake_others();
                let mut updates = Vec::new();
                state.tell_behind(&mut updates);
                drop(state);
                self.tell(updates);
                self.follow_others();
            }
            // The app left the screen, after which it can end at any time.
            "keep" => {
                let mut state = self.lock();
                (state.is_seen, state.used) = (false, None);
                state.leave_others();
                drop(state);
                let app = self.clone();
                self.keep_chat(&self.lock());
                self.runtime.spawn_blocking(move || {
                    let state = app.lock();
                    let Some(id) = state.stored.current.clone().filter(|_| !state.replica.sessions.is_empty()) else {
                        return;
                    };
                    let kept = state.replica.keep();
                    drop(state);
                    std::fs::write(app.kept(&id), kept.to_string()).ok();
                });
            }
            // A new screen wants everything there is.
            "all" => {
                let state = self.lock();
                let mut updates = vec![Self::computers(&state)];
                updates.extend(draw::everything(&state.replica, state.live.as_ref()));
                updates.push(json!({"t": "behind", "behind": state.behind}));
                updates.push(blocks::open(&state.replica));
                updates.push(state.others_told());
                drop(state);
                self.tell(updates);
            }
            "terminal_view" | "terminal_leave" | "terminal_key" | "terminal_paste" | "terminal_picture"
            | "terminal_scroll" | "terminal_go" | "terminal_let_go" | "terminal_pick_all" => {
                self.terminal(&call);
            }
            "terminal_pick" | "terminal_stretch" | "terminal_picked" | "terminal_seek" | "terminal_seek_on"
            | "terminal_lead" => return self.touch(&call).to_string(),
            // The row of keys, as it is or once it is changed.
            "keys" => return keys::Bar::load(&self.folder).change(&call["change"]).to_string(),
            "terminal_clear" => {
                let mut state = self.lock();
                state.clear = Some(tools::Clear::read(&call));
                let screen = state.screen();
                drop(state);
                self.tell(screen.into_iter().collect());
            }
            "talk" => return aloud::talk(&mut self.lock(), &call).to_string(),
            "spoken" => {
                let state = self.lock();
                let message = state.replica.messages.iter().find(|message| message.id == text("message"));
                return Value::from(message.map(|one| tive_core::markdown::spoken(&one.text))).to_string();
            }
            "terminal_text" => return Value::from(self.terminal_text()).to_string(),
            "forward" => {
                let port = call["port"].as_u64().and_then(|port| u16::try_from(port).ok());
                let here = port.and_then(|port| self.forward(port, call["foreign"] == true));
                return json!({"port": here}).to_string();
            }
            "address" => {
                let more: Vec<_> =
                    ["entry", "thumb", "dropped"].into_iter().filter_map(|key| Some((key, optional(key)?))).collect();
                let more: Vec<_> = more.iter().map(|(key, value)| (*key, &**value)).collect();
                return json!({"address": self.address(&text("path"), &more)}).to_string();
            }
            "reach" => self.guard.answer(call["id"].as_u64().unwrap_or(0), call["allow"] == true),
            "browser_key" => return json!(self.browser_key).to_string(),
            "stop_forwarding" => self.stop_forwarding(),
            "diff" => return draw::diff(&text("diff"), &text("path")).to_string(),
            _ => self.act(&call),
        }
        "null".into()
    }

    /// How long an answer on a notification waits for the computer to be there,
    /// and then for it to say what came of it.
    const REACH: std::time::Duration = std::time::Duration::from_secs(25);
    const ANSWERED: std::time::Duration = std::time::Duration::from_secs(15);

    /// A phone gives an app that is not open half a minute at most.
    const GLANCED: std::time::Duration = std::time::Duration::from_secs(15);

    /// An answer on a notification. The app may not be open at all, in which
    /// case this is the first it hears of the computer.
    fn answer(&self, call: &Value) -> Value {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = format!("notice{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let (sender, heard) = std::sync::mpsc::channel();
        self.lock().answers.insert(id.clone(), sender);
        let mut command = json!({"type": "notice_answer", "id": id, "sid": call["sid"]});
        for key in ["dialog", "value", "text"] {
            if let Some(given) = call.get(key).filter(|given| given.is_string()) {
                command[key] = given.clone();
            }
        }
        // It can be about a computer that is not the one looked at.
        let elsewhere = {
            let state = self.lock();
            let named = call["computer"].as_str().filter(|id| state.stored.current.as_deref() != Some(id));
            named.and_then(|id| state.stored.computers.iter().find(|computer| computer.id == id).cloned())
        };
        if let Some(computer) = elsewhere {
            self.lock().answers.remove(&id);
            return match self.runtime.block_on(self.answer_there(computer, command)) {
                Some(frame) if frame["ok"] == true => json!({"ok": true}),
                Some(frame) => json!({"ok": false, "why": frame["why"]}),
                None => json!({"ok": false, "why": "unreachable"}),
            };
        }
        let sent = {
            let until = std::time::Instant::now() + Self::REACH;
            loop {
                {
                    let state = self.lock();
                    if state.replica.connected
                        && let Some(commands) = &state.commands
                    {
                        break commands.send(command).is_ok();
                    }
                }
                if std::time::Instant::now() >= until {
                    break false;
                }
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
        };
        let answer = sent.then(|| heard.recv_timeout(Self::ANSWERED).ok()).flatten();
        self.lock().answers.remove(&id);
        match answer {
            Some(frame) if frame["ok"] == true => json!({"ok": true}),
            Some(frame) => json!({"ok": false, "why": frame["why"]}),
            None => json!({"ok": false, "why": "unreachable"}),
        }
    }

    /// Tells a computer that is not looked at, over a connection only for that.
    async fn answer_there(&self, computer: Computer, command: Value) -> Option<Value> {
        let id = command["id"].clone();
        let is_it = |frame: Value| (frame["type"] == "answered" && frame["id"] == id).then_some(frame);
        self.visit(computer, Some(command), Self::REACH + Self::ANSWERED, is_it).await
    }

    /// Asks every computer who needs the user and who works, over connections only for that. No chat
    /// is opened and nobody counts as looking, so nothing is read by it. Those that cannot be reached are left out.
    fn glance(self: &Arc<Self>) -> Value {
        let computers = self.lock().stored.computers.clone();
        // One that never let us in needs its code, which works once.
        let asked = computers.into_iter().filter(|computer| computer.code.is_none()).map(|computer| {
            let (app, id) = (self.clone(), computer.id.clone());
            self.runtime.spawn(async move {
                let count = |frame: Value| {
                    let is_list = frame["type"] == "sessions";
                    let mut replica = Replica::default();
                    replica.apply(frame);
                    let [needs, works, ..] = tive_core::replica::roster(&replica.sessions).map(|rows| rows.len());
                    is_list.then(|| json!({"id": id, "needs": needs, "works": works}))
                };
                app.visit(computer, None, Self::GLANCED, count).await
            })
        });
        let asked: Vec<_> = asked.collect();
        let told = asked.into_iter().filter_map(|one| self.runtime.block_on(one).ok().flatten());
        told.collect()
    }

    /// A connection to a computer of its own, until `pick` has what it came for.
    async fn visit<T>(
        &self,
        computer: Computer,
        command: Option<Value>,
        most: std::time::Duration,
        pick: impl Fn(Value) -> Option<T>,
    ) -> Option<T> {
        let bridge = Bridge {
            id: computer.id,
            relay: computer.relay,
            key: self.lock().stored.key?,
            name: self.name.clone(),
            code: None,
            from_computer: false,
            also: Vec::new(),
        };
        let (mut client, _wake, _tunnels) = remote::connect_sharing(bridge, &self.shared);
        let picked = async {
            while let Some(event) = client.events.recv().await {
                match event {
                    Event::Connected => {
                        if let Some(command) = &command {
                            client.commands.send(command.clone()).ok()?;
                        }
                    }
                    Event::Frame(frame) => {
                        if let Some(it) = pick(frame) {
                            return Some(it);
                        }
                    }
                    Event::Refused(_) => return None,
                    Event::Disconnected(_) => {}
                }
            }
            None
        };
        tokio::time::timeout(most, picked).await.ok().flatten()
    }

    /// Something about chats.
    fn act(&self, call: &Value) {
        let text = |key: &str| call[key].as_str().unwrap_or_default();
        let optional = |key: &str| call[key].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
        let mut state = self.lock();
        state.gone &= text("do") != "open";
        // Then computers make no noise; see `attention.rs` in the bridge.
        let is_news = state.used.is_none_or(|at| at.elapsed() > std::time::Duration::from_secs(40));
        if state.is_seen && state.replica.connected && is_news {
            state.used = Some(std::time::Instant::now());
            state.replica.request(json!({"type": "used", "phone": true}));
        }
        if matches!(text("do"), "open" | "new" | "branch" | "branch_chat") {
            self.keep_chat(&state);
        }
        let replica = &mut state.replica;
        let changes = match text("do") {
            "open" => {
                let mut changes = replica.open(text("sid"));
                if let Some(kept) = Some(()).filter(|()| !changes.is_empty()).and_then(|()| self.kept_chat(&state)) {
                    changes.extend(state.replica.show_kept(kept));
                }
                changes
            }
            "new" => replica.new_chat(start_of(call)),
            "branch_chat" => replica.branch_chat(text("sid")),
            "branch" => replica.branch(text("message"), call["edit"] == true),
            "ask_back" => {
                replica.ask_back(text("message"));
                Vec::new()
            }
            "go_back" => {
                replica.go_back(text("message"), call["chat"] == true, call["files"] == true);
                vec![tive_core::replica::Change::Meta]
            }
            "stay" => {
                replica.going = None;
                vec![tive_core::replica::Change::Meta]
            }
            "say_again" => {
                let attachments = call["attachments"].as_array().cloned().unwrap_or_default();
                replica.say_again(text("message"), text("text"), attachments, call["files"] == true);
                vec![tive_core::replica::Change::Meta]
            }
            "send" => {
                let files = call["attachments"].as_array().cloned().unwrap_or_default();
                match call["whenDone"].as_bool() {
                    Some(when_done) => replica.say(text("text"), files, when_done),
                    None => replica.send(text("text"), files),
                }
            }
            "earlier" => {
                replica.load_earlier();
                Vec::new()
            }
            "back_to" => {
                replica.load_back_to(call["at"].as_u64().unwrap_or(0) as usize);
                Vec::new()
            }
            // The view of a plugin that is on screen, if any, and those that lie in it.
            "look" => {
                let also =
                    call["also"].as_array().into_iter().flatten().filter_map(|id| id.as_str().map(str::to_owned));
                let wide = call["wide"] == true;
                let views: Vec<_> = optional("view").into_iter().chain(also).collect();
                let known: Vec<_> = views.iter().filter(|id| replica.seen.contains_key(*id)).cloned().collect();
                replica.look_at_all(views.into_iter().map(|id| (id, wide)).collect());
                known.into_iter().map(tive_core::replica::Change::View).collect()
            }
            "want" => {
                let at = |key: &str| call[key].as_u64().unwrap_or(0) as usize;
                replica.want_rows(text("view"), text("list"), at("from")..at("to"));
                Vec::new()
            }
            // About the open chat.
            "command" => {
                replica.command(text("kind"), call["fields"].clone());
                Vec::new()
            }
            "give_secret" => {
                replica.give_secret(text("value"));
                Vec::new()
            }
            // What was used in a view may be about this screen only.
            "request" if call["command"]["type"] == "view_event" => {
                let mut command = call["command"].clone();
                let (action, value) = (command["action"].take(), command["value"].take());
                let view = command["view"].as_str().unwrap_or_default().to_owned();
                let Some(seen) = replica.seen.get_mut(&view) else { return };
                let before = seen.changes;
                let left = seen.act(&action, value);
                let is_new = seen.changes != before;
                if let Some((action, value)) = left {
                    (command["action"], command["value"]) = (action, value);
                    replica.request(command);
                }
                is_new.then_some(tive_core::replica::Change::View(view)).into_iter().collect()
            }
            "request" => {
                replica.request(call["command"].clone());
                Vec::new()
            }
            _ => Vec::new(),
        };
        let mut updates = Vec::new();
        state.follow_answer(&changes);
        draw::changes(&state.replica, state.live.as_ref(), changes, &mut updates);
        state.tell_open(false, &mut updates);
        state.tell_behind(&mut updates);
        Self::flush(&mut state);
        drop(state);
        self.tell(updates);
    }
}

/// What the user starts a chat with.
fn start_of(call: &Value) -> Start {
    let optional = |key: &str| call[key].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
    Start {
        cwd: optional("cwd"),
        agent: optional("agent").unwrap_or_else(|| "pi".into()),
        model: Model::deserialize(&call["model"]).ok(),
        thinking: optional("thinking"),
        access: optional("access"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> (Arc<App>, Arc<Mutex<Vec<Value>>>, PathBuf) {
        let folder =
            std::env::temp_dir().join(format!("tive-mobile-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&folder).unwrap();
        let told = Arc::new(Mutex::new(Vec::new()));
        let heard = told.clone();
        let app = App::start(folder.clone(), "Pixel".into(), move |updates| {
            let updates: Vec<Value> = serde_json::from_str(&updates).unwrap();
            heard.lock().unwrap().extend(updates);
        });
        (app, told, folder)
    }

    #[test]
    fn chats_and_streaming_come_out_ready_to_draw() {
        let (app, told, folder) = app();
        app.act(&json!({"do": "open", "sid": "s"}));
        let message = json!({"id": "a", "role": "assistant", "text": "**é** x"});
        let frames = [
            json!({"type": "sessions", "sessions": [{"sid": "s", "name": "Hi", "agent": "codex"}]}),
            json!({"type": "session", "sid": "s", "seq": 1, "meta": {"busy": true}, "messages": [message]}),
            json!({"type": "a", "sid": "s", "seq": 2, "id": "a", "text": " `y`"}),
        ];
        assert!(app.received(1, frames.into_iter().map(Event::Frame)));
        assert!(!app.received(0, []), "events of an old connection are ignored");
        let told = told.lock().unwrap();
        let last = |t: &str| told.iter().rfind(|update| update["t"] == t).unwrap_or_else(|| panic!("no {t}"));
        assert_eq!(last("sessions")["sessions"][0]["agent"], "codex");
        assert_eq!(last("meta")["meta"]["busy"], true);
        let block = &last("update")["message"]["blocks"][0];
        assert_eq!(block["text"], "é x y");
        // Kotlin counts UTF-16, where é is one.
        assert_eq!(block["spans"][0], json!([0, 1, "b", null]));
        assert_eq!(block["spans"][1], json!([4, 5, "c", null]));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn views_of_plugins_come_out_ready_to_draw() {
        let (app, told, folder) = app();
        let views = json!({"type": "views", "views": [{"id": "v", "plugin": "p", "title": "Mine"}]});
        assert!(app.received(1, vec![Event::Frame(views)]));
        app.act(&json!({"do": "look", "view": "v"}));
        let tree = json!({"type": "column", "children": [{"type": "markdown", "text": "**a**"},
            {"type": "code", "text": "let a = 1;", "language": "rs"}, {"type": "list", "id": "l", "count": 3, "version": 1}]});
        let rows = json!({"type": "view_rows", "view": "v", "list": "l", "from": 0, "version": 1, "rows": [{"id": 1}]});
        let shown = json!({"type": "view_shown", "view": "v", "seq": 1, "tree": tree});
        assert!(app.received(1, [shown, rows].into_iter().map(Event::Frame)));
        let told = told.lock().unwrap();
        let last = |t: &str| told.iter().rfind(|update| update["t"] == t).unwrap_or_else(|| panic!("no {t}"));
        let parts = &last("view")["tree"]["children"];
        assert_eq!(parts[0]["blocks"][0]["spans"][0], json!([0, 1, "b", null]));
        assert_eq!(parts[1]["lines"][0][0], "let a = 1;");
        assert_eq!((&last("rows")["rows"][0]["id"], &last("rows")["list"]), (&json!(1), &json!("l")));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_may_be_old_is_marked_until_it_is_known_to_be_current() {
        let (app, told, folder) = app();
        app.call(r#"{"do": "pair", "link": "tive://pair?bridge=zz&code=1&name=Mac"}"#);
        // What becomes of the real attempt is of no interest.
        app.lock().round += 1;
        let round = app.lock().round;
        let behind = || {
            let told = told.lock().unwrap();
            told.iter().rfind(|update| update["t"] == "behind").map(|update| update["behind"] == true)
        };
        let hear = |event| assert!(app.received(round, vec![event]));
        hear(Event::Connected);
        assert_ne!(behind(), Some(true));
        app.act(&json!({"do": "open", "sid": "s"}));
        assert_eq!(behind(), Some(true));
        hear(Event::Frame(json!({"type": "session", "sid": "s", "seq": 1, "meta": {}, "messages": []})));
        assert_eq!(behind(), Some(false));

        // Whether it still is one is asked for, and may have an end of its own.
        let (wake, _asked) = tokio::sync::mpsc::unbounded_channel();
        app.lock().wake = Some(wake);
        app.call(r#"{"do": "wake"}"#);
        assert_eq!(behind(), Some(true));
        hear(Event::Frame(json!({"type": "pong"})));
        assert_eq!(behind(), Some(false));

        // A chat that is not there will not be answered, nor a phone let in.
        app.act(&json!({"do": "open", "sid": "nothing"}));
        assert_eq!(behind(), Some(true));
        hear(Event::Frame(json!({"type": "error", "cmd": "open", "message": "no such session"})));
        assert_eq!(behind(), Some(false));
        hear(Event::Disconnected("gone".into()));
        assert_eq!(behind(), Some(true));
        hear(Event::Refused("no".into()));
        assert_eq!(behind(), Some(false));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_chat_is_not_read_by_a_connection_that_nobody_looks_at() {
        let (app, _, folder) = app();
        app.call(r#"{"do": "pair", "link": "tive://pair?bridge=zz&code=1&name=Mac"}"#);
        app.lock().round += 1;
        let round = app.lock().round;
        app.act(&json!({"do": "open", "sid": "s"}));
        app.received(round, vec![Event::Connected]);
        assert!(app.lock().owes_open);
        app.call(r#"{"do": "wake", "seen": false}"#);
        assert!(app.lock().owes_open);
        app.call(r#"{"do": "wake"}"#);
        assert!(!app.lock().owes_open, "now somebody looks");
        app.received(round, vec![Event::Disconnected("gone".into()), Event::Connected]);
        assert!(!app.lock().owes_open, "it was opened at once");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn notifications_open_for_the_computer_that_sealed_them() {
        let (app, _, folder) = app();
        app.call(r#"{"do": "pair", "link": "tive://pair?bridge=zz&code=1&name=Mac"}"#);
        app.call(r#"{"do": "push", "token": "t"}"#);
        app.lock().register_push();
        let key = app.lock().stored.computers[0].seal.expect("made when first needed");
        let open = |sealed: String| -> Value {
            serde_json::from_str(&app.call(&json!({"do": "open_seal", "sealed": sealed}).to_string())).unwrap()
        };
        let notice = open(seal::seal(&key, r#"{"sid": "s"}"#).unwrap());
        assert_eq!(notice, json!({"sid": "s", "computer": "zz"}));
        assert_eq!(open(seal::seal(&[9; 32], r#"{"sid": "s"}"#).unwrap()), Value::Null);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_link_is_read_without_pairing() {
        let (app, _, folder) = app();
        app.call(r#"{"do": "pair", "link": "tive://pair?bridge=zz&code=1&name=Mac"}"#);
        let read = |link: &str| -> Value {
            serde_json::from_str(&app.call(&json!({"do": "read_link", "link": link}).to_string())).unwrap()
        };
        let key = "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c";
        let link = read(&format!("tive://pair?bridge={key}&code=1&name=Other"));
        assert_eq!(link, json!({"name": "Other", "key": "ea4a 6c63 e29c 520a", "known": null}));
        assert!(read("tive://pair?bridge=zz&code=1").get("error").is_some(), "that is no key");
        let state = app.lock();
        assert_eq!((state.stored.current.as_deref(), state.stored.computers.len()), (Some("zz"), 1));
        drop(state);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn computers_are_kept_and_nonsense_is_refused() {
        let (app, told, folder) = app();
        assert!(app.call(r#"{"do": "pair", "link": "hello"}"#).contains("error"));
        assert_eq!(app.call(r#"{"do": "pair", "link": "tive://pair?bridge=zz&code=1&name=Mac"}"#), r#"{"name":"Mac"}"#);
        let key = app.lock().stored.key;
        drop(app);
        let stored: Stored = serde_json::from_slice(&std::fs::read(folder.join("computers.json")).unwrap()).unwrap();
        assert_eq!((stored.key, stored.computers[0].name.as_str()), (key, "Mac"));
        assert!(told.lock().unwrap().iter().any(|update| update["t"] == "computers"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
