//! What agents ask of secrets, and what the user says to that. The secrets themselves
//! are in `crate::secrets`: here they are only given and passed on, never looked at.
//!
//! `secret_ask {name, host, how, why}` has a card shown on which the user types it, and
//! `secret_give {sid, id, value}` is what that card sends. No frame has a value in it on
//! its way out. `secret_request` is made here, once the user allowed it to the chat.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tive_proto::NOTICE;

use super::{Msg, State, brief, string, text_of};
use crate::secrets::{self, Ask, Hidden, How};
use crate::{log, now_ms};

/// How the ids of these questions begin.
const OURS: &str = "tive-secret-";
const ONCE: &str = "Allow once";
const ALWAYS: &str = "Allow in this chat";
const NO: &str = "No";
/// Whoever waits asks again sooner than this.
const WAITS: Duration = Duration::from_secs(3);

struct Secret {
    /// The project it is for. Others do not know of it.
    folder: PathBuf,
    name: String,
    host: String,
    how: How,
    value: Hidden,
    /// Chats that may read with it, and those that may also change things.
    reads: HashSet<String>,
    changes: HashSet<String>,
    given: i64,
    used: Option<i64>,
}

enum Wants {
    /// The user is to type it.
    Value { folder: PathBuf, host: String, how: How, why: String, waited: Instant },
    /// A request, and who waits for what comes back.
    Request { conn: u64, command: Value, says: String, changes: bool, host: String },
}

struct Asked {
    id: String,
    sid: String,
    name: String,
    wants: Wants,
}

#[derive(Default)]
pub(super) struct Secrets {
    all: Vec<Secret>,
    asked: Vec<Asked>,
    /// What the user said no to, by chat and name, until it is asked for anew.
    refused: HashSet<(String, String)>,
}

impl Secrets {
    fn get(&mut self, folder: &std::path::Path, name: &str) -> Option<&mut Secret> {
        self.all.iter_mut().find(|one| one.folder == folder && one.name == name)
    }
}

/// Whether a question is one of these.
pub(super) fn is_ours(dialog: &Value) -> bool {
    text_of(dialog, "id").starts_with(OURS)
}

impl State {
    /// The commands about secrets. False if it is none of them.
    pub(super) fn secret_command(&mut self, conn: u64, command: &Value) -> bool {
        let sid = text_of(command, "sid").to_owned();
        let done = match text_of(command, "type") {
            "secrets" => Ok(self.secret_list(&sid, command)),
            "secret_ask" => self.secret_ask(&sid, command),
            "secret_request" => match self.secret_request(conn, &sid, command) {
                Ok(()) => return true,
                Err(why) => Err(why),
            },
            "secret_forget" => self.secret_forget(&sid, command),
            _ => return false,
        };
        let frame = done.unwrap_or_else(
            |(code, why)| json!({"type": "error", "cmd": command["type"], "sid": sid, "code": code, "message": why}),
        );
        let mut frame = frame;
        frame["id"] = command["id"].clone();
        self.send(conn, &frame);
        true
    }

    fn secret_list(&mut self, sid: &str, command: &Value) -> Value {
        let folder = self.project_of(sid, command);
        let here = self.secrets.all.iter().filter(|one| Some(&one.folder) == folder.as_ref());
        let all: Vec<_> = here
            .map(|one| {
                json!({"name": one.name, "host": one.host, "how": one.how.says(), "given": one.given, "used": one.used,
                    "allowed": one.reads.contains(sid)})
            })
            .collect();
        json!({"type": "secrets", "secrets": all})
    }

    /// Answers how it stands: `given`, `asked` or `refused`. With `again`, whoever asks
    /// waits for an answer and does not want another card.
    fn secret_ask(&mut self, sid: &str, command: &Value) -> Result<Value, Refusal> {
        let wrong = |why: String| ("bad_request", why);
        let name = secrets::name(text_of(command, "name")).map_err(wrong)?;
        let host = secrets::host(text_of(command, "host")).map_err(wrong)?;
        let how = How::parse(text_of(command, "how")).map_err(wrong)?;
        if sid.is_empty() || !self.ensure_session(sid) {
            return Err(("not_allowed", "only a chat of Tive can ask, as the user answers there".into()));
        }
        let folder = self.project_of(sid, command).unwrap_or_default();
        let says = |state: &str| Ok(json!({"type": "secret_asked", "name": name, "state": state}));
        if self.secrets.get(&folder, &name).is_some_and(|one| one.host == host && one.how == how) {
            return says("given");
        }
        let key = (sid.to_owned(), name.clone());
        let open = self.secrets.asked.iter_mut().filter(|one| one.sid == sid && one.name == name);
        for one in open {
            if let Wants::Value { waited, host: there, how: way, .. } = &mut one.wants
                && (&*there, &*way) == (&host, &how)
            {
                *waited = Instant::now();
                return says("asked");
            }
        }
        if command["again"] == true {
            return says(if self.secrets.refused.contains(&key) { "refused" } else { "gone" });
        }
        self.secrets.refused.remove(&key);
        // Another host for the same name is another question, instead of the one before.
        let is_old = |one: &Asked| one.sid == sid && one.name == name && matches!(one.wants, Wants::Value { .. });
        let old: Vec<_> = self.secrets.asked.extract_if(.., |one| is_old(one)).collect();
        old.iter().for_each(|one| self.close_secret_ask(&one.sid, &one.id));
        let why = brief(text_of(command, "why"));
        let wants = Wants::Value { folder, host: host.clone(), how: how.clone(), why, waited: Instant::now() };
        self.ask_about_secret(sid, &name, wants);
        says("asked")
    }

