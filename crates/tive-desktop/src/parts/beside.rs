//! Parts beside or below each other, with an edge between them that can be moved.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Window, canvas, div, prelude::*,
    px,
};
use serde_json::Value;

use super::{Parts, element, grows, list, some};
use crate::prefs::Prefs;
use crate::theme::Theme;
use crate::ui;

/// None gets smaller than this.
const LEAST: f32 = 90.;

/// An edge that is held.
pub struct Pulled {
    key: String,
    /// The one before it.
    ix: usize,
    is_column: bool,
    room: Bounds<Pixels>,
    shares: Vec<f32>,
}

/// The shares after the edge behind `ix` went to `at`, from 0 to 1. Only the two beside it change.
fn pulled(shares: &[f32], ix: usize, at: f32, least: f32) -> Vec<f32> {
    let mut shares = shares.to_vec();
    let before: f32 = shares[..ix].iter().sum();
    let both = shares[ix] + shares[ix + 1];
    let least = least.min(both / 2.);
    shares[ix] = (at - before).clamp(least, both - least);
    shares[ix + 1] = both - shares[ix];
    shares
}

/// So that they come to 1, whatever a plugin said.
fn whole(shares: impl Iterator<Item = f32>) -> Vec<f32> {
    let shares: Vec<_> = shares.map(|share| if share.is_finite() { share.max(0.02) } else { 0.02 }).collect();
    let all: f32 = shares.iter().sum();
    shares.into_iter().map(|share| share / all).collect()
}

impl Parts {
    /// Several parts, as many as the plugin likes.
    pub(super) fn panes(
        &mut self,
        part: &Value,
        key: &str,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_column = part["column"] == true;
        let items = list(part, "items");
        let made = items.iter().enumerate().map(|(ix, item)| {
            let at = format!("{key}/{ix}");
            let title = some(item, "title").map(|title| {
                let icon = some(item, "icon").map(|icon| ui::icon(ui::known_icon(icon), theme).size(px(13.)));
                let row = div().flex_none().h(px(26.)).flex().items_center().gap(px(6.)).text_size(ui::words(12.));
                row.text_color(theme.muted).children(icon).child(div().truncate().child(title.to_owned()))
            });
            let inner = self.part(&item["part"], &at, false, theme, window, cx);
            let scroll = self.scrolls.entry(at.clone()).or_default().clone();
            let body = div()
                .id(element("pane", &at))
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .when(!grows(&item["part"]), |d| d.overflow_y_scroll().track_scroll(&scroll))
                .child(inner);
            let is_last = ix + 1 == items.len();
            let room = div().size_full().flex().flex_col();
            let room = match is_column {
                true => room.when(ix > 0, |d| d.pt(px(8.))).when(!is_last, |d| d.pb(px(8.))),
                false => room.when(ix > 0, |d| d.pl(px(12.))).when(!is_last, |d| d.pr(px(12.))),
            };
            (item["share"].as_f64().unwrap_or(1.) as f32, room.children(title).child(body).into_any_element())
        });
        let made = made.collect();
        self.beside(key, is_column, made, theme, cx)
    }

    fn shares_name(&self, key: &str, cx: &Context<Self>) -> String {
        let views = &self.transcript.read(cx).replica.views;
        let plugin = views.iter().find(|view| view.id == self.view).map_or("", |view| &view.plugin);
        format!("{plugin} {key}")
    }

