//! Everything with a place of its own on the page is a block: a chat, a tool, a
//! view of a plugin. This knows where each is in a frame, how it gets there, and
//! what a hand does to it. What is in one is drawn by whoever it belongs to.

use std::collections::HashMap;

use gpui::{App, Window};
use tive_core::layout::{Edge, Layout, Placed, Rect, Side, Spot};

use crate::motion::Glide;
use crate::panel::Tool;

/// How tall the head of a stack is, with its tabs.
pub const HEAD: f32 = crate::workspace::TITLE;

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// By its column.
    Chat(u64),
    Tool(Tool),
    /// Of a plugin.
    View(String),
}

const TOOLS: [(Tool, &str); 5] = [
    (Tool::Changes, "changes"),
    (Tool::Files, "files"),
    (Tool::Browser, "browser"),
    (Tool::Terminal, "terminal"),
    (Tool::Plugins, "plugins"),
];

impl Block {
    pub fn parse(id: &str) -> Option<Self> {
        if let Some(column) = id.strip_prefix("chat:") {
            return column.parse().ok().map(Self::Chat);
        }
        if let Some(view) = id.strip_prefix("view:") {
            return Some(Self::View(view.to_owned()));
        }
        TOOLS.iter().find(|(_, name)| *name == id).map(|(tool, _)| Self::Tool(*tool))
    }

    pub fn id(&self) -> String {
        match self {
            Self::Chat(column) => format!("chat:{column}"),
            Self::View(view) => format!("view:{view}"),
            Self::Tool(tool) => TOOLS.iter().find(|(one, _)| one == tool).map_or("", |(_, name)| name).to_owned(),
        }
    }
}

/// Bounds that glide to wherever they should be.
struct Slid([Glide; 4]);

impl Slid {
    fn from(at: Rect) -> Self {
        Self([at.x, at.y, at.w, at.h].map(Glide::of_points))
    }

    fn snap(&mut self, to: Rect) {
        for (glide, to) in self.0.iter_mut().zip([to.x, to.y, to.w, to.h]) {
            glide.snap(to);
        }
    }

    fn to(&mut self, to: Rect, window: &Window, cx: &App) -> Rect {
        let [x, y, w, h] = &mut self.0;
        Rect::new(x.to(to.x, window, cx), y.to(to.y, window, cx), w.to(to.w, window, cx), h.to(to.h, window, cx))
    }

    fn is_there(&self) -> bool {
        self.0.iter().all(Glide::is_there)
    }
}

/// A stack in one frame.
#[derive(Clone, Debug)]
pub struct Drawn {
    /// Its `bounds` are where it will be, for which its content is laid out.
    pub stack: Placed,
    /// Where it is on the way there: what is outside of it is cut off.
    pub now: Rect,
    pub rests: bool,
    /// Something floats above it, so views of the system have to make way.
    pub covered: bool,
}

/// What a hand does to a floating layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moving {
    pub layer: u64,
    /// By its corner rather than its head.
    pub sizes: bool,
    /// From where it was taken to its corner, or how large it is beyond that.
    pub off: (f32, f32),
}

#[derive(Default)]
pub struct Blocks {
    pub layout: Layout,
    room: Rect,
    slid: HashMap<String, Slid>,
    pub edges: Vec<Edge>,
    /// The edge that is being dragged.
    pub dragging: Option<Edge>,
    pub moving: Option<Moving>,
    /// Where the block that is held would go, and the room it would get there.
    pub target: Option<(Spot, Rect)>,
}

/// Where something new comes from: the side of the window it is at, as if it had
/// always been behind it.
fn entrance(to: Rect, room: Rect, floats: bool) -> Rect {
    let near = |one: f32, other: f32| (one - other).abs() < 2.;
    if floats {
        return Rect { y: to.y + 12., ..to };
    }
    match () {
        () if near(to.x + to.w, room.x + room.w) && !near(to.x, room.x) => Rect { x: to.x + to.w, w: 0., ..to },
        () if near(to.y + to.h, room.y + room.h) && !near(to.y, room.y) => Rect { y: to.y + to.h, h: 0., ..to },
        () if near(to.x, room.x) && !near(to.x + to.w, room.x + room.w) => Rect { w: 0., ..to },
        () if near(to.y, room.y) && !near(to.y + to.h, room.y + room.h) => Rect { h: 0., ..to },
        () => Rect { x: to.x + to.w / 2., w: 0., ..to },
    }
}

