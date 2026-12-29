//! Sounds that an agent names in its answer, played where they stand in it.

use std::collections::HashMap;

use gpui::{AnyElement, Context, Task, div, prelude::*, px};

use crate::parts::player::{Reel, TICK, slider, sound_card, times};
use crate::theme::Theme;
use crate::transcript::Transcript;
use crate::ui;
use crate::waiting::Asked;

/// Those that were played in this chat, by message and path. They stay as they are when they scroll away.
#[derive(Default)]
pub struct Songs(HashMap<String, (Reel, Task<()>)>);

impl Transcript {
    /// Where the bridge finds a file that a message names.
    fn whole(&self, path: &str) -> String {
        let is_whole = path.starts_with(['/', '~', '\\']) || path.get(1..2) == Some(":");
        match self.replica.meta.cwd.as_deref().filter(|_| !is_whole) {
            Some(folder) => format!("{}/{path}", folder.trim_end_matches(['/', '\\'])),
            None => path.to_owned(),
        }
    }

    pub fn render_song(
        &self,
        message: &str,
        path: &str,
        about: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = format!("{message}/{path}");
        let reel = self.songs.0.get(&key).map(|(reel, _)| reel);
        let plays = reel.is_some_and(|reel| reel.plays);
        let (now, long) = reel.map_or((0., None), Reel::times);
        let icon = if plays { "pause" } else { "play" };
        let toggle = {
            let (key, path) = (key.clone(), self.whole(path));
            ui::icon_button(gpui::ElementId::Name(format!("song {key}").into()), icon, theme)
                .aria_label(if plays { "Pause" } else { "Play" })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.play_or_hold(&key, &path, cx);
                }))
        };
        // In place of the line, so that the message stays as high as it is.
        let line = match reel.and_then(Reel::problem) {
            Some(_) => div()
                .h(ui::row(20.))
                .truncate()
                .text_size(ui::words(11.5))
                .text_color(theme.removed)
                .child("It is not there any more, or cannot be played here"),
            None => {
                let (page, key) = (cx.weak_entity(), key);
                let slider =
                    slider(long.map(|long| now / long), reel.is_some_and(Reel::is_held), theme, move |at, cx| {
                        let held = |this: &mut Self, cx: &mut Context<Self>| {
                            if this.songs.0.get_mut(&key).is_some_and(|(reel, _)| reel.hold(at)) {
                                cx.notify();
                            }
                        };
                        page.update(cx, held).ok();
                    });
                div().h(ui::row(20.)).flex().items_center().gap(px(10.)).child(slider).child(times(now, long, theme))
            }
        };
        sound_card(toggle, about.to_owned(), line, theme).max_w(px(440.)).into_any_element()
    }

    fn play_or_hold(&mut self, key: &str, path: &str, cx: &mut Context<Self>) {
        cx.notify();
        match self.songs.0.get_mut(key) {
            Some((reel, _)) if reel.plays => reel.pause(),
            Some((reel, _)) if !reel.is_broken() => {
                reel.play();
                self.only_song(key);
            }
            _ => cx.emit(Asked::Play { key: key.to_owned(), path: path.to_owned() }),
        }
    }

    /// Two at once are heard by nobody.
    fn only_song(&mut self, key: &str) {
        self.songs.0.iter_mut().filter(|(other, _)| *other != key).for_each(|(_, (reel, _))| reel.pause());
    }

    /// Plays what is at that address. False if this computer cannot do so in a window of ours.
    pub fn play_song(&mut self, key: String, address: &str, cx: &mut Context<Self>) -> bool {
        let Some(reel) = Reel::new(address) else { return false };
        let name = key.clone();
        let ticks = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let step = |this: &mut Self, cx: &mut Context<Self>| {
                    if let Some((reel, _)) = this.songs.0.get_mut(&name).filter(|(reel, _)| reel.plays) {
                        reel.step();
                        cx.notify();
                    }
                };
                if this.update(cx, step).is_err() {
                    return;
                }
            }
        });
        self.only_song(&key);
        self.songs.0.insert(key, (reel, ticks));
        cx.notify();
        true
    }
}
