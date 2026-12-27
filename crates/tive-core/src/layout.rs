//! Where blocks are on a screen. A block is anything with a place of its own:
//! a chat, the list of them, files, a terminal, a view of a plugin. Those side
//! by side make a tree of splits, whose ends are stacks of one or more behind
//! tabs. Above it float layers, each with such a tree of its own. Nothing here
//! knows what a block shows or how it is drawn.

use serde::{Deserialize, Serialize};

/// What two blocks have between them.
pub const GAP: f32 = 1.;
/// No block gets narrower or lower than this by dragging an edge.
pub const LEAST: f32 = 260.;
const LOWEST: f32 = 110.;
/// So close to the edge of the window, a block goes beside all others.
const RIM: f32 = 18.;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn meets(&self, other: &Self) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }

    /// The part of it at one side.
    fn part(&self, side: Side, share: f32) -> Self {
        let Self { x, y, w, h } = *self;
        match side {
            Side::Left => Self::new(x, y, w * share, h),
            Side::Right => Self::new(x + w * (1. - share), y, w * share, h),
            Side::Top => Self::new(x, y, w, h * share),
            Side::Bottom => Self::new(x, y + h * (1. - share), w, h * share),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    fn is_across(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    fn is_first(self) -> bool {
        matches!(self, Self::Left | Self::Top)
    }
}

/// Where a block goes.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Spot {
    /// Next to another.
    Beside(String, Side),
    /// Behind a tab of the same stack.
    With(String),
    /// Along a whole side of the window.
    Edge(Side),
    /// Above the others, in fractions of the window.
    Float(Rect),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Node {
    Stack { blocks: Vec<String>, chosen: usize },
    Split { across: bool, ratio: f32, first: Box<Node>, second: Box<Node> },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Layer {
    pub id: u64,
    /// In fractions of the window, so that it fits any.
    pub bounds: Rect,
    pub node: Node,
    #[serde(default)]
    pub small: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Layout {
    tiled: Option<Node>,
    /// The last one is on top.
    layers: Vec<Layer>,
    /// It has all of the window for now.
    pub zoomed: Option<String>,
    made: u64,
}

/// A stack, and where it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub bounds: Rect,
    pub blocks: Vec<String>,
    pub chosen: usize,
    /// None for those side by side below.
    pub layer: Option<u64>,
}

impl Placed {
    pub fn shown(&self) -> &str {
        self.blocks.get(self.chosen).map_or("", String::as_str)
    }
}

/// Between two parts of a split, to be dragged.
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub layer: Option<u64>,
    /// From the top of the tree: false for the first part, true for the second.
    pub path: Vec<bool>,
    /// Whether the parts are side by side.
    pub across: bool,
    /// The whole split.
    pub whole: Rect,
    /// How far into it the edge is.
    pub at: f32,
}

impl Node {
    fn one(block: &str) -> Self {
        Self::Stack { blocks: vec![block.to_owned()], chosen: 0 }
    }

    fn beside(self, block: &str, side: Side, share: f32) -> Self {
        let (new, old) = (Box::new(Self::one(block)), Box::new(self));
        let (ratio, first, second) = if side.is_first() { (share, new, old) } else { (1. - share, old, new) };
        Self::Split { across: side.is_across(), ratio, first, second }
    }

    fn stack_of(&mut self, block: &str) -> Option<&mut Self> {
        let is_here = matches!(self, Self::Stack { blocks, .. } if blocks.iter().any(|one| one == block));
        if is_here {
            return Some(self);
        }
        let Self::Split { first, second, .. } = self else { return None };
        first.stack_of(block).or_else(|| second.stack_of(block))
    }

    /// Gives the stack of a block so much of the split it is in.
    fn give(&mut self, block: &str, part: f32) -> bool {
        let Self::Split { ratio, first, second, .. } = self else { return false };
        let is_it = |node: &Self| matches!(node, Self::Stack { blocks, .. } if blocks.iter().any(|one| one == block));
        if is_it(first) {
            *ratio = part;
        } else if is_it(second) {
            *ratio = 1. - part;
        } else {
            return first.give(block, part) || second.give(block, part);
        }
        true
    }

    fn blocks(&self, into: &mut Vec<String>) {
        match self {
            Self::Stack { blocks, .. } => into.extend(blocks.iter().cloned()),
            Self::Split { first, second, .. } => {
                first.blocks(into);
                second.blocks(into);
            }
        }
    }

    /// Without a block. What was beside it takes its room.
    fn without(self, block: &str) -> Option<Self> {
        match self {
            Self::Stack { mut blocks, mut chosen } => {
                if let Some(at) = blocks.iter().position(|one| one == block) {
                    blocks.remove(at);
                    chosen = if at < chosen { chosen - 1 } else { chosen.min(blocks.len().saturating_sub(1)) };
                }
                (!blocks.is_empty()).then_some(Self::Stack { blocks, chosen })
            }
            Self::Split { across, ratio, first, second } => match (first.without(block), second.without(block)) {
                (Some(first), Some(second)) => {
                    Some(Self::Split { across, ratio, first: Box::new(first), second: Box::new(second) })
                }
                (first, second) => first.or(second),
            },
        }
    }

    fn rename(&mut self, from: &str, to: &str) {
        match self {
            Self::Stack { blocks, .. } => {
                blocks.iter_mut().filter(|block| *block == from).for_each(|block| to.clone_into(block));
            }
            Self::Split { first, second, .. } => {
                first.rename(from, to);
                second.rename(from, to);
            }
        }
    }

    fn at(&mut self, path: &[bool]) -> Option<&mut Self> {
        let Some((is_second, rest)) = path.split_first() else { return Some(self) };
        let Self::Split { first, second, .. } = self else { return None };
        if *is_second { second.at(rest) } else { first.at(rest) }
    }

    fn walk(
        &self,
        room: Rect,
        layer: Option<u64>,
        path: &mut Vec<bool>,
        placed: &mut Vec<Placed>,
        edges: &mut Vec<Edge>,
    ) {
        match self {
            Self::Stack { blocks, chosen } => {
                placed.push(Placed { bounds: room, blocks: blocks.clone(), chosen: *chosen, layer });
            }
            Self::Split { across, ratio, first, second } => {
                let whole = if *across { room.w } else { room.h };
                let at = share(*ratio, whole, *across);
                edges.push(Edge { layer, path: path.clone(), across: *across, whole: room, at });
                let rest = (whole - at - GAP).max(0.);
                let (one, other) = match across {
                    true => (Rect { w: at, ..room }, Rect { x: room.x + at + GAP, w: rest, ..room }),
                    false => (Rect { h: at, ..room }, Rect { y: room.y + at + GAP, h: rest, ..room }),
                };
                for (part, room, is_second) in [(first, one, false), (second, other, true)] {
                    path.push(is_second);
                    part.walk(room, layer, path, placed, edges);
                    path.pop();
                }
            }
        }
    }
}

/// How much of the room the first part gets, while both keep the least.
fn share(ratio: f32, whole: f32, across: bool) -> f32 {
    let least = if across { LEAST } else { LOWEST }.min((whole - GAP).max(0.) / 2.);
    ((whole - GAP).max(0.) * ratio).clamp(least, (whole - GAP - least).max(least))
}

impl Layout {
    pub fn is_empty(&self) -> bool {
        self.tiled.is_none() && self.layers.is_empty()
    }

    /// All blocks, those side by side first.
    pub fn blocks(&self) -> Vec<String> {
        let mut all = Vec::new();
        self.tiled.iter().chain(self.layers.iter().map(|layer| &layer.node)).for_each(|node| node.blocks(&mut all));
        all
    }

    pub fn has(&self, block: &str) -> bool {
        self.blocks().iter().any(|one| one == block)
    }

    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    pub fn layer_of(&self, block: &str) -> Option<u64> {
        let holds = |layer: &&Layer| {
            let mut all = Vec::new();
            layer.node.blocks(&mut all);
            all.iter().any(|one| one == block)
        };
        self.layers.iter().find(holds).map(|layer| layer.id)
    }

    fn nodes(&mut self) -> impl Iterator<Item = &mut Node> {
        self.tiled.iter_mut().chain(self.layers.iter_mut().map(|layer| &mut layer.node))
    }

    /// Puts a block somewhere, from wherever it was. Says whether it could.
    pub fn place(&mut self, block: &str, spot: &Spot) -> bool {
        let anchor = match spot {
            Spot::Beside(anchor, _) | Spot::With(anchor) => Some(anchor),
            Spot::Edge(_) | Spot::Float(_) => None,
        };
        if anchor.is_some_and(|anchor| !self.has(anchor)) {
            return false;
        }
        // Beside itself is where it is, unless others are in its stack.
        if anchor.is_some_and(|anchor| anchor == block) {
            let Spot::Beside(_, side) = spot else { return true };
            let stack = self.nodes().find_map(|node| node.stack_of(block));
            let Some(Node::Stack { blocks, .. }) = stack else { return false };
            let Some(other) = blocks.iter().find(|one| *one != block).cloned() else { return true };
            return self.place(block, &Spot::Beside(other, *side));
        }
        self.remove(block);
        match spot {
            Spot::Beside(anchor, side) => {
                let Some(stack) = self.nodes().find_map(|node| node.stack_of(anchor)) else { return false };
                let old = std::mem::replace(stack, Node::one(block));
                *stack = old.beside(block, *side, 0.5);
            }
            Spot::With(anchor) => {
                let Some(Node::Stack { blocks, chosen }) = self.nodes().find_map(|node| node.stack_of(anchor)) else {
                    return false;
                };
                let at = blocks.iter().position(|one| one == anchor).map_or(blocks.len(), |at| at + 1);
                blocks.insert(at, block.to_owned());
                *chosen = at;
            }
            Spot::Edge(side) => {
                self.tiled = Some(match self.tiled.take() {
                    Some(all) => all.beside(block, *side, 0.32),
                    None => Node::one(block),
                });
            }
            Spot::Float(bounds) => {
                self.made += 1;
                self.layers.push(Layer {
                    id: self.made,
                    bounds: within(*bounds),
                    node: Node::one(block),
                    small: false,
                });
            }
        }
        true
    }

    pub fn remove(&mut self, block: &str) {
        self.tiled = self.tiled.take().and_then(|node| node.without(block));
        let layers = std::mem::take(&mut self.layers).into_iter();
        self.layers =
            layers.filter_map(|layer| Some(Layer { node: layer.node.clone().without(block)?, ..layer })).collect();
        self.zoomed.take_if(|zoomed| zoomed == block);
    }

    /// Another block in the place of one, such as the next chat.
    pub fn replace(&mut self, block: &str, by: &str) {
        if self.has(by) || !self.has(block) {
            return;
        }
        self.nodes().for_each(|node| node.rename(block, by));
        self.zoomed.iter_mut().filter(|zoomed| *zoomed == block).for_each(|zoomed| by.clone_into(zoomed));
    }

    /// Brings a block to the front of its stack, and its layer above others.
    pub fn choose(&mut self, block: &str) {
        for node in self.nodes() {
            if let Some(Node::Stack { blocks, chosen }) = node.stack_of(block) {
                *chosen = blocks.iter().position(|one| one == block).unwrap_or(0);
            }
        }
        if let Some(layer) = self.layer_of(block) {
            self.raise(layer);
        }
    }

    pub fn raise(&mut self, layer: u64) {
        if let Some(at) = self.layers.iter().position(|one| one.id == layer) {
            let mut layer = self.layers.remove(at);
            layer.small = false;
            self.layers.push(layer);
        }
    }

    pub fn set_small(&mut self, layer: u64, small: bool) {
        self.layers.iter_mut().filter(|one| one.id == layer).for_each(|one| one.small = small);
    }

    pub fn set_bounds(&mut self, layer: u64, bounds: Rect) {
        self.layers.iter_mut().filter(|one| one.id == layer).for_each(|one| one.bounds = within(bounds));
    }

    pub fn toggle_zoom(&mut self, block: &str) {
        self.zoomed = if self.zoomed.as_deref() == Some(block) { None } else { Some(block.to_owned()) };
    }

    /// How much of what it shares with the block beside it one gets, from 0 to 1.
    pub fn give(&mut self, block: &str, part: f32) {
        let part = part.clamp(0.02, 0.98);
        let _ = self.nodes().any(|node| node.give(block, part));
    }

    /// Moves an edge to so far into its split.
    pub fn drag(&mut self, edge: &Edge, to: f32) {
        let tree = match edge.layer {
            None => self.tiled.as_mut(),
            Some(id) => self.layers.iter_mut().find(|layer| layer.id == id).map(|layer| &mut layer.node),
        };
        let whole = if edge.across { edge.whole.w } else { edge.whole.h } - GAP;
        if let Some(Node::Split { ratio, .. }) = tree.and_then(|tree| tree.at(&edge.path))
            && whole > 0.
        {
            *ratio = share(to / whole, whole + GAP, edge.across) / whole;
        }
    }

    /// Everything that shows, from the back to the front, and what can be dragged.
    pub fn places(&self, room: Rect) -> (Vec<Placed>, Vec<Edge>) {
        let (mut placed, mut edges) = (Vec::new(), Vec::new());
        if let Some(block) = &self.zoomed {
            let alone = Placed { bounds: room, blocks: vec![block.clone()], chosen: 0, layer: None };
            return (vec![alone], edges);
        }
        if let Some(node) = &self.tiled {
            node.walk(room, None, &mut Vec::new(), &mut placed, &mut edges);
        }
        for layer in self.layers.iter().filter(|layer| !layer.small) {
            let bounds = in_room(layer.bounds, room);
            layer.node.walk(bounds, Some(layer.id), &mut Vec::new(), &mut placed, &mut edges);
        }
        (placed, edges)
    }

    /// Where a block that is held at a point would go, and the room it would get.
    /// `tabs` is how tall the head of a stack is.
    pub fn target(&self, held: &str, x: f32, y: f32, room: Rect, tabs: f32) -> Option<(Spot, Rect)> {
        if !room.has(x, y) {
            return None;
        }
        let rims = [
            (x - room.x, Side::Left),
            (room.x + room.w - x, Side::Right),
            (y - room.y, Side::Top),
            (room.y + room.h - y, Side::Bottom),
        ];
        let others = self.blocks().iter().any(|block| block != held);
        if let Some((_, side)) = rims.into_iter().find(|(far, _)| *far < RIM && others) {
            return Some((Spot::Edge(side), room.part(side, 0.32)));
        }
        let (placed, _) = self.places(room);
        let stack = placed.into_iter().rev().find(|stack| stack.bounds.has(x, y))?;
        let anchor = stack.blocks.iter().find(|block| *block != held);
        // Over itself alone, there is nowhere to go.
        let anchor = anchor
            .filter(|_| stack.shown() == held)
            .or(Some(&stack.blocks[stack.chosen]))
            .filter(|one| *one != held)?;
        let Rect { x: left, y: top, w, h } = stack.bounds;
        if y - top < tabs {
            return Some((Spot::With(anchor.clone()), stack.bounds));
        }
        let sides = [
            ((x - left) / w, Side::Left),
            ((left + w - x) / w, Side::Right),
            ((y - top) / h, Side::Top),
            ((top + h - y) / h, Side::Bottom),
        ];
        let (far, side) = sides.into_iter().min_by(|(one, _), (other, _)| one.total_cmp(other))?;
        match far < 0.28 {
            true => Some((Spot::Beside(anchor.clone(), side), stack.bounds.part(side, 0.5))),
            false => Some((Spot::With(anchor.clone()), stack.bounds)),
        }
    }

    /// Without blocks that are no more, and with numbers that make sense: it may
    /// come from a file, or from an agent.
    pub fn mended(mut self, exists: impl Fn(&str) -> bool) -> Self {
        let mut seen = std::collections::HashSet::new();
        let twice = self.blocks().into_iter().any(|block| !seen.insert(block));
        if twice {
            return Self::default();
        }
        for block in self.blocks().iter().filter(|block| !exists(block)) {
            self.remove(block);
        }
        fn mend(node: &mut Node) {
            match node {
                Node::Stack { blocks, chosen } => *chosen = (*chosen).min(blocks.len().saturating_sub(1)),
                Node::Split { ratio, first, second, .. } => {
                    *ratio = if ratio.is_finite() { ratio.clamp(0.02, 0.98) } else { 0.5 };
                    mend(first);
                    mend(second);
                }
            }
        }
        self.nodes().for_each(mend);
        self.layers.iter_mut().for_each(|layer| layer.bounds = within(layer.bounds));
        self.made = self.layers.iter().map(|layer| layer.id).fold(self.made, u64::max);
        self.zoomed = self.zoomed.take().filter(|block| self.has(block));
        self
    }
}

/// Inside the window, and not too small to be seen.
fn within(bounds: Rect) -> Rect {
    let sane = |value: f32, or: f32| if value.is_finite() { value } else { or };
    let (w, h) = (sane(bounds.w, 0.5).clamp(0.1, 1.), sane(bounds.h, 0.5).clamp(0.1, 1.));
    Rect { x: sane(bounds.x, 0.25).clamp(0., 1. - w), y: sane(bounds.y, 0.25).clamp(0., 1. - h), w, h }
}

pub fn in_room(bounds: Rect, room: Rect) -> Rect {
    Rect::new(room.x + bounds.x * room.w, room.y + bounds.y * room.h, bounds.w * room.w, bounds.h * room.h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Rect = Rect { x: 0., y: 0., w: 1201., h: 801. };

    fn of(spots: &[(&str, Spot)]) -> Layout {
        let mut layout = Layout::default();
        for (block, spot) in spots {
            assert!(layout.place(block, spot), "{block}");
        }
        layout
    }

    fn beside(anchor: &str, side: Side) -> Spot {
        Spot::Beside(anchor.into(), side)
    }

    fn usual() -> Layout {
        of(&[
            ("chat", Spot::Edge(Side::Left)),
            ("list", Spot::Edge(Side::Left)),
            ("files", beside("chat", Side::Right)),
            ("board", Spot::With("files".into())),
            ("terminal", beside("chat", Side::Bottom)),
        ])
    }

    fn at<'a>(placed: &'a [Placed], block: &str) -> &'a Placed {
        placed.iter().find(|stack| stack.blocks.iter().any(|one| one == block)).unwrap()
    }

    #[test]
    fn those_side_by_side_fill_the_window_and_never_overlap() {
        let (placed, edges) = usual().places(ROOM);
        assert_eq!((placed.len(), edges.len()), (4, 3));
        for (ix, one) in placed.iter().enumerate() {
            assert!(placed[ix + 1..].iter().all(|other| !one.bounds.meets(&other.bounds)));
        }
        let area: f32 = placed.iter().map(|stack| stack.bounds.w * stack.bounds.h).sum();
        assert!(area > ROOM.w * ROOM.h * 0.99, "only the gaps are missing");
        assert_eq!(at(&placed, "files").shown(), "board", "the one that came last is in front");
    }

    #[test]
    fn what_was_beside_a_block_takes_its_room() {
        let mut layout = usual();
        layout.remove("terminal");
        layout.remove("files");
        let (placed, _) = layout.places(ROOM);
        assert_eq!(at(&placed, "chat").bounds.h, ROOM.h);
        assert_eq!(at(&placed, "board").blocks, ["board"]);
        for block in ["list", "chat", "board"] {
            layout.remove(block);
        }
        assert!(layout.is_empty());
    }

    #[test]
    fn a_block_goes_anywhere_and_is_only_ever_in_one_place() {
        let mut layout = usual();
        let spots = [
            beside("list", Side::Top),
            Spot::With("terminal".into()),
            Spot::Float(Rect::new(0.9, 0.9, 0.5, 0.5)),
            Spot::Edge(Side::Bottom),
            beside("board", Side::Left),
        ];
        for spot in spots {
            assert!(layout.place("files", &spot), "{spot:?}");
            assert_eq!(layout.blocks().iter().filter(|one| *one == "files").count(), 1, "{spot:?}");
            assert_eq!(layout.blocks().len(), 5, "{spot:?}");
        }
        assert!(layout.layers().is_empty(), "a layer goes with its last block");
        let before = layout.clone();
        assert!(!layout.place("files", &beside("nothing", Side::Left)));
        assert_eq!(layout, before, "what cannot be done changes nothing");
    }

    #[test]
    fn one_of_a_stack_can_be_put_beside_the_rest_of_it() {
        let mut layout = usual();
        layout.place("board", &beside("board", Side::Bottom));
        let (placed, _) = layout.places(ROOM);
        assert_eq!((at(&placed, "files").blocks.len(), at(&placed, "board").blocks.len()), (1, 1));
        assert!(at(&placed, "board").bounds.y > at(&placed, "files").bounds.y);
    }

    #[test]
    fn floating_ones_stay_in_the_window_and_come_to_the_front() {
        let mut layout = usual();
        layout.place("files", &Spot::Float(Rect::new(0.9, -1., 0.4, 0.4)));
        layout.place("board", &Spot::Float(Rect::new(0.1, 0.1, 0.4, f32::NAN)));
        let (placed, _) = layout.places(ROOM);
        assert!(at(&placed, "files").bounds.x + at(&placed, "files").bounds.w <= ROOM.w + 0.01);
        assert_eq!(placed.last().unwrap().shown(), "board");
        layout.choose("files");
        assert_eq!(layout.places(ROOM).0.last().unwrap().shown(), "files");
        let layer = layout.layer_of("files").unwrap();
        layout.set_small(layer, true);
        assert!(!layout.places(ROOM).0.iter().any(|stack| stack.shown() == "files"));
        assert!(layout.has("files"));
    }

    #[test]
    fn an_edge_follows_the_hand_and_leaves_room_on_both_sides() {
        let mut layout = usual();
        let edge = |layout: &Layout| layout.places(ROOM).1[0].clone();
        let first = edge(&layout);
        layout.drag(&first, 500.);
        assert!((edge(&layout).at - 500.).abs() < 0.5);
        layout.drag(&first, -50.);
        assert_eq!(edge(&layout).at, LEAST);
        layout.drag(&first, 9000.);
        assert!((edge(&layout).at - (ROOM.w - GAP - LEAST)).abs() < 0.5);
    }

    #[test]
    fn a_held_block_is_told_where_it_would_go() {
        let layout = usual();
        let (placed, _) = layout.places(ROOM);
        let chat = at(&placed, "chat").bounds;
        let spot = |held: &str, x: f32, y: f32| layout.target(held, x, y, ROOM, 40.).map(|(spot, _)| spot);
        assert_eq!(spot("board", chat.x + 20., chat.y + chat.h / 2.), Some(beside("chat", Side::Left)));
        assert_eq!(spot("board", chat.x + chat.w / 2., chat.y + chat.h / 2.), Some(Spot::With("chat".into())));
        assert_eq!(spot("board", chat.x + 30., chat.y + 30.), Some(Spot::With("chat".into())), "onto its tabs");
        assert_eq!(spot("board", 3., 400.), Some(Spot::Edge(Side::Left)));
        assert_eq!(spot("chat", chat.x + chat.w / 2., chat.y + chat.h / 2.), None, "it is there already");
        let files = at(&placed, "files").bounds;
        assert_eq!(spot("board", files.x + files.w / 2., files.y + files.h - 30.), Some(beside("files", Side::Bottom)));
        assert_eq!(spot("board", -5., 10.), None);
    }

    #[test]
    fn it_survives_being_stored_and_what_is_wrong_in_it() {
        let layout = usual();
        let stored = serde_json::to_string(&layout).unwrap();
        let read = |text: &str| serde_json::from_str::<Layout>(text).unwrap();
        assert_eq!(read(&stored).mended(|_| true), layout);
        let less = read(&stored).mended(|block| block != "terminal" && block != "board");
        assert_eq!(less.blocks(), ["list", "chat", "files"]);
        let odd = r#"{"tiled":{"split":{"across":true,"ratio":7,"first":{"stack":{"blocks":["a"],"chosen":9}},
            "second":{"stack":{"blocks":["b"],"chosen":0}}}},"zoomed":"c"}"#;
        let odd = read(odd).mended(|_| true);
        assert_eq!((odd.zoomed.clone(), odd.places(ROOM).0[0].shown()), (None, "a"));
        let twice = r#"{"tiled":{"stack":{"blocks":["a","a"],"chosen":0}}}"#;
        assert!(read(twice).mended(|_| true).is_empty());
    }

    #[test]
    fn a_block_is_given_its_part() {
        let mut layout = usual();
        layout.give("files", 0.25);
        let (placed, _) = layout.places(ROOM);
        let (files, chat) = (at(&placed, "files").bounds.w, at(&placed, "chat").bounds.w);
        assert!((files / (files + chat) - 0.25).abs() < 0.12, "{files} {chat}");
        assert!(files >= LEAST);
    }

    #[test]
    fn a_zoomed_block_is_alone_until_it_goes() {
        let mut layout = usual();
        layout.toggle_zoom("terminal");
        assert_eq!(layout.places(ROOM).0.len(), 1);
        layout.replace("terminal", "other");
        assert_eq!(layout.places(ROOM).0[0].shown(), "other");
        layout.remove("other");
        assert_eq!(layout.places(ROOM).0.len(), 3);
    }
}
