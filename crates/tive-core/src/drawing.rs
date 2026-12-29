//! Free drawing: shapes of a plugin on ground of its own, which the app moves and zooms by
//! itself. What is where is worked out here; the apps only paint.

use serde_json::{Value, json};

/// How close and how far one can get.
const ZOOM: (f32, f32) = (0.05, 16.);
/// Around everything, when all of it is to be seen.
const EDGE: f32 = 16.;
/// A finger or a mouse is not exact: this many points beside a line still are on it.
const NEAR: f32 = 6.;

pub type Point = (f32, f32);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    fn of_points(points: &[Point]) -> Self {
        let edge = |pick: fn(&Point) -> f32, by: fn(f32, f32) -> f32, from: f32| points.iter().map(pick).fold(from, by);
        if points.is_empty() {
            return Self::default();
        }
        let (x, y) = (edge(|p| p.0, f32::min, f32::MAX), edge(|p| p.1, f32::min, f32::MAX));
        Self::new(x, y, edge(|p| p.0, f32::max, f32::MIN) - x, edge(|p| p.1, f32::max, f32::MIN) - y)
    }

    pub fn with(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let (right, low) = ((self.x + self.w).max(other.x + other.w), (self.y + self.h).max(other.y + other.h));
        Self::new(x, y, right - x, low - y)
    }

    pub fn grown(self, by: f32) -> Self {
        Self::new(self.x - by, self.y - by, self.w + 2. * by, self.h + 2. * by)
    }

    pub fn meets(&self, other: &Self) -> bool {
        self.x <= other.x + other.w
            && other.x <= self.x + self.w
            && self.y <= other.y + other.h
            && other.y <= self.y + self.h
    }

    pub fn has(&self, at: Point) -> bool {
        at.0 >= self.x && at.0 <= self.x + self.w && at.1 >= self.y && at.1 <= self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Rect,
    Circle,
    Line,
    Text,
    Picture,
    Icon,
    /// Another block, alive.
    Block,
}

/// One thing on the ground. How it looks is read from `of` by whoever paints it.
#[derive(Clone, Debug)]
pub struct Shape {
    pub kind: Kind,
    /// By which it stays the same one when it moves.
    pub key: String,
    pub area: Area,
    pub points: Vec<Point>,
    pub closed: bool,
    pub thick: f32,
    pub of: Value,
}

fn number(value: &Value) -> Option<f32> {
    value.as_f64().map(|number| number as f32).filter(|number| number.is_finite())
}

fn is_set(value: &Value) -> bool {
    !value.is_null() && *value != false
}

impl Shape {
    fn of(of: &Value, ix: usize) -> Option<Self> {
        let kind = match of["shape"].as_str()? {
            "rect" => Kind::Rect,
            "circle" => Kind::Circle,
            "line" => Kind::Line,
            "text" => Kind::Text,
            "picture" => Kind::Picture,
            "icon" => Kind::Icon,
            "block" => Kind::Block,
            _ => return None,
        };
        let get = |key: &str| number(&of[key]);
        let flat: Vec<f32> = of["points"].as_array().into_iter().flatten().filter_map(number).collect();
        let points: Vec<Point> = flat.chunks_exact(2).map(|pair| (pair[0], pair[1])).collect();
        let (x, y) = (get("x").unwrap_or(0.), get("y").unwrap_or(0.));
        // Points are from the corner that `x` and `y` name, so that a line can be moved like anything else.
        let points: Vec<_> = points.into_iter().map(|(px, py)| (px + x, py + y)).collect();
        let area = match kind {
            Kind::Line => Area::of_points(&points),
            Kind::Text => {
                // Nobody has measured it yet: about as wide as most letters are.
                let size = get("size").unwrap_or(14.);
                let text = of["text"].as_str().unwrap_or_default();
                let longest = text.lines().map(|line| line.chars().count()).max().unwrap_or(0) as f32;
                let wide = get("w").unwrap_or(longest * size * 0.56);
                let lines = text.lines().map(|line| (line.chars().count() as f32 * size * 0.56 / wide.max(1.)).ceil());
                let high = get("h").unwrap_or(lines.map(|lines| lines.max(1.)).sum::<f32>() * size * 1.35);
                Area::new(x, y, wide, high)
            }
            Kind::Icon => {
                let size = get("size").unwrap_or(20.);
                Area::new(x, y, size, size)
            }
            _ => Area::new(x, y, get("w").unwrap_or(100.).max(0.), get("h").unwrap_or(100.).max(0.)),
        };
        let key = match &of["id"] {
            Value::Null => format!("{ix}"),
            Value::String(id) => format!("#{id}"),
            id => format!("#{id}"),
        };
        let thick = get("thick").unwrap_or(if kind == Kind::Line { 2. } else { 1. }).clamp(0., 200.);
        Some(Self { kind, key, area, points, closed: of["closed"] == true, thick, of: of.clone() })
    }

    pub fn acts(&self) -> bool {
        is_set(&self.of["do"]) || self.moves() || self.menu().is_some()
    }

    pub fn moves(&self) -> bool {
        self.of["drag"] == true
    }

