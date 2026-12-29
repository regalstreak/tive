//! Talking back and forth with an agent, without hands: what was said goes off once it
//! is quiet, the answer is read aloud, and then this listens again. `tive_core::talk`
//! decides what comes next.

use std::time::Instant;

use gpui::{Context, Task, Window};
use tive_core::markdown;
use tive_core::talk::{BEAT, Next, Seen, Talk};
use tive_proto::Role;

use crate::prefs::Prefs;
use crate::workspace::{Page, Workspace};

pub struct Talking {
    pub talk: Talk,
    sid: Option<String>,
    _beats: Task<()>,
}

impl Workspace {
    pub fn toggle_talk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.talking.is_some() {
            return self.cancel_voice(window, cx);
        }
        if cfg!(mac) && cx.global::<Prefs>().dictation == crate::voice::OF_SYSTEM {
            let which = "The dictation of macOS cannot do that. Choose another one in Settings, Dictation";
            return self.show_toast(which.into(), cx);
        }
        self.voice_aloud = None;
        self.start_voice(window, cx);
        if self.voice.is_none() && !self.wants_voice {
            return;
        }
        let beats = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(BEAT).await;
                if this.update_in(cx, |this, window, cx| this.talk_on(window, cx)).is_err() {
                    return;
                }
            }
        });
        let answer = self.last_answer(cx).map(|(id, _)| id);
        let sid = self.transcript.read(cx).replica.open.clone();
        self.talking = Some(Talking { talk: Talk::new(Instant::now(), answer), sid, _beats: beats });
        cx.notify();
    }

    /// By its id, as it would be read out.
    pub fn last_answer(&self, cx: &Context<Self>) -> Option<(String, String)> {
        let messages = &self.transcript.read(cx).replica.messages;
        let last = messages.iter().rfind(|one| one.role == Role::Assistant && !one.text.trim().is_empty())?;
        Some((last.id.clone(), markdown::spoken(&last.text)))
    }

    /// The user wants to say something now, rather than hear the rest.
    pub fn talk_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(talking) = &mut self.talking else { return };
        let next = talking.talk.interrupt(Instant::now());
        self.talk_next(next, window, cx);
    }

    fn talk_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(talking) = &self.talking else { return };
        let replica = &self.transcript.read(cx).replica;
        // A new chat gets its id with what is said first.
        let is_same = talking.sid.is_none() || talking.sid == replica.open;
        if !is_same || self.page != Page::Chat {
            return self.cancel_voice(window, cx);
        }
        // It says why, and can be tried again.
        if self.voice.as_ref().is_some_and(crate::voice::Voice::has_failed) {
            self.talking = None;
            return cx.notify();
        }
        let (level, writes) = self.voice.as_ref().map_or((None, false), |voice| voice.hears(BEAT));
        let speaks = self.voice_aloud.as_mut().is_some_and(|voice| voice.is_speaking());
        let replica = &self.transcript.read(cx).replica;
        let seen = Seen {
            level,
            writes: writes || replica.unsent() > 0 || replica.is_creating(),
            speaks,
            busy: replica.meta.busy,
            asks: replica.meta.dialog.as_ref().map(|dialog| (dialog.id.clone(), dialog.title.clone())),
            answer: self.last_answer(cx),
        };
        let open = replica.open.clone();
        let Some(talking) = &mut self.talking else { return };
        talking.sid = talking.sid.take().or(open);
        let next = talking.talk.next(Instant::now(), seen);
        self.talk_next(next, window, cx);
    }

    fn talk_next(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) {
        match next {
            Next::Wait => return,
            Next::Listen => {
                self.voice_aloud = None;
                self.start_voice(window, cx);
            }
            Next::Send => self.finish_voice(true, cx),
            Next::Say(text) => match crate::aloud::speak(text) {
                Ok(voice) => self.voice_aloud = Some(voice),
                Err(_) => {
                    self.cancel_voice(window, cx);
                    self.show_toast("This computer has no voice to read with".into(), cx);
                }
            },
            Next::End(why) => {
                self.cancel_voice(window, cx);
                if let Some(why) = why {
                    self.show_toast(why.into(), cx);
                }
            }
        }
        cx.notify();
    }
}
