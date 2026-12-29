//! Free drawing. A plugin says which shapes there are; moving and zooming the ground, taking
//! shapes along and drawing new ones happens here, at once, and it only hears what came of it.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, Div, ExternalPaths, FontWeight, Hsla, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PathBuilder, PinchEvent, Pixels, Point, RenderImage, ScrollEvent, SharedString,
    TextAlign, TextRun, TransformationMatrix, Window, canvas, div, fill, font, point, prelude::*, px, size,
};
use serde_json::{Value, json};
use tive_core::drawing::{self, Area, Camera, Kind, Shape};

use super::reading::Shot;
use super::{DraggedFile, Parts, PartsEvent, element, some, text, tone};
use crate::glass::{Glass, Material as _};
use crate::motion::Glide;
use crate::theme::{MONO, SANS, Theme};
use crate::ui::{self, Hinted as _, Reachable as _};

/// Less than this is a click, however shaky.
const SLIP: f32 = 4.;
/// The corner by which something is made larger.
const CORNER: f32 = 14.;
/// So long, what was let go stays where it is, until the plugin says where it belongs.
const TRUSTED: Duration = Duration::from_millis(1200);
/// Of a block that lies there, by which it is taken along.
const TITLE: f32 = 26.;
/// More are not animated, as nobody could follow them.
const MOST_GLIDING: usize = 400;

enum Hold {
    Ground {
        last: Point<Pixels>,
    },
    /// Off its place by so much of the ground.
    Shape {
        key: String,
        sizes: bool,
        by: (f32, f32),
    },
    /// Something new, with the tool.
    Made {
        points: Vec<drawing::Point>,
    },
}

#[derive(Default)]
pub struct Drawing {
    /// What the shapes were made of.
    tree: Option<Rc<Value>>,
    shapes: Rc<Vec<Shape>>,
    /// What it is asked for besides them, which each frame hands to those that listen.
    about: Rc<Value>,
    camera: Option<Camera>,
    room: Rc<Cell<Bounds<Pixels>>>,
    hold: Option<(Hold, Point<Pixels>, bool)>,
    /// Let go there, by their key, and since when.
    dropped: HashMap<String, (Area, Instant)>,
    glides: HashMap<String, [Glide; 4]>,
    over: Option<String>,
}

/// Colours of shapes: tones, and what the page itself is made of.
fn ink(name: &str, theme: &Theme) -> Option<Hsla> {
    match name {
        "" | "none" => None,
        "text" => Some(theme.text),
        "line" => Some(theme.text.opacity(0.18)),
        "raised" => Some(theme.raised),
        "page" => Some(theme.canvas),
        "white" => Some(gpui::white()),
        "black" => Some(gpui::black()),
        other => tone(other, theme),
    }
}

/// Black or white, whichever can be read on it.
fn readable_on(color: Hsla) -> Hsla {
    let rgb = color.to_rgb();
    let bright = 0.299 * rgb.r + 0.587 * rgb.g + 0.114 * rgb.b;
    if bright > 0.58 { gpui::black().opacity(0.86) } else { gpui::white() }
}

/// What a frame is painted with.
struct Frame {
    shapes: Rc<Vec<Shape>>,
    /// Where each of them is, on the screen from the corner of the drawing.
    places: Vec<Area>,
    pictures: HashMap<usize, Arc<RenderImage>>,
    camera: Camera,
    theme: Theme,
}