    fn secret_request(&mut self, conn: u64, sid: &str, command: &Value) -> Result<(), Refusal> {
        let name = text_of(command, "name").to_owned();
        if sid.is_empty() || !self.ensure_session(sid) {
            return Err(("not_allowed", "only a chat of Tive can use a secret, as the user is asked there".into()));
        }
        let folder = self.project_of(sid, command).unwrap_or_default();
        let Some(secret) = self.secrets.get(&folder, &name) else {
            return Err(("not_found", format!("there is no secret “{name}” here; ask for it with: tive secret ask")));
        };
        let ask = Ask::read(command, &secret.host, &secret.how).map_err(|why| ("bad_request", why))?;
        let changes = ask.changes();
        // Also a chat that may do everything else: this acts for the user somewhere else.
        if (if changes { &secret.changes } else { &secret.reads }).contains(sid) {
            self.make_secret_request(conn, &folder, &name, ask, &command["id"]);
            return Ok(());
        }
        let host = secret.host.clone();
        let wants = Wants::Request { conn, command: command.clone(), says: ask.says(), changes, host };
        self.ask_about_secret(sid, &name, wants);
        Ok(())
    }

    fn make_secret_request(&mut self, conn: u64, folder: &std::path::Path, name: &str, ask: Ask, id: &Value) {
        let Some(secret) = self.secrets.get(folder, name) else { return };
        secret.used = Some(now_ms());
        let (how, value, host) = (secret.how.clone(), secret.value.clone(), secret.host.clone());
        let (hub, id, name) = (self.hub.clone(), id.clone(), name.to_owned());
        tokio::spawn(async move {
            let frame = match ask.make(&name, &how, &value).await {
                Ok(mut frame) => {
                    // Where, but not what: addresses can be private.
                    log!("a secret was used at {host}: {}", frame["status"]);
                    frame["type"] = "secret_answer".into();
                    frame["id"] = id;
                    frame
                }
                Err(why) => json!({"type": "error", "cmd": "secret_request", "id": id, "message": why}),
            };
            hub.send(Msg::Reply { conn, frame });
        });
    }

    fn secret_forget(&mut self, sid: &str, command: &Value) -> Result<Value, Refusal> {
        let (folder, name) = (self.project_of(sid, command).unwrap_or_default(), text_of(command, "name"));
        let before = self.secrets.all.len();
        self.secrets.all.retain(|one| one.folder != folder || one.name != name);
        match self.secrets.all.len() < before {
            true => Ok(json!({"type": "secret_forgotten", "name": name})),
            false => Err(("not_found", format!("there is no secret “{name}” here"))),
        }
    }

    fn ask_about_secret(&mut self, sid: &str, name: &str, wants: Wants) {
        let id = format!("{OURS}{}", uuid::Uuid::new_v4().simple());
        self.secrets.asked.push(Asked { id, sid: sid.to_owned(), name: name.to_owned(), wants });
        self.show_secret_ask(sid);
    }

    /// Those that had to wait for another question.
    pub(super) fn show_secret_asks(&mut self) {
        self.secrets.asked.retain(|one| self.sessions.contains_key(&one.sid));
        let chats: HashSet<_> = self.secrets.asked.iter().map(|one| one.sid.clone()).collect();
        chats.iter().for_each(|sid| self.show_secret_ask(sid));
    }

    fn show_secret_ask(&mut self, sid: &str) {
        let Some(session) = self.sessions.get_mut(sid).filter(|session| session.dialog.is_null()) else { return };
        let Some(one) = self.secrets.asked.iter().find(|one| one.sid == sid) else { return };
        let agent = session.kind.name;
        session.dialog = match &one.wants {
            Wants::Value { host, how, why, .. } => {
                let sent = match how {
                    How::Basic(user) => format!(" as the password of “{user}”"),
                    _ => String::new(),
                };
                let why = if why.is_empty() { String::new() } else { format!("{agent} says why: “{why}”\n\n") };
                json!({"id": one.id, "method": "secret", "title": format!("{agent} needs “{}” for {host}", one.name),
                    "message": format!("{why}Type it here, not in the chat. Tive sends it to {host}{sent} and nowhere else. \
                        {agent} does not get to see it, and it is forgotten when Tive's bridge stops."),
                    "options": [NO], "prefill": ""})
            }
            Wants::Request { says, changes, host, .. } => {
                let title = match changes {
                    true => format!("Send this to {host} with your “{}”?", one.name),
                    false => format!("Let this chat read from {host} with your “{}”?", one.name),
                };
                let options = if *changes { vec![ONCE, ALWAYS, NO] } else { vec![ALWAYS, NO] };
                json!({"id": one.id, "method": "select", "title": title, "message": says, "options": options, "prefill": ""})
            }
        };
        self.emit_meta(sid);
        self.announce(sid);
    }