    pub(super) fn beside(
        &mut self,
        key: &str,
        is_column: bool,
        parts: Vec<(f32, AnyElement)>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let usual = whole(parts.iter().map(|(share, _)| *share));
        let name = self.shares_name(key, cx);
        let kept = self.shares.get(key).or_else(|| cx.global::<Prefs>().shares.get(&name));
        // Another number of parts is another arrangement.
        let shares = kept.filter(|kept| kept.len() == usual.len()).map_or(usual, |kept| whole(kept.iter().copied()));
        let theme = *theme;
        let room: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let measured = room.clone();
        let measure = canvas(move |bounds, _, _| measured.set(bounds), |_, (), _, _| {}).absolute().size_full();
        let mut all = div().relative().size_full().min_h_0().child(measure);
        let mut from = 0.;
        for (ix, (_, part)) in parts.into_iter().enumerate() {
            let share = shares[ix];
            let (start, size) = (gpui::relative(from), gpui::relative(share));
            let place = div().absolute().overflow_hidden();
            let place = match is_column {
                true => place.left_0().w_full().top(start).h(size),
                false => place.top_0().h_full().left(start).w(size),
            };
            all = all.child(place.child(part));
            from += share;
            if ix + 1 == shares.len() {
                break;
            }
            let (room, id, shares) = (room.clone(), key.to_owned(), shares.clone());
            let held = self.pulled.as_ref().is_some_and(|pulled| pulled.key == key && pulled.ix == ix);
            let line = div()
                .bg(if held { theme.accent } else { theme.hairline })
                .group_hover("edge", move |s| s.bg(theme.accent.opacity(0.6)));
            let edge = div().id(element("edge", &format!("{key}/{ix}"))).group("edge").absolute().occlude().flex();
            let edge = match is_column {
                true => edge.left_0().w_full().top(gpui::relative(from)).mt(px(-4.)).h(px(8.)).items_center(),
                false => edge.top_0().h_full().left(gpui::relative(from)).ml(px(-4.)).w(px(8.)).justify_center(),
            };
            let edge = match is_column {
                true => edge.cursor_row_resize().child(line.w_full().h(px(1.))),
                false => edge.cursor_col_resize().child(line.h_full().w(px(1.))),
            };
            all = all.child(edge.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if event.click_count == 2 {
                        this.keep_shares(&id, None, cx);
                    } else {
                        let (key, room, shares) = (id.clone(), room.get(), shares.clone());
                        this.pulled = Some(Pulled { key, ix, is_column, room, shares });
                    }
                    cx.notify();
                }),
            ));
        }
        all.into_any_element()
    }

    /// Keeps it for all views of the plugin, or goes back to what the plugin wanted.
    fn keep_shares(&mut self, key: &str, shares: Option<Vec<f32>>, cx: &mut Context<Self>) {
        let name = self.shares_name(key, cx);
        self.shares.remove(key);
        Prefs::change(cx, |prefs| match shares {
            Some(shares) => drop(prefs.shares.insert(name, shares)),
            None => drop(prefs.shares.remove(&name)),
        });
    }

    /// While an edge is held, all of the view listens.
    pub(super) fn pull(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let is_column = self.pulled.as_ref()?.is_column;
        let cover = div().absolute().inset_0().occlude();
        let cover = if is_column { cover.cursor_row_resize() } else { cover.cursor_col_resize() };
        let let_go = |this: &mut Self, cx: &mut Context<Self>| {
            if let Some(pulled) = this.pulled.take()
                && let Some(shares) = this.shares.get(&pulled.key).cloned()
            {
                this.keep_shares(&pulled.key, Some(shares), cx);
            }
            cx.notify();
        };
        let cover = cover
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                // It was let go outside of the window.
                if event.pressed_button != Some(MouseButton::Left) {
                    return let_go(this, cx);
                }
                let Some(held) = &this.pulled else { return };
                let (at, size) = (event.position - held.room.origin, held.room.size);
                let (at, size) = if held.is_column { (at.y, size.height) } else { (at.x, size.width) };
                let size = f32::from(size).max(1.);
                let shares = pulled(&held.shares, held.ix, f32::from(at) / size, LEAST / size);
                this.shares.insert(held.key.clone(), shares);
                cx.notify();
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(move |this, _, _, cx| let_go(this, cx)));
        Some(cover.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edge_only_moves_what_is_beside_it() {
        let shares = whole([1., 1., 2.].into_iter());
        assert_eq!(shares, [0.25, 0.25, 0.5]);
        let near = |a: Vec<f32>, b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        assert!(near(pulled(&shares, 1, 0.75, 0.1), [0.25, 0.5, 0.25]));
        assert!(near(pulled(&shares, 1, 0.1, 0.1), [0.25, 0.1, 0.65]), "none is lost");
        assert!(near(pulled(&shares, 0, 2., 0.4), [0.25, 0.25, 0.5]), "nor where there is too little room for all");
    }
}