impl Frame {
    fn paint(&self, ix: usize, corner: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let (shape, at, theme) = (&self.shapes[ix], self.places[ix], &self.theme);
        let zoom = self.camera.zoom;
        let of = &shape.of;
        let fade = of["fade"].as_f64().map_or(1., |fade| (1. - fade as f32).clamp(0., 1.));
        let on_screen = |x: f32, y: f32| point(corner.x + px(x), corner.y + px(y));
        let bounds = Bounds::new(on_screen(at.x, at.y), size(px(at.w), px(at.h)));
        let plain = matches!(shape.kind, Kind::Rect | Kind::Circle) && of["fill"].is_null() && of["line"].is_null();
        let filled = if plain { Some(theme.raised) } else { ink(text(of, "fill"), theme) };
        let soft = if of["soft"] == true { 0.18 } else { 1. };
        let lined = if plain { ink("line", theme) } else { ink(text(of, "line"), theme) };
        // Thin lines stay lines, however far away.
        let thick = (shape.thick * zoom).max(if shape.thick > 0. { 0.75 } else { 0. });
        match shape.kind {
            Kind::Rect | Kind::Circle => {
                let least = at.w.min(at.h) / 2.;
                let round = of["round"].as_f64().map_or(0., |round| round as f32 * zoom).min(least);
                let is_even = (at.w - at.h).abs() < 0.5;
                if shape.kind == Kind::Circle && !is_even {
                    ellipse(
                        bounds,
                        filled.map(|color| color.opacity(soft * fade)),
                        lined.map(|c| c.opacity(fade)),
                        thick,
                        window,
                    );
                } else {
                    let round = if shape.kind == Kind::Circle { least } else { round };
                    let quad =
                        fill(bounds, filled.map_or(gpui::transparent_black(), |color| color.opacity(soft * fade)));
                    let quad = quad.corner_radii(px(round));
                    let quad = match lined {
                        Some(color) => quad.border_widths(px(thick)).border_color(color.opacity(fade)),
                        None => quad,
                    };
                    window.paint_quad(quad);
                }
                if let Some(words) = some(of, "text") {
                    let usual = match (filled, soft < 1.) {
                        (Some(color), false) if !plain => readable_on(color),
                        (Some(color), true) => color,
                        _ => theme.text,
                    };
                    let color = ink(text(of, "tone"), theme).unwrap_or(usual).opacity(fade);
                    self.words(of, words, at, corner, color, true, window, cx);
                }
            }
            Kind::Text => {
                let color = ink(text(of, "tone"), theme).unwrap_or(theme.text).opacity(fade);
                self.words(of, text(of, "text"), at, corner, color, false, window, cx);
            }
            Kind::Line => {
                let moved = (at.x - self.camera.area(shape.area).x, at.y - self.camera.area(shape.area).y);
                let points = shape.points.iter().map(|one| {
                    let (x, y) = self.camera.screen(*one);
                    on_screen(x + moved.0, y + moved.1)
                });
                let points: Vec<_> = points.collect();
                let color = lined.unwrap_or(theme.text).opacity(fade);
                if let Some(filled) = filled.filter(|_| shape.closed) {
                    trace(
                        PathBuilder::fill(),
                        &points,
                        of["smooth"] == true,
                        true,
                        filled.opacity(soft * fade),
                        window,
                    );
                }
                let dash = if of["dash"] == true { Some([px(thick * 3.), px(thick * 2.5)]) } else { None };
                let line = PathBuilder::stroke(px(thick));
                let line = dash.iter().fold(line, |line, dash| line.dash_array(dash));
                trace(line, &points, of["smooth"] == true, shape.closed, color, window);
                let ends = text(of, "arrow");
                if let [.., before, last] = points[..]
                    && matches!(ends, "end" | "both")
                {
                    arrow(before, last, thick, color, window);
                }
                if let [first, after, ..] = points[..]
                    && matches!(ends, "start" | "both")
                {
                    arrow(after, first, thick, color, window);
                }
            }
            Kind::Icon => {
                let color = ink(text(of, "tone"), theme).unwrap_or(theme.soft).opacity(fade);
                let name = SharedString::from(ui::known_icon(text(of, "icon")));
                window.paint_svg(bounds, name, None, TransformationMatrix::unit(), color, cx).ok();
            }
            Kind::Picture => match self.pictures.get(&ix) {
                Some(picture) => {
                    let round = px(of["round"].as_f64().unwrap_or(0.) as f32 * zoom);
                    let all = picture.size(0);
                    let (wide, high) = (i32::from(all.width) as f32, i32::from(all.height) as f32);
                    // All of its room is covered, and what is too much is cut off.
                    let scale = (at.w / wide.max(1.)).max(at.h / high.max(1.));
                    let large = size(px(wide * scale), px(high * scale));
                    let corner = bounds.center() - point(large.width / 2., large.height / 2.);
                    window
                        .paint_image(bounds, Bounds::new(corner, large), round.into(), picture.clone(), 0, false)
                        .ok();
                }
                None => window.paint_quad(fill(bounds, theme.raised).corner_radii(px(6. * zoom))),
            },
            // It is drawn by whoever it belongs to.
            Kind::Block => {}
        }
    }

