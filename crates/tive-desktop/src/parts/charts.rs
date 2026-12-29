//! Charts. What is where is worked out in the core; this paints it, and says what is under the mouse.

use std::cell::Cell;
use std::f32::consts::TAU;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, ClickEvent, Context, Div, Hsla, MouseMoveEvent, PathBuilder, Pixels, Point, SharedString,
    TextAlign, Window, canvas, div, fill, point, prelude::*, px, size,
};
use serde_json::Value;
use tive_core::chart::{self, Chart, Key, Shape, Stop};

use super::{Parts, element, tone};
use crate::glass::{Glass, Material as _};
use crate::theme::Theme;
use crate::ui;

const HIGH: f32 = 150.;
/// Of one among words.
const PLAIN: f32 = 32.;
const RING: f32 = 132.;

fn color(name: &str, theme: &Theme) -> Hsla {
    tone(name, theme).unwrap_or(theme.accent)
}

/// The stop nearest to a place, which is given from 0 to 1.
fn nearest(stops: &[Stop], (x, y): (f32, f32), in_both: bool) -> Option<usize> {
    let far = |stop: &Stop| {
        let up = stop.says.first().filter(|_| in_both).map_or(0., |said| (said.y - y).abs());
        (stop.at - x).hypot(up)
    };
    (0..stops.len()).min_by(|a, b| far(&stops[*a]).total_cmp(&far(&stops[*b])))
}

fn paint(chart: &Chart, bounds: Bounds<Pixels>, theme: &Theme, window: &mut Window) {
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let at = |x: f32, y: f32| bounds.origin + point(px(x * width), px(y * height));
    for (y, _) in &chart.scale {
        let line = Bounds::new(at(0., *y), size(bounds.size.width, px(1.)));
        window.paint_quad(fill(line, theme.hairline));
    }
    let trace = |mut path: PathBuilder, points: &[(f32, f32)], closed: bool| {
        let (first, rest) = points.split_first()?;
        path.move_to(at(first.0, first.1));
        rest.iter().for_each(|(x, y)| path.line_to(at(*x, *y)));
        if closed {
            path.close();
        }
        path.build().ok()
    };
    // Many dots are small ones.
    let many = chart.shapes.len() > 150;
    for shape in &chart.shapes {
        match shape {
            Shape::Area { tint, points } => {
                if let Some(path) = trace(PathBuilder::fill(), points, true) {
                    window.paint_path(path, color(tint, theme).opacity(0.2));
                }
            }
            Shape::Line { tint, points } => {
                if let Some(path) = trace(PathBuilder::stroke(px(1.75)), points, false) {
                    window.paint_path(path, color(tint, theme));
                }
            }
            Shape::Bar { tint, x, y, w, h } => {
                let wide = (w * width - 1.).max(1.);
                let bar = Bounds::new(at(*x, *y), size(px(wide), px((h * height).max(1.))));
                window.paint_quad(fill(bar, color(tint, theme)).corner_radii(px((wide / 4.).min(3.))));
            }
            Shape::Dot { tint, x, y } => dot(at(*x, *y), if many { 2. } else { 3. }, color(tint, theme), window),
            Shape::Slice { tint, from, to } => slice(bounds, *from, *to, color(tint, theme), window),
        }
    }
    for mark in &chart.marks {
        let ink = color(&mark.tint, theme);
        let mut x = 0.;
        while x < width {
            let dash = Bounds::new(at(0., mark.y) + point(px(x), px(0.)), size(px(5_f32.min(width - x)), px(1.)));
            window.paint_quad(fill(dash, ink));
            x += 9.;
        }
    }
}

fn dot(middle: Point<Pixels>, wide: f32, color: Hsla, window: &mut Window) {
    let bounds = Bounds::centered_at(middle, size(px(2. * wide), px(2. * wide)));
    window.paint_quad(fill(bounds, color).corner_radii(px(wide)));
}

