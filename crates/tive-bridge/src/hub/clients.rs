//! Who is connected: every app, phone and program with a name of its own, what it
//! is and what it can do. One of them can be asked to show something, and those of
//! others only come in with a key that the user made (`guests.rs`).

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};

use super::{State, string, text_of};
use crate::guests::{self, Rights};
use crate::hands::{Hands, Needs};

/// What an app said of itself with `introduce`.
#[derive(Clone, Debug, Default)]
pub(super) struct Who {
    /// The same for all connections of one device.
    device: String,
    name: String,
    /// computer, phone, tablet, command or app.
    kind: String,
    version: String,
    can: Vec<String>,
    since: i64,
}

impl Who {
    pub(super) fn does(&self, what: &str) -> bool {
        self.can.iter().any(|can| can.strip_prefix("do:") == Some(what))
    }

    pub(super) fn can(&self, what: &str) -> bool {
        self.can.iter().any(|one| one == what)
    }
}

/// What can be asked of a device.
const DOES: [&str; 3] = ["show", "open", "tell"];

fn short_text(value: &Value, key: &str, most: usize) -> String {
    text_of(value, key).chars().filter(|c| !c.is_control()).take(most).collect()
}

impl State {
    /// `introduce`, `clients`, `device_ask {device, do, ..}`, and `guests`, `guest_add`, `guest_remove`.
    pub(super) fn client_command(&mut self, conn: u64, command: &Value) -> bool {
        let kind = text_of(command, "type").to_owned();
        let id = command["id"].clone();
        let answer = match &*kind {
            "introduce" => {
                let can = command["can"].as_array().into_iter().flatten().filter_map(Value::as_str);
                let who = Who {
                    device: short_text(command, "device", 80),
                    name: short_text(command, "name", 80),
                    kind: short_text(command, "kind", 20),
                    version: short_text(command, "version", 40),
                    can: can.take(60).map(str::to_owned).collect(),
                    since: crate::now_ms(),
                };
                if let Some(connection) = self.connections.get_mut(&conn).filter(|_| !who.name.is_empty()) {
                    connection.who = Some(who);
                    self.clients_changed();
                }
                return true;
            }
            "clients" => {
                let mut wire = self.clients_wire();
                wire["id"] = id;
                Ok(wire)
            }
            "device_ask" => self.ask_device(command),
            "folder_open" => self.open_folder(command),
            "guests" | "guest_add" | "guest_remove" => self.guest_command(conn, &kind, command),
            _ => return false,
        };
        let mut answer = answer.unwrap_or_else(|why| json!({"type": "error", "cmd": kind, "message": why}));
        answer["id"] = command["id"].clone();
        self.send(conn, &answer);
        true
    }

    /// One row for each device, however many connections it has.
    pub(super) fn clients_wire(&self) -> Value {
        let mut rows: Vec<Value> = Vec::new();
        let mut connections: Vec<_> = self.connections.iter().collect();
        connections.sort_by_key(|(id, _)| **id);
        for (id, connection) in connections {
            let guest = connection.guest.as_ref();
            let rights = guest.and_then(|guest| guest.device);
            let Some(who) = connection.who.clone().or_else(|| {
                // One that says nothing is still one of others, and has the name the user gave it.
                guest.map(|guest| Who { name: guest.name.clone(), kind: "app".into(), ..Who::default() })
            }) else {
                continue;
            };
            let device = match guest {
                Some(guest) if guest.device.is_none() => format!("guest-{}", guest.id),
                _ if who.device.is_empty() => format!("c{id}"),
                _ => who.device.clone(),
            };
            if let Some(row) = rows.iter_mut().find(|row| row["device"] == *device) {
                row["windows"] = (row["windows"].as_u64().unwrap_or(1) + 1).into();
                continue;
            }
            // One of others does not choose its own name.
            let name = guest.map_or(&who.name, |guest| &guest.name);
            let lacks = if matches!(&*who.kind, "computer" | "phone" | "tablet") {
                tive_proto::features::lacking(who.can.iter().map(String::as_str))
            } else {
                Vec::new()
            };
            rows.push(json!({"device": device, "name": name, "kind": if guest.is_some() && rights.is_none() { "app" } else { &*who.kind },
                "version": who.version, "here": connection.local, "since": who.since, "windows": 1,
                "does": DOES.iter().filter(|does| who.does(does)).collect::<Vec<_>>(),
                "lacks": lacks, "rights": rights,
                "guest": guest.filter(|_| rights.is_none()).map(|guest| guest.wire())}));
        }
        json!({"type": "clients", "clients": rows})
    }

    pub(super) fn name_of_client(&self, conn: u64) -> Option<String> {
        self.connections.get(&conn)?.who.as_ref().map(|who| who.name.clone())
    }