/// Which stacks something of another layer lies on.
fn covered(placed: &[Placed]) -> Vec<bool> {
    let lies_on = |ix: usize, above: &Placed| above.layer != placed[ix].layer && above.bounds.meets(&placed[ix].bounds);
    (0..placed.len()).map(|ix| placed[ix + 1..].iter().any(|above| lies_on(ix, above))).collect()
}

impl Blocks {
    /// Whether it is on the page and in front of its stack.
    pub fn shows(&self, block: &Block) -> bool {
        let id = block.id();
        self.layout.places(self.room).0.iter().any(|stack| stack.shown() == id)
    }

    /// Where everything is in this frame, from the back to the front.
    pub fn arrange(&mut self, room: Rect, window: &Window, cx: &App) -> Vec<Drawn> {
        // What a hand moves, or the window itself, is followed at once.
        let by_hand =
            std::mem::replace(&mut self.room, room) != room || self.dragging.is_some() || self.moving.is_some();
        let (placed, edges) = self.layout.places(room);
        self.edges = edges;
        let is_first = self.slid.is_empty();
        let all = self.layout.blocks();
        self.slid.retain(|id, _| all.contains(id));
        let covered = covered(&placed);
        let drawn = placed.into_iter().zip(covered).map(|(stack, covered)| {
            let to = stack.bounds;
            let mut now = to;
            for (ix, block) in stack.blocks.iter().enumerate() {
                let from = || Slid::from(if is_first { to } else { entrance(to, room, stack.layer.is_some()) });
                let slid = self.slid.entry(block.clone()).or_insert_with(from);
                if by_hand {
                    slid.snap(to);
                }
                if ix == stack.chosen {
                    now = slid.to(to, window, cx);
                }
            }
            // The others of a stack are wherever the one in front is.
            for block in stack.blocks.iter().enumerate().filter(|(ix, _)| *ix != stack.chosen).map(|(_, block)| block) {
                if let Some(slid) = self.slid.get_mut(block) {
                    slid.snap(now);
                }
            }
            let rests = self.slid.get(stack.shown()).is_none_or(Slid::is_there);
            Drawn { stack, now, rests, covered }
        });
        drawn.collect()
    }

    /// Something is held over the page, at a point of it.
    pub fn hold(&mut self, block: &str, x: f32, y: f32) -> bool {
        let target = self.layout.target(block, x, y, self.room, HEAD);
        let has_changed = target != self.target;
        self.target = target;
        has_changed
    }

    /// It is let go. Says whether anything came of it.
    pub fn release(&mut self, block: &str) -> bool {
        self.target.take().is_some_and(|(spot, _)| self.layout.place(block, &spot))
    }

    pub fn take_layer(&mut self, layer: u64, sizes: bool, x: f32, y: f32) {
        self.layout.raise(layer);
        let Some(one) = self.layout.layers().iter().find(|one| one.id == layer) else { return };
        let bounds = tive_core::layout::in_room(one.bounds, self.room);
        let off = match sizes {
            true => (bounds.x + bounds.w - x, bounds.y + bounds.h - y),
            false => (x - bounds.x, y - bounds.y),
        };
        self.moving = Some(Moving { layer, sizes, off });
    }

    /// The hand that has an edge or a layer is at this point now.
    pub fn follow(&mut self, x: f32, y: f32) {
        if let Some(edge) = self.dragging.clone() {
            let to = if edge.across { x - edge.whole.x } else { y - edge.whole.y };
            self.layout.drag(&edge, to);
        }
        let Some(Moving { layer, sizes, off }) = self.moving else { return };
        let Some(one) = self.layout.layers().iter().find(|one| one.id == layer) else { return };
        let room = self.room;
        let bounds = match sizes {
            true => {
                let (left, top) = (one.bounds.x, one.bounds.y);
                let w = ((x + off.0 - room.x) / room.w - left).min(1. - left);
                let h = ((y + off.1 - room.y) / room.h - top).min(1. - top);
                Rect { w, h, ..one.bounds }
            }
            false => Rect { x: (x - off.0 - room.x) / room.w, y: (y - off.1 - room.y) / room.h, ..one.bounds },
        };
        self.layout.set_bounds(layer, bounds);
    }

    /// Shows a tool: where it is, else with the other tools, else beside the chat.
    pub fn show_tool(&mut self, tool: Tool, chat: u64, share: f32) {
        let id = Block::Tool(tool).id();
        self.layout.zoomed = self.layout.zoomed.take().filter(|zoomed| *zoomed == id);
        if self.layout.has(&id) {
            return self.layout.choose(&id);
        }
        let is_tool = |id: &String| !matches!(Block::parse(id), Some(Block::Chat(_)) | None);
        let spot = match self.layout.blocks().into_iter().find(is_tool) {
            Some(other) => Spot::With(other),
            None => Spot::Beside(Block::Chat(chat).id(), Side::Right),
        };
        let is_beside = matches!(spot, Spot::Beside(..));
        if self.layout.place(&id, &spot) && is_beside {
            self.layout.give(&id, share);
        }
    }