/// A piece of a ring.
fn slice(bounds: Bounds<Pixels>, from: f32, to: f32, color: Hsla, window: &mut Window) {
    let middle = bounds.center();
    let outer = f32::from(bounds.size.width.min(bounds.size.height)) / 2.;
    let inner = outer * 0.64;
    let at = |turn: f32, radius: f32| middle + point(px((turn * TAU).sin() * radius), px(-(turn * TAU).cos() * radius));
    // A little air between two.
    let gap = if to - from > 0.999 { 0. } else { (0.0035_f32).min((to - from) / 4.) };
    let (from, to) = (from + gap, to - gap);
    let steps = ((to - from) * 120.).ceil().max(2.) as usize;
    let turns = (0..=steps).map(|ix| from + (to - from) * ix as f32 / steps as f32);
    let mut path = PathBuilder::fill();
    path.move_to(at(from, outer));
    turns.clone().skip(1).for_each(|turn| path.line_to(at(turn, outer)));
    turns.rev().for_each(|turn| path.line_to(at(turn, inner)));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn legend(keys: &[Key], theme: &Theme) -> Vec<Div> {
    let key = |key: &Key| {
        let name = div().min_w_0().truncate().child(key.name.clone());
        div().flex().items_center().gap(px(6.)).child(ui::dot(color(&key.tint, theme))).child(name)
    };
    keys.iter().map(key).collect()
}

fn small(theme: &Theme) -> Div {
    div().text_size(ui::words(11.)).line_height(ui::words(14.)).text_color(theme.faint)
}

/// Slices, with their names and values beside them.
fn ring(chart: Chart, theme: &Theme) -> Div {
    let keys = chart.legend.iter().zip(legend(&chart.legend, theme)).map(|(key, row)| {
        let value = div().flex_none().text_color(theme.text).child(key.value.clone());
        div().w_full().flex().justify_between().gap(px(14.)).child(row.min_w_0()).child(value)
    });
    let keys: Vec<_> = keys.collect();
    let total = chart.total.clone().unwrap_or_default();
    let theme = *theme;
    let drawn = canvas(|_, _, _| (), move |bounds, (), window, _| paint(&chart, bounds, &theme, window));
    let total = div().absolute().inset_0().flex().items_center().justify_center().child(total);
    let total = total.text_size(ui::words(15.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(theme.text);
    let round = div().relative().flex_none().size(px(RING)).child(drawn.absolute().size_full()).child(total);
    let keys = div().flex_1().min_w(px(150.)).max_w(px(320.)).flex().flex_col().gap(px(7.)).children(keys);
    let row = div().w_full().flex().flex_wrap().items_center().gap(px(20.));
    row.text_size(ui::words(12.)).line_height(ui::words(16.)).text_color(theme.muted).child(round).child(keys)
}

impl Parts {
    pub(super) fn chart(&mut self, part: &Value, key: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (made, theme) = (chart::chart(part), *theme);
        let spoken = SharedString::from(chart::spoken(part));
        let whole = div().id(element("chart", key)).role(gpui::Role::Image).aria_label(spoken).w_full();
        if made.total.is_some() {
            return whole.child(ring(made, &theme)).into_any_element();
        }
        let usual = if made.is_plain { PLAIN } else { HIGH };
        let high = part["height"].as_f64().map_or(usual, |high| (high as f32).clamp(12., 2000.));
        if made.is_plain {
            let drawn = canvas(|_, _, _| (), move |bounds, (), window, _| paint(&made, bounds, &theme, window));
            return whole.h(px(high)).child(drawn.size_full()).into_any_element();
        }

        let (is_dots, action) = (part["kind"] == "dots", part["do"].clone());
        let pointed = self.pointed.as_ref().filter(|(chart, _)| chart == key).map(|(_, ix)| *ix);
        let stop = pointed.and_then(|ix| made.stops.get(ix)).cloned();
        let keys = legend(&made.legend, &theme);
        let legend =
            (!keys.is_empty()).then(|| div().flex().flex_wrap().gap(px(12.)).text_color(theme.muted).children(keys));
        // The widest of them makes the room.
        let widest = made.scale.iter().map(|(_, label)| label).max_by_key(|label| label.chars().count());
        let widest = widest.cloned().unwrap_or_default();
        let beside = made
            .scale
            .iter()
            .map(|(y, label)| div().absolute().right_0().top(px(y * high)).mt(ui::words(-7.)).child(label.clone()));
        let scale =
            div().relative().flex_none().whitespace_nowrap().h(px(high)).child(div().opacity(0.).child(widest.clone()));
        let scale = scale.children(beside.collect::<Vec<_>>());
        let below = made.below.iter().map(|(x, label)| {
            // Those at the ends stay within.
            let wide = 1. / made.below.len().max(1) as f32;
            let (left, align) = match *x {
                x if x < wide / 2. => (0., TextAlign::Left),
                x if x > 1. - wide / 2. => (1. - wide, TextAlign::Right),
                x => (x - wide / 2., TextAlign::Center),
            };
            let label = div().w_full().truncate().text_align(align).child(label.clone());
            div().absolute().top_0().left(gpui::relative(left)).w(gpui::relative(wide)).px(px(2.)).child(label)
        });
        let below: Vec<_> = below.collect();
        let marks = made.marks.iter().filter(|mark| !mark.label.is_empty()).map(|mark| {
            let under = mark.y * high < 16.;
            let label = div().absolute().left(px(4.)).top(px(mark.y * high)).text_color(color(&mark.tint, &theme));
            label.mt(if under { px(2.) } else { ui::words(-15.) }).child(mark.label.clone())
        });
        let marks: Vec<_> = marks.collect();

        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let (measured, stops) = (bounds.clone(), Rc::new(made.stops.clone()));
        let of_mouse = move |at: Point<Pixels>| {
            let (room, at) = (bounds.get(), at - bounds.get().origin);
            let share = |at: Pixels, of: Pixels| f32::from(at) / f32::from(of).max(1.);
            nearest(&stops, (share(at.x, room.size.width), share(at.y, room.size.height)), is_dots)
        };
        let points = made.stops.iter().map(|stop| stop.index).collect::<Vec<_>>();
        let shown = stop.clone();
        let drawn = canvas(
            move |bounds, _, _| measured.set(bounds),
            move |bounds, (), window, _| {
                paint(&made, bounds, &theme, window);
                let Some(stop) = &shown else { return };
                let x = bounds.origin.x + bounds.size.width * stop.at;
                if !is_dots {
                    let line = Bounds::new(point(x, bounds.origin.y), size(px(1.), bounds.size.height));
                    window.paint_quad(fill(line, theme.muted.opacity(0.5)));
                }
                for said in &stop.says {
                    let middle = point(x, bounds.origin.y + bounds.size.height * said.y);
                    dot(middle, 4.5, theme.canvas, window);
                    dot(middle, 3., color(&said.tint, &theme), window);
                }
            },
        );
        let (chart, clicked) = (key.to_owned(), of_mouse.clone());
        let room = div()
            .id(element("chart-room", key))
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(high))
            .child(drawn.absolute().size_full())
            .children(marks)
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                let now = of_mouse(event.position).map(|ix| (chart.clone(), ix));
                if this.pointed != now {
                    this.pointed = now;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !over && this.pointed.take().is_some() {
                    cx.notify();
                }
            }))
            .when(!action.is_null(), |d| {
                d.cursor_pointer().on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    if let Some(index) = clicked(event.position()).and_then(|ix| points.get(ix)) {
                        this.act(&action, (*index).into(), cx);
                    }
                }))
            })
            .children(stop.map(|stop| said(&stop, &theme)));
        let names = (!below.is_empty()).then(|| {
            let ends = div().flex_none().whitespace_nowrap().h_0().opacity(0.).child(widest);
            let names = div().relative().flex_1().min_w_0().h(ui::words(14.)).children(below);
            div().flex().gap(px(8.)).child(names).child(ends)
        });
        let words = small(&theme).w_full().flex().flex_col().gap(px(6.));
        let chart = div().flex().gap(px(8.)).child(room).child(scale);
        // Room for half a line of the scale above and below.
        whole.py(px(5.)).child(words.children(legend).child(chart).children(names)).into_any_element()
    }
}