    pub fn sizes(&self) -> bool {
        self.of["resize"] == true && !matches!(self.kind, Kind::Line | Kind::Icon)
    }

    pub fn menu(&self) -> Option<&Vec<Value>> {
        self.of["menu"].as_array().filter(|menu| !menu.is_empty())
    }

    /// What it is called, for whoever cannot see it.
    pub fn name(&self) -> &str {
        ["name", "text", "title"].iter().find_map(|key| self.of[*key].as_str()).unwrap_or_default()
    }

    /// Whether it is there, give or take `near`.
    fn is_at(&self, at: Point, near: f32) -> bool {
        if !self.area.grown(near + self.thick / 2.).has(at) {
            return false;
        }
        match self.kind {
            Kind::Line => {
                let fills = self.closed && is_set(&self.of["fill"]) && surrounds(&self.points, at);
                let ends = self.closed.then(|| (*self.points.last().unwrap_or(&at), self.points[0]));
                let pieces = self.points.windows(2).map(|two| (two[0], two[1])).chain(ends);
                fills || pieces.into_iter().any(|(a, b)| from_piece(at, a, b) <= near + self.thick / 2.)
            }
            Kind::Circle => {
                let (rx, ry) = (self.area.w / 2. + near, self.area.h / 2. + near);
                let (dx, dy) = (at.0 - self.area.x - self.area.w / 2., at.1 - self.area.y - self.area.h / 2.);
                (dx / rx.max(0.1)).powi(2) + (dy / ry.max(0.1)).powi(2) <= 1.
            }
            _ => true,
        }
    }
}

/// How far a point is from a piece of a line.
fn from_piece(at: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let long = dx * dx + dy * dy;
    let share = if long == 0. { 0. } else { (((at.0 - a.0) * dx + (at.1 - a.1) * dy) / long).clamp(0., 1.) };
    (at.0 - a.0 - share * dx).hypot(at.1 - a.1 - share * dy)
}

fn surrounds(points: &[Point], at: Point) -> bool {
    let mut inside = false;
    let mut before = points.len().saturating_sub(1);
    for ix in 0..points.len() {
        let (a, b) = (points[ix], points[before]);
        if (a.1 > at.1) != (b.1 > at.1) && at.0 < (b.0 - a.0) * (at.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        before = ix;
    }
    inside
}

/// The shapes of a drawing, those at the end above the others.
pub fn shapes(part: &Value) -> Vec<Shape> {
    let items = part["items"].as_array().into_iter().flatten().enumerate();
    items.filter_map(|(ix, item)| Shape::of(item, ix)).collect()
}

/// All of it that there is to see.
pub fn whole(shapes: &[Shape]) -> Option<Area> {
    shapes.iter().map(|shape| shape.area.grown(shape.thick / 2.)).reduce(Area::with)
}

/// The topmost one at a place that fits. Exactly there goes before nearby.
pub fn at<'a>(shapes: &'a [Shape], at: Point, zoom: f32, fits: impl Fn(&Shape) -> bool) -> Option<&'a Shape> {
    let find = |near: f32| shapes.iter().rev().find(|shape| fits(shape) && shape.is_at(at, near));
    find(0.).or_else(|| find(NEAR / zoom))
}

/// Where one looks from: this place of the ground is in the corner, that much larger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self { x: 0., y: 0., zoom: 1. }
    }
}

impl Camera {
    /// All of an area, in the middle of the room. Never larger than `most`.
    pub fn fit(area: Area, room: (f32, f32), most: f32) -> Self {
        let (wide, high) = ((room.0 - 2. * EDGE).max(1.), (room.1 - 2. * EDGE).max(1.));
        let zoom = (wide / area.w.max(1.)).min(high / area.h.max(1.)).min(most).clamp(ZOOM.0, ZOOM.1);
        let x = area.x + area.w / 2. - room.0 / 2. / zoom;
        Self { x, y: area.y + area.h / 2. - room.1 / 2. / zoom, zoom }
    }

    /// What a drawing shows at first: what it says, or all there is.
    pub fn first(part: &Value, shapes: &[Shape], room: (f32, f32)) -> Self {
        let said: Vec<f32> = part["view"].as_array().into_iter().flatten().filter_map(number).collect();
        match said[..] {
            [x, y, w, h] => Self::fit(Area::new(x, y, w, h), room, ZOOM.1),
            // Small things do not become huge only because there is room.
            _ => whole(shapes).map_or_else(Self::default, |all| Self::fit(all, room, 1.)),
        }
    }

    pub fn ground(&self, at: Point) -> Point {
        (at.0 / self.zoom + self.x, at.1 / self.zoom + self.y)
    }

    pub fn screen(&self, at: Point) -> Point {
        ((at.0 - self.x) * self.zoom, (at.1 - self.y) * self.zoom)
    }

    pub fn area(&self, area: Area) -> Area {
        let (x, y) = self.screen((area.x, area.y));
        Area::new(x, y, area.w * self.zoom, area.h * self.zoom)
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.x -= dx / self.zoom;
        self.y -= dy / self.zoom;
    }