    /// Takes a question off the screen, if it is the one that is there.
    fn close_secret_ask(&mut self, sid: &str, id: &str) {
        if let Some(session) = self.sessions.get_mut(sid).filter(|session| session.dialog["id"] == *id) {
            session.dialog = Value::Null;
            self.emit_meta(sid);
            self.announce(sid);
        }
        self.show_secret_ask(sid);
    }

    /// Whoever waited for a request gave up, so nobody has to decide about it.
    pub(super) fn secrets_left(&mut self, conn: u64) {
        let is_theirs = |one: &Asked| matches!(&one.wants, Wants::Request { conn: of, .. } if *of == conn);
        let left: Vec<_> = self.secrets.asked.extract_if(.., |one| is_theirs(one)).collect();
        left.iter().for_each(|one| self.close_secret_ask(&one.sid, &one.id));
    }

    /// What was typed on the card. The value goes from the frame to where it is kept.
    pub(super) fn secret_given(&mut self, conn: u64, mut command: Value) {
        let value = Hidden::take(&mut command["value"]);
        let (sid, id) = (text_of(&command, "sid").to_owned(), text_of(&command, "id").to_owned());
        let refused = |why: &str| json!({"type": "error", "cmd": "secret_give", "id": id, "sid": sid, "code": "bad_request", "message": why});
        let is_it = |one: &Asked| one.id == id && one.sid == sid && matches!(one.wants, Wants::Value { .. });
        let Some(at) = self.secrets.asked.iter().position(is_it) else {
            return self.send(conn, &refused("this is not asked for any more"));
        };
        let value = match value {
            Ok(value) => value,
            Err(why) => return self.send(conn, &refused(&why)),
        };
        let Asked { name, wants: Wants::Value { folder, host, how, waited, .. }, .. } = self.secrets.asked.remove(at)
        else {
            return;
        };
        self.secrets.all.retain(|one| one.folder != folder || one.name != name);
        let secret = Secret {
            folder,
            name: name.clone(),
            host: host.clone(),
            how,
            value,
            reads: HashSet::from([sid.clone()]),
            changes: HashSet::new(),
            given: now_ms(),
            used: None,
        };
        self.secrets.all.push(secret);
        self.send(conn, &json!({"type": "secret_given", "id": id, "sid": sid}));
        self.close_secret_ask(&sid, &id);
        let how = format!("The user gave “{name}”. Use it with: tive secret request {name} GET https://{host}/…");
        self.tell_of_secret(&sid, waited, &how);
    }

    /// What was tapped on one of these cards. False if it was another.
    pub(super) fn secret_answered(&mut self, sid: &str, command: &Value) -> bool {
        let Some(session) = self.sessions.get(sid).filter(|session| is_ours(&session.dialog)) else { return false };
        let id = text_of(&session.dialog, "id").to_owned();
        if string(command, "id").is_some_and(|other| other != id) {
            return false;
        }
        let answer = string(command, "value").filter(|_| command["cancelled"] != true).unwrap_or(NO).to_owned();
        let at = self.secrets.asked.iter().position(|one| one.id == id);
        let one = at.map(|at| self.secrets.asked.remove(at));
        self.close_secret_ask(sid, &id);
        let Some(Asked { name, wants, .. }) = one else { return true };
        match wants {
            Wants::Value { waited, .. } => {
                self.secrets.refused.insert((sid.to_owned(), name.clone()));
                self.tell_of_secret(
                    sid,
                    waited,
                    &format!("The user does not want to give “{name}”. Go on without it."),
                );
            }
            Wants::Request { conn, command, changes, .. } => {
                let folder = self.project_of(sid, &command).unwrap_or_default();
                let read = self.secrets.get(&folder, &name).map(|secret| {
                    if answer == ALWAYS {
                        secret.reads.insert(sid.to_owned());
                        if changes {
                            secret.changes.insert(sid.to_owned());
                        }
                    }
                    Ask::read(&command, &secret.host, &secret.how)
                });
                match read {
                    Some(Ok(ask)) if answer == ALWAYS || changes && answer == ONCE => {
                        self.make_secret_request(conn, &folder, &name, ask, &command["id"]);
                    }
                    _ => {
                        let why = "the user does not want this chat to do that";
                        let frame =
                            json!({"type": "error", "cmd": "secret_request", "id": command["id"], "message": why});
                        self.send(conn, &frame);
                    }
                }
            }
        }
        true
    }

    /// Tells the agent, unless it waits for the answer anyway.
    fn tell_of_secret(&mut self, sid: &str, waited: Instant, what: &str) {
        if waited.elapsed() < WAITS {
            return;
        }
        let local = uuid::Uuid::new_v4().to_string();
        let prompt = json!({"type": "prompt", "sid": sid, "text": format!("{NOTICE}{what}"), "localId": local,
            "whenDone": true});
        self.command(0, prompt, false);
    }
}

/// The code of a failure, and why.
type Refusal = (&'static str, String);