    /// Those who show the list hear of every change.
    pub(super) fn clients_changed(&self) {
        let wire = self.clients_wire();
        let known =
            self.connections.iter().filter(|(_, one)| one.who.as_ref().is_some_and(|who| who.kind != "command"));
        known.for_each(|(conn, _)| self.send(*conn, &wire));
    }

    /// Asks one device to show a block, to open a file or an address, or to tell the user something.
    /// Has the app in front begin a new chat in a folder.
    fn open_folder(&mut self, command: &Value) -> Result<Value, String> {
        let folder =
            string(command, "path").filter(|path| std::path::Path::new(path).is_dir()).ok_or("no such folder")?;
        let apps = self.connections.iter().filter(|(_, one)| {
            let can = |who: &Who| who.kind == "computer" && who.does("open");
            one.local && one.guest.is_none() && one.who.as_ref().is_some_and(can)
        });
        let front = apps.max_by_key(|(conn, one)| (one.app, **conn)).map(|(conn, _)| *conn);
        // In the words of what is away; see `failure.rs`.
        let front = front.ok_or("cannot reach the app; is it open?")?;
        self.send(front, &json!({"type": "device_asked", "do": "open", "folder": folder}));
        Ok(json!({"type": "folder_opened", "path": folder}))
    }

    fn ask_device(&mut self, command: &Value) -> Result<Value, String> {
        let does = text_of(command, "do");
        if !DOES.contains(&does) {
            return Err(format!("a device can be asked to {}", DOES.join(", ")));
        }
        let wanted = text_of(command, "device").trim().to_lowercase();
        let mut found: Vec<(u64, String, String)> = Vec::new();
        for (conn, connection) in &self.connections {
            let Some(who) = &connection.who else { continue };
            let is_it =
                who.device.to_lowercase() == wanted || who.name.to_lowercase().contains(&wanted) || who.kind == wanted;
            if is_it && who.does(does) {
                found.push((*conn, who.device.clone(), who.name.clone()));
            }
        }
        found.sort();
        if found.is_empty() {
            return Err(format!("no device “{wanted}” is connected that can do that; see: tive app list"));
        }
        let mut names: Vec<_> = found.iter().map(|(_, device, name)| (device.clone(), name.clone())).collect();
        names.sort();
        names.dedup();
        if names.len() > 1 {
            let names: Vec<_> = names.into_iter().map(|(_, name)| name).collect();
            return Err(format!("several fit “{wanted}”: {}", names.join(", ")));
        }
        let sid = text_of(command, "sid").to_owned();
        let mut asked = json!({"type": "device_asked", "do": does, "sid": command["sid"]});
        match does {
            "tell" => asked["text"] = short_text(command, "text", 1000).into(),
            "open" => {
                let what = string(command, "what").ok_or("say what to open")?;
                match what.contains("://") {
                    true => {
                        asked["address"] =
                            tive_proto::address::of(what).ok_or("only http and https addresses can be opened")?.into();
                    }
                    false => asked["path"] = what.into(),
                }
            }
            _ => {
                let folder = self.layout_folder(&sid, command).ok_or("no such project")?;
                let meant = self.meant_blocks(&folder, command)?;
                (asked["block"], asked["folder"]) = (meant["block"].clone(), folder.into());
            }
        }
        // The first window of it: that of all blocks, rather than of a chat beside another.
        let (conn, _, name) = &found[0];
        self.send(*conn, &asked);
        Ok(json!({"type": "device_told", "device": name}))
    }

    /// Who else may come in is decided at this computer, by the user.
    fn guest_command(&mut self, conn: u64, kind: &str, command: &Value) -> Result<Value, String> {
        let is_user = self.connections.get(&conn).is_some_and(|one| one.local && one.guest.is_none());
        if !is_user || !text_of(command, "sid").is_empty() {
            return Err("only the user decides that, on the computer itself".into());
        }
        let state = self.config.state_dir.clone();
        let mut frame = json!({"type": "guests"});
        match kind {
            "guest_add" => {
                let folder = match command["project"] == true {
                    true => Some(self.project_of("", command).ok_or("there is no such folder")?),
                    false => None,
                };
                let acts = command["acts"] == true;
                let made = guests::add(&state, text_of(command, "name"), string(command, "page"), folder, acts);
                let (guest, key) = made?;
                (frame["added"], frame["key"]) = (guest.wire(), key.into());
                frame["port"] = self.config.port.into();
            }
            "guest_remove" => {
                let gone = guests::remove(&state, text_of(command, "guest"))?;
                // It goes at once, and not only the next time.
                self.connections.retain(|_, one| one.guest.as_ref().is_none_or(|guest| guest.id != gone.id));
                self.clients_changed();
                frame["removed"] = gone.wire();
            }
            _ => {}
        }
        frame["guests"] = guests::all(&state).iter().map(guests::Guest::wire).collect();
        Ok(frame)
    }