    /// As it is kept: only one chat, whichever that will be.
    pub fn kept(&self, chat: u64) -> Layout {
        let mut kept = self.layout.clone();
        for block in kept.blocks() {
            if matches!(Block::parse(&block), Some(Block::Chat(column)) if column != chat) {
                kept.remove(&block);
            }
        }
        kept.replace(&Block::Chat(chat).id(), "chat:0");
        kept
    }

    /// From what was kept, or with nothing but the chat.
    pub fn restore(&mut self, kept: Option<Layout>, chat: u64) {
        let known = |id: &str| matches!(Block::parse(id), Some(Block::Chat(0) | Block::Tool(_)));
        let mut layout = kept.unwrap_or_default().mended(known);
        let id = Block::Chat(chat).id();
        layout.replace("chat:0", &id);
        if !layout.has(&id) {
            layout.place(&id, &Spot::Edge(Side::Left));
        }
        *self = Self { layout, ..Self::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks() -> Blocks {
        let mut blocks = Blocks { room: Rect::new(0., 0., 1400., 900.), ..Blocks::default() };
        blocks.restore(None, 3);
        blocks.room = Rect::new(0., 0., 1400., 900.);
        blocks
    }

    #[test]
    fn names_lead_back_to_blocks() {
        for block in [Block::Chat(7), Block::Tool(Tool::Terminal), Block::View("v-1".into())] {
            assert_eq!(Block::parse(&block.id()), Some(block));
        }
        assert_eq!(Block::parse("chat:x"), None);
    }

    #[test]
    fn tools_come_beside_the_chat_and_then_together() {
        let mut blocks = blocks();
        blocks.show_tool(Tool::Files, 3, 0.4);
        blocks.show_tool(Tool::Browser, 3, 0.4);
        assert!(blocks.shows(&Block::Tool(Tool::Browser)) && !blocks.shows(&Block::Tool(Tool::Files)));
        let placed = blocks.layout.places(blocks.room).0;
        assert_eq!(placed.len(), 2);
        assert!((placed[1].bounds.w / 1400. - 0.4).abs() < 0.01);
        blocks.show_tool(Tool::Files, 3, 0.4);
        assert!(blocks.shows(&Block::Tool(Tool::Files)));
    }

    #[test]
    fn a_layer_follows_the_hand_and_covers_what_is_below() {
        let mut blocks = blocks();
        blocks.layout.place("files", &Spot::Float(Rect::new(0.2, 0.2, 0.3, 0.3)));
        let layer = blocks.layout.layer_of("files").unwrap();
        blocks.take_layer(layer, false, 300., 200.);
        blocks.follow(440., 290.);
        blocks.moving = None;
        let bounds = blocks.layout.layers()[0].bounds;
        assert!((bounds.x - 0.3).abs() < 0.001 && (bounds.y - 0.3).abs() < 0.001, "{bounds:?}");
        blocks.take_layer(layer, true, 840., 540.);
        blocks.follow(980., 630.);
        let bounds = blocks.layout.layers()[0].bounds;
        assert!((bounds.w - 0.4).abs() < 0.001 && (bounds.h - 0.4).abs() < 0.001, "{bounds:?}");
        assert_eq!(covered(&blocks.layout.places(blocks.room).0), [true, false]);
    }

    #[test]
    fn what_is_kept_has_one_chat_and_no_views() {
        let mut blocks = blocks();
        blocks.show_tool(Tool::Files, 3, 0.4);
        blocks.layout.place("chat:9", &Spot::Edge(Side::Right));
        blocks.layout.place("view:a", &Spot::With("files".into()));
        let kept = blocks.kept(3);
        blocks.restore(Some(kept), 5);
        assert_eq!(blocks.layout.blocks(), ["chat:5", "files"]);
    }

    #[test]
    fn what_is_new_comes_from_the_side_it_is_at() {
        let room = Rect::new(0., 0., 1000., 800.);
        let right = Rect::new(600., 0., 400., 800.);
        assert_eq!(entrance(right, room, false), Rect::new(1000., 0., 0., 800.));
        let bottom = Rect::new(0., 500., 1000., 300.);
        assert_eq!(entrance(bottom, room, false), Rect::new(0., 800., 1000., 0.));
    }
}