/// What there is where one points, on the side where it covers nothing of it.
fn said(stop: &Stop, theme: &Theme) -> Div {
    let label = (!stop.label.is_empty()).then(|| div().text_color(theme.muted).child(stop.label.clone()));
    let rows = stop.says.iter().map(|said| {
        let name = (!said.name.is_empty()).then(|| div().text_color(theme.muted).child(said.name.clone()));
        let value = div().text_color(theme.text).child(said.value.clone());
        div().flex().items_center().gap(px(6.)).child(ui::dot(color(&said.tint, theme))).children(name).child(value)
    });
    let card = div().absolute().top(px(4.)).px(px(9.)).py(px(7.)).flex().flex_col().gap(px(4.));
    let card = match stop.at > 0.5 {
        true => card.right(gpui::relative(1. - stop.at)).mr(px(10.)),
        false => card.left(gpui::relative(stop.at)).ml(px(10.)),
    };
    card.whitespace_nowrap().glass(Glass::Menu, 9., theme).children(label).children(rows)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_nearest_place_is_shown() {
        let line = chart::chart(&json!({"series": [{"values": [1, 2, 3]}]}));
        assert_eq!(nearest(&line.stops, (0.7, 0.), false), Some(1));
        let dots = chart::chart(&json!({"kind": "dots", "series": [{"values": [[1, 0], [1.1, 10], [9, 5]]}]}));
        let at = nearest(&dots.stops, (0.05, 0.), true).unwrap();
        assert_eq!(dots.stops[at].says[0].value, "10");
        assert_eq!(nearest(&[], (0., 0.), true), None);
    }
}