    /// Closer or further, while what is at this place of the screen stays there.
    pub fn zoom_at(&mut self, at: Point, by: f32) {
        let ground = self.ground(at);
        self.zoom = (self.zoom * by).clamp(ZOOM.0, ZOOM.1);
        (self.x, self.y) = (ground.0 - at.0 / self.zoom, ground.1 - at.1 / self.zoom);
    }
}

/// A line drawn by hand, without the points that nobody would miss.
pub fn simpler(points: &[Point], slack: f32) -> Vec<Point> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    let last = points.len() - 1;
    (keep[0], keep[last]) = (true, true);
    let mut parts = vec![(0, last)];
    while let Some((from, to)) = parts.pop() {
        let far = (from + 1..to).map(|ix| (ix, from_piece(points[ix], points[from], points[to])));
        let Some((ix, far)) = far.max_by(|a, b| a.1.total_cmp(&b.1)).filter(|(_, far)| *far > slack) else { continue };
        debug_assert!(far > slack);
        keep[ix] = true;
        parts.extend([(from, ix), (ix, to)]);
    }
    points.iter().zip(keep).filter(|(_, keep)| *keep).map(|(point, _)| *point).collect()
}

/// To the tenth of a point, as nobody sees more and it is sent to every device.
pub fn round(number: f32) -> f64 {
    (f64::from(number) * 10.).round() / 10.
}

pub fn flat(points: &[Point]) -> Value {
    points.iter().flat_map(|(x, y)| [json!(round(*x)), json!(round(*y))]).collect()
}

/// What someone made by dragging over empty ground, with the tool of the drawing.
pub fn made(tool: &str, points: &[Point], zoom: f32) -> Option<Value> {
    let (first, last) = (*points.first()?, *points.last()?);
    let area = Area::of_points(&[first, last]);
    // A tap that slipped is none.
    let is_small = (last.0 - first.0).hypot(last.1 - first.1) * zoom < 4.;
    Some(match tool {
        "pen" => json!({"tool": tool, "points": flat(&simpler(points, 0.7 / zoom))}),
        _ if is_small => return None,
        "line" => json!({"tool": tool, "points": flat(&[first, last])}),
        _ => json!({"tool": tool, "x": round(area.x), "y": round(area.y), "w": round(area.w), "h": round(area.h)}),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Vec<Shape> {
        shapes(&json!({"items": [
            {"shape": "rect", "id": "board", "x": 0, "y": 0, "w": 80, "h": 80, "do": "tap"},
            {"shape": "circle", "id": 7, "x": 10, "y": 10, "w": 20, "h": 20, "drag": true},
            {"shape": "line", "x": 100, "y": 0, "points": [0, 0, 50, 50, 50]},
            {"shape": "nonsense"}, 5]}))
    }

    #[test]
    fn what_is_on_top_is_hit_first() {
        let shapes = some();
        assert_eq!(shapes.iter().map(|shape| &*shape.key).collect::<Vec<_>>(), ["#board", "#7", "2"]);
        let hit = |x: f32, y: f32| at(&shapes, (x, y), 1., |_| true).map(|shape| shape.key.clone());
        assert_eq!(hit(20., 20.).as_deref(), Some("#7"));
        // The corner of a circle is not in it, and what is exactly there goes first.
        assert_eq!(hit(11., 11.).as_deref(), Some("#board"));
        assert_eq!((hit(127., 24.).as_deref(), hit(140., 10.)), (Some("2"), None));
        assert_eq!(at(&shapes, (20., 20.), 1., |shape| !shape.moves()).unwrap().key, "#board");
        assert_eq!(whole(&shapes), Some(Area::new(-0.5, -1., 151.5, 81.5)));
    }

    #[test]
    fn what_one_points_at_stays_there() {
        let mut camera = Camera::fit(Area::new(0., 0., 100., 50.), (232., 232.), 16.);
        assert_eq!((camera.zoom, camera.screen((50., 25.))), (2., (116., 116.)));
        let before = camera.ground((30., 200.));
        camera.zoom_at((30., 200.), 1.7);
        let after = camera.ground((30., 200.));
        assert!((before.0 - after.0).abs() < 0.001 && (before.1 - after.1).abs() < 0.001);
        camera.zoom_at((0., 0.), 1000.);
        assert_eq!(camera.zoom, 16.);
        assert_eq!(Camera::first(&json!({}), &[], (10., 10.)), Camera::default());
    }

    #[test]
    fn a_line_by_hand_keeps_its_corners() {
        let hand: Vec<_> =
            (0..50).map(|x| (x as f32, 0.1 * (x % 2) as f32)).chain((0..50).map(|y| (50., y as f32))).collect();
        assert_eq!(simpler(&hand, 0.7).len(), 3);
        assert_eq!(
            made("rect", &[(5., 9.), (1., 1.04)], 1.).unwrap(),
            json!({"tool": "rect", "x": 1.0, "y": 1.0, "w": 4.0, "h": 8.0})
        );
        assert!(made("rect", &[(5., 9.), (5., 10.)], 1.).is_none() && made("pen", &[(1., 1.)], 1.).is_some());
    }
}