    #[expect(clippy::too_many_arguments, reason = "text needs to know that much")]
    fn words(
        &self,
        of: &Value,
        words: &str,
        at: Area,
        corner: Point<Pixels>,
        color: Hsla,
        centred: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let zoom = self.camera.zoom;
        let points = of["size"].as_f64().unwrap_or(14.).clamp(1., 400.) as f32;
        // Nobody can read it, and it costs as much as if one could.
        if points * zoom < 2.5 || words.is_empty() {
            return;
        }
        let mut face = font(if of["mono"] == true { MONO } else { SANS });
        if of["strong"] == true {
            face.weight = FontWeight::SEMIBOLD;
        }
        let words = SharedString::from(words.to_owned());
        let run = TextRun {
            len: words.len(),
            font: face,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let wraps = centred || of["w"].is_number();
        // As large as it is on the ground, so that lines break at the same place however close one looks.
        let start = point((corner.x + px(at.x)) / zoom, (corner.y + px(at.y)) / zoom);
        let bounds = Bounds::new(start, size(px(at.w / zoom), px(at.h / zoom)));
        let edge = if centred { px(4.) } else { px(0.) };
        let wide = (bounds.size.width - edge * 2.).max(px(1.));
        let system = window.text_system().clone();
        let Ok(lines) = system.shape_text(words, px(points), &[run], wraps.then_some(wide), None) else { return };
        let tall = px(points * 1.35);
        let high = lines.iter().map(|line| line.size(tall).height).fold(px(0.), |all, one| all + one);
        let align = match text(of, "align") {
            "center" => TextAlign::Center,
            "end" => TextAlign::Right,
            "" if centred => TextAlign::Center,
            _ => TextAlign::Left,
        };
        let top = if centred { bounds.origin.y + (bounds.size.height - high) / 2. } else { bounds.origin.y };
        let mut at = point(bounds.origin.x + edge, top);
        let room = Bounds::new(at, size(wide, high));
        window.with_zoom(zoom, |window| {
            for line in lines {
                line.paint(at, tall, align, wraps.then_some(room), window, cx).ok();
                at.y += line.size(tall).height;
            }
        });
    }
}

fn ellipse(bounds: Bounds<Pixels>, filled: Option<Hsla>, lined: Option<Hsla>, thick: f32, window: &mut Window) {
    let radii = point(bounds.size.width / 2., bounds.size.height / 2.);
    let middle = bounds.center();
    let paint = |mut path: PathBuilder, color: Hsla, window: &mut Window| {
        path.move_to(point(middle.x - radii.x, middle.y));
        path.arc_to(radii, px(0.), false, true, point(middle.x + radii.x, middle.y));
        path.arc_to(radii, px(0.), false, true, point(middle.x - radii.x, middle.y));
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    };
    if let Some(color) = filled {
        paint(PathBuilder::fill(), color, window);
    }
    if let Some(color) = lined.filter(|_| thick > 0.) {
        paint(PathBuilder::stroke(px(thick)), color, window);
    }
}

fn trace(
    mut path: PathBuilder,
    points: &[Point<Pixels>],
    smooth: bool,
    closed: bool,
    color: Hsla,
    window: &mut Window,
) {
    let Some(first) = points.first() else { return };
    path.move_to(*first);
    if points.len() == 1 {
        // A dot, as one makes with a pen.
        path.line_to(*first + point(px(0.1), px(0.1)));
    }
    if smooth && points.len() > 2 {
        // Through the middle of every two, with the corners pulling.
        for two in points[1..].windows(2) {
            path.curve_to(point((two[0].x + two[1].x) / 2., (two[0].y + two[1].y) / 2.), two[0]);
        }
        path.line_to(points[points.len() - 1]);
    } else {
        points.iter().skip(1).for_each(|one| path.line_to(*one));
    }
    if closed {
        path.close();
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn arrow(from: Point<Pixels>, to: Point<Pixels>, thick: f32, color: Hsla, window: &mut Window) {
    let (dx, dy) = (f32::from(to.x - from.x), f32::from(to.y - from.y));
    let long = dx.hypot(dy).max(0.001);
    let (dx, dy, reach) = (dx / long, dy / long, 5. + thick * 2.6);
    let tip = point(to.x + px(dx * thick), to.y + px(dy * thick));
    let side = |turn: f32| {
        point(
            to.x - px(dx * reach) + px(-dy * reach * 0.55 * turn),
            to.y - px(dy * reach) + px(dx * reach * 0.55 * turn),
        )
    };
    trace(PathBuilder::fill(), &[tip, side(1.), side(-1.)], false, true, color, window);
}

/// Whether the ground can be moved: where nothing is said, if it fills the page.
fn moves(part: &Value) -> bool {
    part["moves"].as_bool().unwrap_or(part["grow"] == true)
}

fn is_chosen(part: &Value, shape: &Shape) -> bool {
    let id = &shape.of["id"];
    !id.is_null() && (part["chosen"] == *id || part["chosen"].as_array().is_some_and(|all| all.contains(id)))
}

impl Drawing {
    /// On the ground, from a place in the window.
    fn ground(&self, at: Point<Pixels>) -> drawing::Point {
        self.camera.unwrap_or_default().ground(self.near(at))
    }

    fn near(&self, at: Point<Pixels>) -> drawing::Point {
        let corner = self.room.get().origin;
        (f32::from(at.x - corner.x), f32::from(at.y - corner.y))
    }

    fn at(&self, at: Point<Pixels>, fits: impl Fn(&Shape) -> bool) -> Option<&Shape> {
        drawing::at(&self.shapes, self.ground(at), self.camera.unwrap_or_default().zoom, fits)
    }

    /// Where something is while it is held, was let go, or is on its way there.
    fn place(&mut self, shape: &Shape, window: &Window, cx: &App) -> Area {
        let mut area = shape.area;
        if let Some((Hold::Shape { key, sizes, by }, _, true)) = &self.hold
            && *key == shape.key
        {
            area = held(area, *sizes, *by);
            self.glides.remove(key);
            return area;
        }
        if let Some((there, since)) = self.dropped.get(&shape.key) {
            if since.elapsed() < TRUSTED {
                return *there;
            }
            self.dropped.remove(&shape.key);
        }
        if shape.of["id"].is_null() || self.shapes.len() > MOST_GLIDING {
            return area;
        }
        let to = [area.x, area.y, area.w, area.h];
        let glides = self.glides.entry(shape.key.clone()).or_insert_with(|| to.map(Glide::of_points));
        let [x, y, w, h] = std::array::from_fn(|ix| glides[ix].to(to[ix], window, cx));
        Area::new(x, y, w, h)
    }
}

fn held(area: Area, sizes: bool, by: (f32, f32)) -> Area {
    match sizes {
        true => Area { w: (area.w + by.0).max(8.), h: (area.h + by.1).max(8.), ..area },
        false => Area { x: area.x + by.0, y: area.y + by.1, ..area },
    }
}

impl Parts {
    pub(super) fn drawing(
        &mut self,
        part: &Value,
        key: &str,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tree = self.tree.clone();
        let own = self.drawings.entry(key.to_owned()).or_default();
        if own.tree.as_ref().is_none_or(|before| !Rc::ptr_eq(before, &tree)) {
            own.shapes = Rc::new(drawing::shapes(part));
            let about = part.as_object().into_iter().flatten().filter(|(name, _)| *name != "items");
            own.about = Rc::new(about.map(|(name, value)| (name.clone(), value.clone())).collect());
            own.tree = Some(tree);
            // The plugin has said where it belongs.
            own.dropped.clear();
            let shapes = own.shapes.clone();
            own.glides.retain(|key, _| shapes.iter().any(|shape| shape.key == *key));
        }
        let (room, shapes, about) = (own.room.clone(), own.shapes.clone(), own.about.clone());
        let bounds = room.get();
        let (wide, high) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        // Until someone moves it, it shows what the plugin wants to be seen.
        let camera = own.camera.unwrap_or_else(|| Camera::first(part, &shapes, (wide, high)));
        let sight = Area::new(0., 0., wide, high).grown(40.);
        let places: Vec<Area> = shapes.iter().map(|shape| camera.area(own.place(shape, window, cx))).collect();
        let is_seen = |ix: &usize| places[*ix].grown(shapes[*ix].thick * camera.zoom).meets(&sight);
        let seen: Vec<usize> = (0..shapes.len()).filter(is_seen).collect();
        let own_hold = self.drawings.get(key).and_then(|own| own.hold.as_ref());
        let made = own_hold.and_then(|(hold, _, moved)| match hold {
            Hold::Made { points } if *moved => Some(points.clone()),
            _ => None,
        });
        let is_held = own_hold.is_some();
        let over = self.drawings.get(key).and_then(|own| own.over.clone());
        let mut pictures = HashMap::new();
        for ix in seen.iter().filter(|ix| shapes[**ix].kind == Kind::Picture) {
            let of = &shapes[*ix].of;
            // Sharp enough for how large it is, in a few steps, so that zooming does not load it anew each time.
            let side = (places[*ix].w.max(places[*ix].h) * 2.).clamp(200., 2400.) as u64;
            let side = side.next_power_of_two().min(2400);
            if let Shot::There(picture) = self.shot(text(of, "path"), some(of, "entry"), side, cx) {
                pictures.insert(*ix, picture.clone());
            }
        }
        let frame = Rc::new(Frame { shapes: shapes.clone(), places: places.clone(), pictures, camera, theme: *theme });
        // Between what is painted lie blocks, which are elements: what comes after one lies above it.
        let mut layers: Vec<AnyElement> = Vec::new();
        let mut run: Vec<usize> = Vec::new();
        let sheet = |run: Vec<usize>| {
            let frame = frame.clone();
            let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, cx: &mut App| {
                run.iter().for_each(|ix| frame.paint(*ix, bounds.origin, window, cx));
            };
            canvas(|_, _, _| (), paint).absolute().size_full().into_any_element()
        };
        // The corner with the buttons for how close one is, and shapes, can lie above a block.
        let buttons = Area::new(wide - 110., high - 50., 110., 50.);
        for (at, ix) in seen.iter().copied().enumerate() {
            if shapes[ix].kind != Kind::Block {
                run.push(ix);
                continue;
            }
            let mut above = seen[at + 1..].iter().map(|ix| places[*ix]).chain([buttons]);
            let is_free = !above.any(|one| one.meets(&places[ix]));
            layers.push(sheet(std::mem::take(&mut run)));
            layers.push(self.held_block(&shapes[ix], places[ix], camera.zoom, is_free, theme, window, cx));
        }
        layers.push(sheet(run));
        let marks = shapes.iter().zip(&places).filter_map(|(shape, at)| {
            let is_over = over.as_ref() == Some(&shape.key) && shape.acts();
            let strong = if is_chosen(part, shape) {
                0.9
            } else if is_over {
                0.35
            } else {
                return None;
            };
            let at = at.grown(3.);
            let round = shape.of["round"].as_f64().unwrap_or(2.) as f32 * camera.zoom + 3.;
            let round = if shape.kind == Kind::Circle { at.w.min(at.h) / 2. } else { round };
            let mark = div().absolute().left(px(at.x)).top(px(at.y)).w(px(at.w)).h(px(at.h)).rounded(px(round));
            let mark = mark.border_color(theme.accent.opacity(strong)).border(px(1.5));
            Some(mark.when(shape.sizes() && strong > 0.3, |d| d.child(corner(theme))).into_any_element())
        });
        let marks: Vec<_> = marks.collect();
        let (tool, page) = (text(part, "tool").to_owned(), cx.entity().downgrade());
        let ghost = made.map(|points| {
            let (tool, theme) = (tool.clone(), *theme);
            let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
                let on_screen = |at: &drawing::Point| {
                    let (x, y) = camera.screen(*at);
                    bounds.origin + point(px(x), px(y))
                };
                let (Some(first), Some(last)) = (points.first().map(on_screen), points.last().map(on_screen)) else {
                    return;
                };
                let line = || PathBuilder::stroke(px((2. * camera.zoom).max(1.)));
                match &*tool {
                    "pen" => {
                        let points: Vec<_> = points.iter().map(on_screen).collect();
                        trace(line(), &points, true, false, theme.text, window);
                    }
                    "line" => trace(line(), &[first, last], false, false, theme.accent, window),
                    _ => {
                        let area = Bounds::from_corners(first.min(&last), first.max(&last));
                        let quad = fill(area, theme.accent.opacity(0.1)).corner_radii(px(4.));
                        window.paint_quad(quad.border_widths(px(1.5)).border_color(theme.accent));
                    }
                }
            };
            canvas(|_, _, _| (), paint).absolute().size_full()
        });
        let measure = canvas(
            move |bounds, window, _| {
                if room.replace(bounds).size != bounds.size {
                    window.on_next_frame(move |_, cx| drop(page.update(cx, |_, cx| cx.notify())));
                }
            },
            |_, (), _, _| {},
        );
        let can_move = moves(part);
        let grid = (!text(part, "grid").is_empty()).then(|| grid(text(part, "grid") == "lines", camera, theme));
        let hovered = over.is_some_and(|key| shapes.iter().any(|shape| shape.key == key && shape.acts()));
        let cursor = match (is_held, hovered, tool.is_empty()) {
            (true, _, true) if can_move || hovered => CursorStyle::ClosedHand,
            (_, true, _) => CursorStyle::PointingHand,
            (_, _, false) => CursorStyle::Crosshair,
            _ if can_move => CursorStyle::OpenHand,
            _ => CursorStyle::Arrow,
        };
        let on = |key: &str| (key.to_owned(), about.clone());
        let ((down, for_down), (menu, for_menu)) = (on(key), on(key));
        let ((go, for_go), (up, for_up)) = (on(key), on(key));
        let (out, for_out) = on(key);
        let (wheel, pinch) = (key.to_owned(), key.to_owned());
        let ground = div()
            .id(element("drawing", key))
            .relative()
            .overflow_hidden()
            .cursor(cursor)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event, window, cx| {
                    window.focus(&this.focus, cx);
                    this.take(&down, &for_down, event, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let own = this.drawings.get(&menu);
                    let shape = own.and_then(|own| own.at(event.position, |shape| shape.menu().is_some()));
                    let items = shape.and_then(Shape::menu).or(for_menu["menu"].as_array()).cloned();
                    if let Some(items) = items {
                        cx.stop_propagation();
                        this.open_menu(items, event.position, cx);
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |this, event, _, cx| this.go(&go, &for_go, event, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(move |this, event, _, cx| this.let_go(&up, &for_up, event, cx)))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, event, _, cx| this.let_go(&out, &for_out, event, cx)),
            )
            .when(can_move, |d| {
                d.on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                    cx.stop_propagation();
                    let by = event.delta.pixel_delta(px(20.));
                    let closer = event.modifiers.platform || event.modifiers.control;
                    this.look_elsewhere(&wheel, cx, |camera, near| match closer {
                        true => camera.zoom_at(near(event.position), (f32::from(by.y) * 0.004).exp()),
                        false => camera.pan(f32::from(by.x), f32::from(by.y)),
                    });
                }))
                .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| {
                    cx.stop_propagation();
                    this.look_elsewhere(&pinch, cx, |camera, near| {
                        camera.zoom_at(near(event.position), 1. + event.delta)
                    });
                }))
            })
            .child(measure.absolute().size_full())
            .children(grid)
            // Until it is known how large it is, nothing would be in its place.
            .when(wide > 0., |d| d.children(layers).children(marks).children(ghost))
            .children(can_move.then(|| self.lens(key, camera, theme, cx)));
        let ground = match part["drop"].is_null() {
            true => ground,
            false => self.takes_files(ground, key, &part["drop"], theme, cx),
        };
        let ground = match part["grow"] == true {
            true => ground.w_full().flex_1().min_h_0().h_full(),
            false => ground.w_full().h(px(part["height"].as_f64().unwrap_or(300.) as f32)).rounded(px(11.)),
        };
        ground.into_any_element()
    }

    /// Files that are let go on it, from Tive or elsewhere, with where on the ground that was.
    fn takes_files(
        &self,
        ground: gpui::Stateful<Div>,
        key: &str,
        action: &Value,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let tint = theme.accent.opacity(0.08);
        let (outer, inner) = ((key.to_owned(), action.clone()), (key.to_owned(), action.clone()));
        ground
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(tint))
            .drag_over::<DraggedFile>(move |s, _, _, _| s.bg(tint))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.dropped_at(&outer.0, &outer.1, paths.paths().to_vec(), window, cx);
            }))
            .on_drop(cx.listener(move |this, file: &DraggedFile, window, cx| {
                cx.stop_propagation();
                // Those are of the computer that is looked at already.
                let Some((x, y)) = this.let_go_at(&inner.0, window) else { return };
                this.act(&inner.1, json!({"paths": [file.path], "x": x, "y": y}), cx);
            }))
    }

    fn let_go_at(&self, key: &str, window: &Window) -> Option<(f32, f32)> {
        let (x, y) = self.drawings.get(key)?.ground(window.mouse_position());
        Some((x.round(), y.round()))
    }

    fn dropped_at(&self, key: &str, action: &Value, paths: Vec<PathBuf>, window: &Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        cx.emit(PartsEvent::Dropped { action: action.clone(), paths, at: self.let_go_at(key, window) });
    }

    /// Closer, further, and all of it.
    fn lens(&self, key: &str, camera: Camera, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let step = |icon: &'static str, tip: &'static str, by: f32, cx: &mut Context<Self>| {
            let key = key.to_owned();
            ui::icon_button(element(tip, &key), icon, theme).size(px(24.)).hint(tip).on_click(cx.listener(
                move |this, _, _, cx| {
                    let room = this.drawings.get(&key).map(|own| own.room.get()).unwrap_or_default();
                    this.look_elsewhere(&key, cx, |camera, near| camera.zoom_at(near(room.center()), by));
                },
            ))
        };
        let all = key.to_owned();
        let share = div()
            .id(element("all of it", key))
            .reachable(theme)
            .aria_label(format!("{:.0} percent", camera.zoom * 100.))
            .min_w(px(40.))
            .text_center()
            .cursor_pointer()
            .hint("See all of it")
            .child(format!("{:.0} %", camera.zoom * 100.))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.drawings.get_mut(&all).into_iter().for_each(|own| own.camera = None);
                cx.notify();
            }));
        div()
            .absolute()
            .right(px(8.))
            .bottom(px(8.))
            .occlude()
            .cursor(CursorStyle::Arrow)
            .h(ui::row(28.))
            .px(px(2.))
            .flex()
            .items_center()
            .glass(Glass::Menu, 9., theme)
            .text_size(ui::words(11.5))
            .text_color(theme.muted)
            .child(step("minus", "Further away", 1. / 1.3, cx))
            .child(share)
            .child(step("plus", "Closer", 1.3, cx))
    }

    fn look_elsewhere(
        &mut self,
        key: &str,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Camera, &dyn Fn(Point<Pixels>) -> drawing::Point),
    ) {
        let Some(tree) = super::find(&self.tree, "", key).cloned() else { return };
        let Some(own) = self.drawings.get_mut(key) else { return };
        let room = own.room.get();
        let size = (f32::from(room.size.width), f32::from(room.size.height));
        let mut camera = own.camera.unwrap_or_else(|| Camera::first(&tree, &own.shapes, size));
        change(&mut camera, &|at| (f32::from(at.x - room.origin.x), f32::from(at.y - room.origin.y)));
        own.camera = Some(camera);
        cx.notify();
    }

    /// Fixes where one looks from, before anything is done by hand: a new tree must not move it meanwhile.
    fn steady(&mut self, key: &str, cx: &mut Context<Self>) {
        self.look_elsewhere(key, cx, |_, _| {});
    }

    fn take(&mut self, key: &str, part: &Value, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.menu = None;
        let was_free = self.drawings.get(key).is_some_and(|own| own.camera.is_none());
        self.steady(key, cx);
        let Some(own) = self.drawings.get_mut(key) else { return };
        let zoom = own.camera.unwrap_or_default().zoom;
        let at = own.ground(event.position);
        let in_corner = |shape: &Shape| {
            let (right, low) = (shape.area.x + shape.area.w, shape.area.y + shape.area.h);
            let near = CORNER / zoom;
            shape.sizes() && (at.0 - right).abs() < near && (at.1 - low).abs() < near
        };
        let sized = own.shapes.iter().rev().find(|shape| in_corner(shape));
        let hold = if let Some(shape) = sized {
            Hold::Shape { key: shape.key.clone(), sizes: true, by: (0., 0.) }
        } else if let Some(shape) = own.at(event.position, Shape::acts).filter(|shape| shape.moves()) {
            Hold::Shape { key: shape.key.clone(), sizes: false, by: (0., 0.) }
        } else if !text(part, "tool").is_empty() {
            Hold::Made { points: vec![at] }
        } else {
            Hold::Ground { last: event.position }
        };
        own.hold = Some((hold, event.position, false));
        // A mere click does not keep it from showing all there is.
        if was_free && !moves(part) {
            own.camera = None;
        }
        cx.notify();
    }

    fn go(&mut self, key: &str, part: &Value, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(own) = self.drawings.get_mut(key) else { return };
        let at = own.ground(event.position);
        let zoom = own.camera.map_or_else(
            || {
                let room = own.room.get().size;
                Camera::first(part, &own.shapes, (f32::from(room.width), f32::from(room.height)))
            },
            |camera| camera,
        );
        let zoom = zoom.zoom;
        let Some((hold, from, moved)) = &mut own.hold else {
            let over = own.at(event.position, Shape::acts).map(|shape| shape.key.clone());
            if over != own.over {
                own.over = over;
                cx.notify();
            }
            return;
        };
        let (dx, dy) = (f32::from(event.position.x - from.x), f32::from(event.position.y - from.y));
        *moved |= dx.hypot(dy) > SLIP;
        if !*moved {
            return;
        }
        match hold {
            Hold::Ground { last } => {
                let by = (f32::from(event.position.x - last.x), f32::from(event.position.y - last.y));
                *last = event.position;
                if moves(part) {
                    own.camera.iter_mut().for_each(|camera| camera.pan(by.0, by.1));
                }
            }
            Hold::Shape { by, .. } => *by = (dx / zoom, dy / zoom),
            Hold::Made { points } => points.push(at),
        }
        cx.notify();
    }

    fn let_go(&mut self, key: &str, part: &Value, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some(own) = self.drawings.get_mut(key) else { return };
        let Some((hold, _, moved)) = own.hold.take() else { return };
        cx.notify();
        let room = own.room.get().size;
        let first = || Camera::first(part, &own.shapes, (f32::from(room.width), f32::from(room.height)));
        let camera = own.camera.unwrap_or_else(first);
        let at = camera.ground(own.near(event.position));
        let place = json!({"x": drawing::round(at.0), "y": drawing::round(at.1)});
        if !moved {
            // Whatever is there and does something, or else the ground.
            let pressed = drawing::at(&own.shapes, at, camera.zoom, |shape| shape.acts() || !shape.of["id"].is_null());
            let action = pressed.map(|shape| (shape.of["do"].clone(), shape.of["id"].clone()));
            return match action {
                Some((action, id)) if !action.is_null() && action != false => self.act(&action, id, cx),
                Some((_, id)) if !id.is_null() => {
                    self.act(&part["do"], json!({"id": id, "x": place["x"], "y": place["y"]}), cx)
                }
                _ => match hold {
                    Hold::Made { points } if part["tool"] == "pen" => self.make(part, &points, camera.zoom, cx),
                    _ => self.act(&part["do"], place, cx),
                },
            };
        }
        match hold {
            Hold::Ground { .. } => {}
            Hold::Made { points } => self.make(part, &points, camera.zoom, cx),
            Hold::Shape { key, sizes, by } => {
                let Some(shape) = own.shapes.iter().find(|shape| shape.key == key) else { return };
                let area = held(shape.area, sizes, by);
                // In what it was moved by, as a line does not begin at its corner.
                let from = |key: &str| shape.of[key].as_f64().unwrap_or(0.) as f32;
                let mut told = json!({"id": shape.of["id"]});
                if sizes {
                    (told["x"], told["y"]) = (json!(from("x")), json!(from("y")));
                    (told["w"], told["h"]) = (json!(drawing::round(area.w)), json!(drawing::round(area.h)));
                } else {
                    told["x"] = json!(drawing::round(from("x") + by.0));
                    told["y"] = json!(drawing::round(from("y") + by.1));
                    let below =
                        drawing::at(&own.shapes, at, camera.zoom, |one| one.key != key && !one.of["id"].is_null());
                    told["on"] = below.map_or(Value::Null, |shape| shape.of["id"].clone());
                }
                let action = part[if sizes { "size" } else { "move" }].clone();
                if !action.is_null() {
                    own.dropped.insert(key, (area, Instant::now()));
                    // If the plugin does not want it there, it goes back by itself.
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(TRUSTED + Duration::from_millis(20)).await;
                        this.update(cx, |_, cx| cx.notify()).ok();
                    })
                    .detach();
                }
                self.act(&action, told, cx);
            }
        }
    }

    fn make(&mut self, part: &Value, points: &[drawing::Point], zoom: f32, cx: &mut Context<Self>) {
        if let Some(made) = drawing::made(text(part, "tool"), points, zoom) {
            self.act(&part["made"], made, cx);
        }
    }

    /// Another block among the shapes.
    fn held_block(
        &mut self,
        shape: &Shape,
        at: Area,
        zoom: f32,
        is_free: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let place = div().absolute().left(px(at.x)).top(px(at.y)).w(px(at.w)).h(px(at.h)).overflow_hidden();
        let place = place.bg(theme.canvas).glass(Glass::Card, 10. * zoom, theme);
        // From there one could not read it anyway, and it may be one of many.
        if zoom < 0.12 {
            return place.into_any_element();
        }
        let (wide, high) = ((at.w - 2.) / zoom, (at.h - 2.) / zoom);
        let title = some(&shape.of, "title").map(str::to_owned);
        let head = if title.is_some() || shape.moves() { TITLE } else { 0. };
        let inner = self.held(text(&shape.of, "block"), size(px(wide), px(high - head)), is_free, theme, window, cx);
        let content = div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(SANS)
            // By this it is taken along, as all below is used itself.
            .when(head > 0., |d| {
                let title = div().truncate().child(title.unwrap_or_default());
                let head = div().flex_none().h(px(head)).w_full().px(px(10.)).flex().items_center();
                d.child(head.text_size(ui::words(12.)).text_color(theme.muted).child(title))
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_scroll(|event, _, cx| {
                        // Closer and further is meant for the ground, wherever the pointer is.
                        if !event.modifiers.platform && !event.modifiers.control {
                            cx.stop_propagation();
                        }
                    })
                    .child(inner),
            );
        // Above what is in it, or that would cover the edge.
        let rim = div().absolute().inset_0().rounded(px(10. * zoom)).border_1().border_color(theme.hairline);
        let inner = crate::held::zoomed(size(px(wide), px(high)), zoom, content.into_any_element());
        place.p(px(1.)).child(inner).child(rim).into_any_element()
    }
}

