//! Only the device in use makes a noise. Apps say `used {phone?}` while the user does
//! something there. While that is a computer, phones hear of news only if it still waits a
//! few minutes later; while it is a phone, computers get their `status` with `elsewhere`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Msg, State, frame, text_of};

/// So long someone is where they last did something. Apps say it more often than that.
const THERE: Duration = Duration::from_secs(90);

/// How long phones wait for the user to see it on the computer.
fn patience() -> Duration {
    let given = std::env::var("TIVE_PHONES_MS").ok().and_then(|ms| ms.parse().ok());
    given.map_or(Duration::from_secs(180), Duration::from_millis)
}

/// Where the user did something last.
struct Used {
    conn: u64,
    phone: bool,
    at: Instant,
}

#[derive(Default)]
pub(super) struct Attention {
    used: Option<Used>,
    /// What phones have not been told yet, by chat. Only the latest of each matters.
    held: HashMap<String, (bool, Value)>,
}

impl Attention {
    fn now(&self) -> Option<&Used> {
        self.used.as_ref().filter(|used| used.at.elapsed() < THERE)
    }
}

impl State {
    pub(super) fn used_command(&mut self, conn: u64, command: &Value) -> bool {
        if text_of(command, "type") != "used" {
            return false;
        }
        self.attention.used = Some(Used { conn, phone: command["phone"] == true, at: Instant::now() });
        true
    }

    /// The app was closed, so the user is not there any more.
    pub(super) fn attention_left(&mut self, conn: u64) {
        self.attention.used.take_if(|used| used.conn == conn);
    }

    /// Whether phones are to wait with this, as the user is told of it on the computer.
    pub(super) fn holds_for_computer(&mut self, needs: bool, notice: &Value) -> bool {
        let is_there = self.attention.now().is_some_and(|used| !used.phone);
        let sid = text_of(notice, "sid");
        if !is_there || sid.is_empty() || !self.settings.one_device() {
            return false;
        }
        // One that waits already comes to the same time as before, with this in it.
        if self.attention.held.insert(sid.to_owned(), (needs, notice.clone())).is_none() {
            self.hub.after(patience(), Msg::StillNews(sid.to_owned()));
        }
        true
    }

    /// The time is over: phones hear of what nobody has answered or read.
    pub(super) fn still_news(&mut self, sid: &str) {
        let Some((needs, notice)) = self.attention.held.remove(sid) else { return };
        let is_open = match needs {
            true => self.sessions.get(sid).is_some_and(|session| session.doing().0),
            false => self.marks.unread.contains(sid),
        };
        if is_open && !self.marks.muted.contains(sid) {
            self.wake_phones(needs, &notice);
        }
    }

    /// An address that is there for the user to see opens on the phone as well while they are at that.
    /// Files are told to every device anyway.
    pub(super) fn show_on_phone(&self, command: &Value) {
        let is_shown = command["show"] == true && text_of(command, "action") == "open";
        let Some(phone) = self.attention.now().filter(|used| used.phone && is_shown) else { return };
        let knows = |who: &super::clients::Who| who.does("open");
        if self.connections.get(&phone.conn).and_then(|one| one.who.as_ref()).is_some_and(knows)
            && let Some(address) = tive_proto::address::of(text_of(command, "address"))
        {
            self.send(
                phone.conn,
                &json!({"type": "device_asked", "do": "open", "address": address, "sid": command["sid"]}),
            );
        }
    }

    /// For every app; those that are not in use hear that the user is on the phone.
    pub(super) fn broadcast_news(&self, status: &Value) {
        let phone = self.attention.now().filter(|used| used.phone && self.settings.one_device()).map(|used| used.conn);
        let Some(phone) = phone else { return self.broadcast(status) };
        let mut elsewhere = status.clone();
        elsewhere["elsewhere"] = true.into();
        let (here, there) = (frame(status), frame(&elsewhere));
        for (conn, connection) in &self.connections {
            connection.sender.send(if *conn == phone { here.clone() } else { there.clone() }).ok();
        }
    }
}