    /// Whether this is for the user to say, and it is not the user who says it (`hands.rs`). It is told.
    pub(super) fn is_not_for(&mut self, conn: u64, command: &mut Value) -> bool {
        let Some(needs) = crate::hands::needs(command) else { return false };
        let Some(hands) = self.connections.get(&conn).and_then(|one| one.hands.clone()) else { return false };
        let mut why = hands.refuses(needs);
        if let (Needs::ItsChat, Hands::Agent(chat)) = (needs, &hands) {
            let says_none = text_of(command, "sid").is_empty() && command["native"].is_null();
            match chat {
                // Whatever it says: that is the one whose user is asked.
                Some(chat) => command["sid"] = chat.clone().into(),
                None if says_none => {
                    why = Some("an agent has to say in which chat it is, so that the user can be asked")
                }
                None => {}
            }
        }
        // It may get one of ours, but only the user allows it.
        if command["type"] == "plugin_get" && hands != Hands::App {
            command["asks"] = true.into();
        }
        let Some(why) = why else { return false };
        let kind = text_of(command, "type");
        crate::log!("conn {conn}: {kind} refused, as it comes from {hands:?}");
        let frame = json!({"type": "error", "cmd": kind, "id": command["id"], "sid": command["sid"],
            "localId": command["localId"], "code": "not_allowed", "message": why});
        self.send(conn, &frame);
        true
    }

    /// Whether one of others asks for something it may not. It is told.
    pub(super) fn is_refused(&mut self, conn: u64, command: &Value) -> bool {
        let Some(guest) = self.connections.get(&conn).and_then(|connection| connection.guest.clone()) else {
            return false;
        };
        let kind = text_of(command, "type");
        let why = match (guest.device, guest.acts) {
            _ if guest.may(kind) => match guest.acts || self.stays_in_projects(command) {
                true => return false,
                false => "only files of your projects are shown here",
            },
            (Some(Rights::Looks), _) => "this device may only look; that is changed on the computer, under Devices",
            (Some(Rights::Chats), _) => "this device may only chat; that is changed on the computer, under Devices",
            (None, true) => "apps of others never get to do that",
            (None, false) => "this app may only look; the user can let it act in the settings",
        };
        let frame = json!({"type": "error", "cmd": kind, "id": command["id"], "sid": command["sid"],
            "localId": command["localId"], "code": "not_allowed", "message": why});
        self.send(conn, &frame);
        true
    }

    /// Whoever does not get to do everything is shown what is in projects, and nothing else of this
    /// computer: the key of the bridge is a file as well.
    fn stays_in_projects(&mut self, command: &Value) -> bool {
        let named = ["cwd", "folder", "path"].iter().filter_map(|key| command[*key].as_str());
        let whole = named.filter(|path| path.starts_with('~') || Path::new(path).is_absolute());
        // More than the chat was given is asked for on a device that may do everything.
        if text_of(command, "access") == "full" || !whole.into_iter().all(|path| self.is_of_a_project(path)) {
            return false;
        }
        let of_folder = ["files", "list_files", "read_file", "find", "changes", "diff"];
        if !of_folder.contains(&text_of(command, "type")) {
            return true;
        }
        let folder = self.project_of(text_of(command, "sid"), command);
        folder.is_none_or(|folder| self.is_of_a_project(&folder.to_string_lossy()))
    }

    pub(super) fn is_of_a_project(&self, path: &str) -> bool {
        let Ok(path) = crate::media::place(path).and_then(|path| Ok(crate::config::real(&path)?)) else {
            return false;
        };
        let real = |folder: &Path| crate::config::real(folder).unwrap_or_else(|_| folder.to_owned());
        let state = real(&self.config.state_dir);
        let home = std::env::home_dir().map(|home| real(&home));
        let open = self.sessions.values().map(|session| &*session.cwd).chain(self.shells.folders());
        let listed = self.index.values().filter_map(|info| info.cwd.as_deref()).map(Path::new);
        let kept = self.chats.iter().map(|(_, head)| &*head.cwd);
        let folders: BTreeSet<_> = open.chain(self.layouts.folders()).chain(listed).chain(kept).collect();
        folders.into_iter().any(|folder| {
            let folder = real(folder);
            // Someone who chats in their home folder has not made all of it a project.
            let is_all = folder.parent().is_none() || home.as_ref().is_some_and(|home| home.starts_with(&folder));
            // A chat without a project has a folder of its own in there.
            let is_state = path.starts_with(&state) && (folder == state || !folder.starts_with(&state));
            path.starts_with(&folder) && !is_all && !is_state
        })
    }
}