fn corner(theme: &Theme) -> Div {
    let dot = div().absolute().right(px(-5.)).bottom(px(-5.)).size(px(9.)).rounded_full();
    dot.bg(theme.accent).border_1().border_color(gpui::white())
}

/// Dots or lines that move with the ground, never too close to each other.
fn grid(lines: bool, camera: Camera, theme: &Theme) -> impl IntoElement + use<> {
    let color = theme.text.opacity(if lines { 0.05 } else { 0.13 });
    let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let mut step = 24.;
        while step * camera.zoom < 14. {
            step *= 2.;
        }
        while step * camera.zoom > 48. {
            step /= 2.;
        }
        let step = step * camera.zoom;
        let (wide, high) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let first = |corner: f32| (-corner * camera.zoom).rem_euclid(step);
        let count = |from: f32, all: f32| ((all - from) / step).ceil().max(0.) as usize;
        let (left, top) = (first(camera.x), first(camera.y));
        let mut dot = |x: f32, y: f32, w: f32, h: f32| {
            let at = Bounds::new(bounds.origin + point(px(x), px(y)), size(px(w), px(h)));
            window.paint_quad(fill(at, color).corner_radii(px(if lines { 0. } else { 1. })));
        };
        for column in 0..count(left, wide) {
            let x = left + column as f32 * step;
            if lines {
                dot(x, 0., 1., high);
                continue;
            }
            for row in 0..count(top, high) {
                dot(x - 1., top + row as f32 * step - 1., 2., 2.);
            }
        }
        for row in (0..count(top, high)).filter(|_| lines) {
            dot(0., top + row as f32 * step, wide, 1.);
        }
    };
    canvas(|_, _, _| (), paint).absolute().size_full()
}

#[cfg(test)]
mod tests {
    use gpui::WindowAppearance;

    use super::*;

    #[test]
    fn check_judges_by_the_colours_we_paint() {
        for (dark, theme) in [(true, WindowAppearance::Dark), (false, WindowAppearance::Light)] {
            let theme = Theme::new(theme);
            for name in
                ["text", "line", "raised", "page", "white", "black", "accent", "good", "bad", "busy", "muted", "sky"]
            {
                let (ours, share) = drawing::ink(name, dark).unwrap();
                let painted = ink(name, &theme).unwrap();
                let color = u32::from(painted.opacity(1. / painted.a).to_rgb()) >> 8;
                let far = [16, 8, 0].map(|shift| (color >> shift & 255).abs_diff(ours >> shift & 255));
                assert!(
                    far.iter().all(|far| *far < 2) && (painted.a - share).abs() < 0.01,
                    "{name} {color:06x} {ours:06x}"
                );
            }
        }
    }
}
