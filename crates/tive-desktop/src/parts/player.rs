//! A film or a sound that plays where it is, with what one needs to hold it and to go elsewhere in it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, Bounds, Context, Div, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, Pixels, Task, Window,
    canvas, div, img, prelude::*, px,
};
use serde_json::Value;

use super::reading::Shot;
use super::{Parts, PartsEvent, element, some, text};
use crate::film::Film;
use crate::glass::{Glass, Material as _};
use crate::theme::Theme;
use crate::ui;

const HIGH: f32 = 320.;
/// How often one looks how far it is.
const TICK: Duration = Duration::from_millis(200);

pub struct Player {
    film: Film,
    path: String,
    plays: bool,
    /// The slider is held here, from 0 to 1.
    held: Option<f64>,
    loops: bool,
    ended: Value,
    /// It was drawn since one last looked.
    is_drawn: bool,
    _ticks: Task<()>,
}

fn clock(seconds: f64) -> String {
    let all = seconds.max(0.) as u64;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

/// A sound has nothing to look at but the cover some have.
fn is_sound(path: &str) -> bool {
    let end = path.rsplit('.').next().unwrap_or_default().to_lowercase();
    ["mp3", "m4a", "wav", "aac", "flac", "ogg", "opus", "aif", "aiff", "caf"].contains(&&*end)
}

impl Parts {
    pub(super) fn media(
        &mut self,
        part: &Value,
        key: &str,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (path, entry) = (text(part, "path").to_owned(), some(part, "entry").map(str::to_owned));
        // Another file at the same place starts anew, and goes on playing if the one before did.
        let went_on = match self.players.get_mut(key) {
            Some(player) if player.path == path => {
                player.is_drawn = true;
                (player.loops, player.ended) = (part["loop"] == true, part["ended"].clone());
                false
            }
            Some(_) => self.players.remove(key).is_some_and(|player| player.plays),
            None => false,
        };
        if went_on {
            self.start(part, key, cx);
        }
        let name = path.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
        let title = some(part, "title").map_or(name, str::to_owned);
        let high = part["height"].as_f64().map_or(HIGH, |high| high as f32);
        let player = self.players.get(key);
        let (plays, shape) = (player.is_some_and(|player| player.plays), player.and_then(|one| one.film.shape()));
        let picture = player.and_then(|player| player.film.picture());
        let controls = player.map(|player| {
            let (now, long) = player.film.times();
            (player.held.map_or(now, |held| held * long.unwrap_or(0.)), long, player.film.problem())
        });
        if plays && picture.is_some() {
            window.request_animation_frame();
        }

        let is_sound = is_sound(&path);
        let start = {
            let (part, key) = (part.clone(), key.to_owned());
            Rc::new(move |this: &mut Self, cx: &mut Context<Self>| this.play_or_hold(&part, &key, cx))
        };
        let toggle = {
            let start = start.clone();
            let label = if plays { "Pause" } else { "Play" };
            ui::icon_button(element("play", key), if plays { "pause" } else { "play" }, theme)
                .aria_label(label)
                .on_click(cx.listener(move |this, _, _, cx| start(this, cx)))
        };
        let larger = (!is_sound).then(|| {
            let (path, entry, key) = (path.clone(), entry.clone(), key.to_owned());
            ui::icon_button(element("larger", &key), "open", theme).aria_label("Larger").on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(player) = this.players.get_mut(&key) {
                        player.plays = false;
                        player.film.pause();
                    }
                    cx.emit(PartsEvent::Look { path: path.clone(), entry: entry.clone(), is_picture: false });
                },
            ))
        });
        let (now, long, problem) = controls.unwrap_or((0., None, None));
        let times = long.map_or_else(|| clock(now), |long| format!("{} / {}", clock(now), clock(long)));
        let times = div().flex_none().text_size(ui::words(11.)).text_color(theme.faint).child(times);
        let slider = self.slider(key, long.map_or(0., |long| now / long), long.is_some(), theme, cx);
        let problem = problem.map(|problem| {
            div().text_size(ui::words(11.5)).text_color(theme.removed).child(format!("It cannot be played: {problem}"))
        });
        let bar = div().w_full().flex().items_center().gap(px(8.));
        if is_sound {
            let words = div().truncate().text_size(ui::words(12.5)).child(title);
            let line = div().flex().items_center().gap(px(10.)).child(slider).child(times);
            let middle = div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(words).child(line);
            let card = div().w_full().px(px(10.)).py(px(8.)).glass(Glass::Card, 12., theme);
            return card.child(bar.child(toggle).child(middle)).children(problem).into_any_element();
        }

        let shot = match self.shot(&path, entry.as_deref(), 900, cx) {
            Shot::There(shot) => {
                let fits = img(shot.clone()).max_h(px(high)).max_w_full().object_fit(ObjectFit::ScaleDown);
                Some(fits.rounded(px(10.)).into_any_element())
            }
            _ => None,
        };
        let has_shot = shot.is_some();
        let screen = match (picture, shape) {
            (Some(picture), Some(shape)) => {
                // As wide as there is room, and never higher than wanted.
                let screen = div().w_full().max_w(px(high * shape)).aspect_ratio(shape).overflow_hidden();
                Some(screen.child(picture).into_any_element())
            }
            _ => shot,
        };
        let bead = (!plays).then(|| {
            let bead = div().relative().size(px(46.)).flex().items_center().justify_center();
            let bead = bead.child(img(ui::bead()).absolute().inset_0().size_full());
            let bead = bead.child(ui::icon("play", theme).relative().size(px(20.)).text_color(gpui::white()));
            div().absolute().inset_0().flex().items_center().justify_center().child(bead)
        });
        let screen = div()
            .id(element("media", key))
            .relative()
            .w_full()
            .min_h(px(110.))
            .flex()
            .items_center()
            .justify_center()
            .when(!has_shot && shape.is_none(), |d| d.glass(Glass::Card, 12., theme))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| start(this, cx)))
            .children(screen)
            .children(bead);
        let caption = some(part, "title")
            .map(|_| div().min_w_0().truncate().text_size(ui::words(12.)).text_color(theme.muted).child(title));
        let bar = self.players.contains_key(key).then(|| bar.child(toggle).child(slider).child(times).children(larger));
        let all = div().w_full().flex().flex_col().gap(px(6.)).child(screen);
        all.children(caption).children(bar).children(problem).into_any_element()
    }

    /// Starts it, or holds it. What this computer cannot play here is opened elsewhere.
    fn play_or_hold(&mut self, part: &Value, key: &str, cx: &mut Context<Self>) {
        match self.players.get_mut(key) {
            Some(player) if player.plays => {
                player.plays = false;
                player.film.pause();
            }
            Some(player) => {
                if player.film.times() == (0., None) && player.film.problem().is_some() {
                    self.players.remove(key);
                    return self.start(part, key, cx);
                }
                let (now, long) = player.film.times();
                if long.is_some_and(|long| now >= long - 0.05) {
                    player.film.go(0.);
                }
                player.plays = true;
                player.film.play();
                self.only(key);
            }
            None => self.start(part, key, cx),
        }
        cx.notify();
    }

    fn start(&mut self, part: &Value, key: &str, cx: &mut Context<Self>) {
        let (path, entry) = (text(part, "path").to_owned(), some(part, "entry").map(str::to_owned));
        let more: Vec<_> = entry.iter().map(|entry| ("entry", &**entry)).collect();
        let address = self.gate.as_ref().map(|gate| gate.address(&path, &more));
        let Some(film) = address.and_then(|address| Film::new(&address)) else {
            return cx.emit(PartsEvent::Look { path, entry, is_picture: false });
        };
        film.play();
        let name = key.to_owned();
        let ticks = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |this, cx| this.tick(&name, cx)).is_err() {
                    return;
                }
            }
        });
        let (loops, ended) = (part["loop"] == true, part["ended"].clone());
        let player = Player { film, path, plays: true, held: None, loops, ended, is_drawn: true, _ticks: ticks };
        self.players.insert(key.to_owned(), player);
        self.only(key);
        cx.notify();
    }

    /// Two at once are heard by nobody.
    fn only(&mut self, key: &str) {
        for player in self.players.iter_mut().filter(|(other, _)| *other != key).map(|(_, player)| player) {
            player.plays = false;
            player.film.pause();
        }
    }

    fn tick(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(player) = self.players.get_mut(key).filter(|player| player.plays) else { return };
        let (now, long) = player.film.times();
        let is_over = player.held.is_none() && long.is_some_and(|long| now >= long - 0.02);
        if is_over && player.loops {
            player.film.go(0.);
            player.film.play();
        } else if is_over || player.film.problem().is_some() {
            player.plays = false;
            let ended = player.ended.clone();
            if is_over && !ended.is_null() {
                self.act(&ended, Value::Null, cx);
            }
        }
        cx.notify();
    }

    /// Those that are no longer in the view stop.
    pub(super) fn forget_players(&mut self) {
        self.players.retain(|_, player| std::mem::take(&mut player.is_drawn));
    }

    fn slider(&self, key: &str, share: f64, works: bool, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let measured = bounds.clone();
        let measure = canvas(move |bounds, _, _| measured.set(bounds), |_, (), _, _| {}).absolute().size_full();
        let share = gpui::relative(share.clamp(0., 1.) as f32);
        let done = div().h_full().w(share).rounded_full().bg(theme.accent);
        let track = div().w_full().h(px(4.)).rounded_full().bg(theme.active).child(done);
        let knob = div().absolute().left(share).ml(px(-5.)).size(px(10.)).rounded_full().bg(gpui::white()).shadow_sm();
        let room =
            div().relative().flex_1().min_w(px(40.)).h(px(18.)).flex().items_center().child(measure).child(track);
        if !works {
            return room;
        }
        let at = move |x: Pixels| {
            let room = bounds.get();
            f64::from(f32::from(x - room.origin.x) / f32::from(room.size.width).max(1.)).clamp(0., 1.)
        };
        let (down, moved) = (at.clone(), at);
        let (first, second, third, fourth) = (key.to_owned(), key.to_owned(), key.to_owned(), key.to_owned());
        room.child(knob)
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.hold(&first, Some(down(event.position.x)), cx);
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && this.players.get(&second).is_some_and(|player| player.held.is_some())
                {
                    this.hold(&second, Some(moved(event.position.x)), cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(move |this, _, _, cx| this.hold(&third, None, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(move |this, _, _, cx| this.hold(&fourth, None, cx)))
    }

    /// Goes to where the slider is held; with nothing, it was let go.
    fn hold(&mut self, key: &str, at: Option<f64>, cx: &mut Context<Self>) {
        let Some(player) = self.players.get_mut(key) else { return };
        if at.is_none() && player.held.is_none() {
            return;
        }
        if let (Some(at), Some(long)) = (at.or(player.held), player.film.times().1) {
            player.film.go(at * long);
        }
        player.held = at;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_kinds() {
        assert_eq!([clock(0.4), clock(75.), clock(3671.)], ["0:00", "1:15", "1:01:11"]);
        assert!(is_sound("/a/Song.MP3") && !is_sound("/a/film.mp4"));
    }
}
