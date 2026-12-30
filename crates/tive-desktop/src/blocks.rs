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
    /// The list of chats, which is beside the page otherwise.
    List,
    /// The pull request of the branch, also a page of the changes.
    Pull,
    /// Of a plugin.
    View(String),
    /// A single terminal, taken out of the tool.
    Shell(String),
    /// A single web page, taken out of the browser.
    Page(String),
    /// A tool of another computer than the one looked at, by the chat it belongs to.
    There(u64, Tool),
}

const LIST: &str = "chats";
const PULL: &str = "pull";

const TOOLS: [(Tool, &str); 5] = [
    (Tool::Changes, "changes"),
    (Tool::Files, "files"),
    (Tool::Browser, "browser"),
    (Tool::Terminal, "terminal"),
    (Tool::Plugins, "plugins"),
];

impl Block {
    pub fn parse(id: &str) -> Option<Self> {
        if id == LIST {
            return Some(Self::List);
        }
        if id == PULL {
            return Some(Self::Pull);
        }
        if let Some(column) = id.strip_prefix("chat:") {
            return column.parse().ok().map(Self::Chat);
        }
        if let Some(view) = id.strip_prefix("view:") {
            return Some(Self::View(view.to_owned()));
        }
        if let Some(shell) = id.strip_prefix("terminal:") {
            return Some(Self::Shell(shell.to_owned()));
        }
        if let Some(page) = id.strip_prefix("page:") {
            return Some(Self::Page(page.to_owned()));
        }
        if let Some((chat, tool)) = id.strip_prefix("there:").and_then(|there| there.split_once(':')) {
            let (tool, _) = TOOLS.iter().find(|(_, name)| *name == tool)?;
            return chat.parse().ok().map(|chat| Self::There(chat, *tool));
        }
        TOOLS.iter().find(|(_, name)| *name == id).map(|(tool, _)| Self::Tool(*tool))
    }

    pub fn id(&self) -> String {
        match self {
            Self::Chat(column) => format!("chat:{column}"),
            Self::List => LIST.to_owned(),
            Self::Pull => PULL.to_owned(),
            Self::View(view) => format!("view:{view}"),
            Self::Shell(shell) => format!("terminal:{shell}"),
            Self::Page(page) => format!("page:{page}"),
            Self::There(chat, tool) => format!("there:{chat}:{}", Self::Tool(*tool).id()),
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
    /// Where the stacks beside each other were in the last frame.
    placed: Vec<Placed>,
    /// Those that were put away slide out, as they came in.
    leaving: Vec<(Placed, Slid)>,
    pub edges: Vec<Edge>,
    /// The edge that is being dragged.
    pub dragging: Option<Edge>,
    pub moving: Option<Moving>,
    /// What was in the tab when its blocks last got the same room.
    pub evened: Vec<String>,
    /// Where the block that is held would go, and the room it would get there.
    pub target: Option<(Spot, Rect)>,
    /// The mark behind the chosen tab of each stack, by what is in front.
    slides: std::cell::RefCell<HashMap<String, std::rc::Rc<crate::ui::Slide>>>,
    /// The tabs of the project, one after another.
    pub tab_turn: crate::motion::Turn,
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
    pub fn room(&self) -> Rect {
        self.room
    }

    pub fn in_page(&self, bounds: Rect) -> Rect {
        tive_core::layout::in_room(bounds, self.room)
    }

    /// All blocks of the stack that one is in.
    pub fn stack_of(&self, id: &str) -> Vec<String> {
        let has = |stack: &Placed| stack.blocks.iter().any(|block| block == id);
        self.layout.places(self.room).0.into_iter().find(has).map(|stack| stack.blocks).unwrap_or_default()
    }

    /// Whether the stack of a block is where other tools can be opened: the first
    /// that has any, and one with only terminals if there is no other.
    pub fn offers(&self, id: &str) -> bool {
        self.with_tools(&self.layout.tab().blocks()).is_some_and(|first| self.stack_of(id).contains(&first))
    }

    /// Of these, the one whose stack tools belong to.
    fn with_tools(&self, blocks: &[String]) -> Option<String> {
        let find = |is_one: &dyn Fn(&Block) -> bool| {
            blocks.iter().rev().find(|id| Block::parse(id).is_some_and(|block| is_one(&block))).cloned()
        };
        // Tools of here do not belong with those of another computer.
        let is_other = |block: &Block| matches!(block, Block::Chat(_) | Block::List | Block::There(..));
        // A page or a view that was taken to the top does not make that the panel.
        find(&|block| matches!(block, Block::Tool(Tool::Changes | Tool::Files)))
            .or_else(|| {
                find(&|block| !is_other(block) && !matches!(block, Block::Shell(_) | Block::Tool(Tool::Terminal)))
            })
            // Of terminals alone, the one that was there first.
            .or_else(|| {
                let is_own = |id: &&String| Block::parse(id).is_some_and(|block| !is_other(&block));
                blocks.iter().find(is_own).cloned()
            })
    }

    /// The same one for all blocks of a stack, so that it glides between them.
    pub fn slide(&self, id: &str) -> std::rc::Rc<crate::ui::Slide> {
        let mut slides = self.slides.borrow_mut();
        let stack = self.stack_of(id);
        // What was one stack may be two now, of which only one keeps it.
        let is_ours = |slide: &std::rc::Rc<crate::ui::Slide>| {
            let same = |(block, other): (&String, _)| !std::rc::Rc::ptr_eq(slide, other) || stack.contains(block);
            slides.iter().all(same)
        };
        let known = stack.iter().filter_map(|block| slides.get(block)).find(|slide| is_ours(slide));
        let known = known.cloned().unwrap_or_default();
        slides.retain(|block, _| !stack.contains(block));
        slides.extend(stack.into_iter().map(|block| (block, known.clone())));
        known
    }

    /// How the pointer looks while something is moved by hand.
    pub fn hand(&self) -> Option<gpui::CursorStyle> {
        use gpui::CursorStyle::{ClosedHand, ResizeLeftRight, ResizeUpDown, ResizeUpLeftDownRight};
        let edge = self.dragging.as_ref().map(|edge| if edge.across { ResizeLeftRight } else { ResizeUpDown });
        edge.or(self.moving.map(|moving| if moving.sizes { ResizeUpLeftDownRight } else { ClosedHand }))
    }

    /// What was put away, while everything else goes on moving.
    pub fn bring_back(&mut self, kept: Layout, chat: u64) {
        let before = std::mem::take(self);
        self.restore(Some(kept), chat);
        let layout = std::mem::take(&mut self.layout);
        // Without its room, the next frame would take it for a window that changes its size.
        *self = Self { layout, dragging: None, moving: None, target: None, ..before };
    }

    /// It was put away, and is on its way out.
    pub fn leaves(&self, id: &str) -> bool {
        self.leaving.iter().any(|(stack, _)| stack.shown() == id)
    }

    /// Whether it is on the page and in front of its stack.
    pub fn shows(&self, block: &Block) -> bool {
        let id = block.id();
        self.layout.places(self.room).0.iter().any(|stack| stack.shown() == id)
    }

    /// Where everything is in this frame, from the back to the front.
    pub fn arrange(&mut self, room: Rect, gap: f32, glides: bool, window: &Window, cx: &App) -> Vec<Drawn> {
        // What a hand moves, or the window itself, is followed at once. Beside the list of chats, which
        // comes and goes, there is more room at once, and all glides there with it (`glides`).
        let is_resized = std::mem::replace(&mut self.room, room) != room && !glides;
        let by_hand = is_resized || self.dragging.is_some() || self.moving.is_some();
        // Without a border around all of them, those at the edge reach it.
        let outer = Rect::new(room.x - gap / 2., room.y - gap / 2., room.w + gap, room.h + gap);
        let (mut placed, edges) = self.layout.places(outer);
        let is_alone = placed.iter().filter(|stack| stack.layer.is_none()).count() < 2;
        self.edges = edges;
        if is_alone || gap == 0. {
            (placed, self.edges) = self.layout.places(room);
        } else {
            for stack in placed.iter_mut().filter(|stack| stack.layer.is_none()) {
                let Rect { x, y, w, h } = stack.bounds;
                stack.bounds = Rect::new(x + gap / 2., y + gap / 2., w - gap, h - gap);
            }
        }
        let is_first = self.slid.is_empty();
        let all = self.layout.blocks();
        // What takes the place of another goes on from where that was, as a terminal that has just started.
        let mut gone = Vec::new();
        self.slid.retain(|id, slid| {
            let stays = all.contains(id);
            if !stays {
                gone.push(slid.0.each_ref().map(Glide::now));
            }
            stays
        });
        let is_here = |stack: &Placed| stack.blocks.iter().any(|id| all.contains(id));
        self.leaving.retain(|(stack, _)| !is_here(stack));
        for stack in std::mem::take(&mut self.placed).into_iter().filter(|stack| !is_here(stack)) {
            // Something else may have its place already.
            let at = stack.bounds;
            let is_taken = placed.iter().any(|one| one.layer.is_none() && one.bounds == at);
            if !is_taken && !by_hand {
                self.leaving.push((stack, Slid::from(at)));
            }
        }
        if by_hand {
            self.leaving.clear();
        }
        self.placed = placed.iter().filter(|stack| stack.layer.is_none()).cloned().collect();
        let mut out = Vec::new();
        self.leaving.retain_mut(|(stack, slid)| {
            let now = slid.to(entrance(stack.bounds, room, false), window, cx);
            out.push(Drawn { stack: stack.clone(), now, rests: false, covered: false });
            !slid.is_there()
        });
        let covered = covered(&placed);
        let drawn = placed.into_iter().zip(covered).map(|(stack, covered)| {
            let to = stack.bounds;
            let mut now = to;
            // One that joins others is where they are: only what is in the stack changes.
            let others = stack.blocks.iter().find_map(|block| self.slid.get(block));
            let others = others.map(|slid| slid.0.each_ref().map(Glide::now));
            for (ix, block) in stack.blocks.iter().enumerate() {
                let from = || {
                    if let Some([x, y, w, h]) = others {
                        return Slid::from(Rect::new(x, y, w, h));
                    }
                    let near = |at: &&[f32; 4]| (at[0] + at[2] - to.x - to.w).abs() < 2. && (at[1] - to.y).abs() < 2.;
                    match gone.iter().find(near) {
                        Some([x, y, w, h]) => Slid::from(Rect::new(*x, *y, *w, *h)),
                        None if is_first => Slid::from(to),
                        None => Slid::from(entrance(to, room, stack.layer.is_some())),
                    }
                };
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
        out.extend(drawn);
        out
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
        self.show(Block::Tool(tool).id(), chat, share);
    }

    pub fn show(&mut self, id: String, chat: u64, share: f32) {
        self.layout.keep_zoom(&id);
        // There is only one of each tool: from another tab of the project it comes here.
        let comes = matches!(Block::parse(&id), Some(Block::Tool(_))) && !self.layout.tab().has(&id);
        if self.layout.has(&id) && !comes {
            return self.layout.choose(&id);
        }
        let spot = match self.with_tools(&self.layout.tab().blocks()) {
            Some(other) => Spot::With(other),
            None => self.beside(chat, Side::Right),
        };
        let is_beside = matches!(spot, Spot::Beside(..));
        if self.layout.place(&id, &spot) && is_beside {
            self.layout.give(&id, share);
        }
    }

    /// Shows a view of a plugin: where it is, else in the place of the list it
    /// was opened from, else with other tools, else beside the chat.
    pub fn show_view(&mut self, view: &str, chat: u64, share: f32) {
        let (id, list) = (Block::View(view.to_owned()).id(), Block::Tool(Tool::Plugins).id());
        if !self.layout.has(&id) && self.shows(&Block::Tool(Tool::Plugins)) {
            return self.layout.replace(&list, &id);
        }
        self.show(id, chat, share);
    }

    /// Beside the chat, or whatever is in this tab instead of it.
    fn beside(&self, chat: u64, side: Side) -> Spot {
        let (here, chat) = (self.layout.tab().blocks(), Block::Chat(chat).id());
        match here.iter().find(|id| **id == chat).or(here.first()) {
            Some(anchor) => Spot::Beside(anchor.clone(), side),
            None => Spot::Edge(Side::Left),
        }
    }

    /// Shows a terminal as a block of its own, beside another one if there is one.
    pub fn show_shell(&mut self, shell: &str, beside: Option<&str>, side: Side, chat: u64) {
        let id = Block::Shell(shell.to_owned()).id();
        if self.layout.has(&id) {
            return self.layout.choose(&id);
        }
        let spot = match beside.filter(|anchor| self.layout.tab().has(anchor)) {
            Some(anchor) => Spot::Beside(anchor.to_owned(), side),
            None => self.beside(chat, side),
        };
        self.layout.place(&id, &spot);
    }

    /// Shows a block where it is, else below the chat.
    pub fn show_below(&mut self, id: &str, chat: u64, share: f32) {
        self.layout.keep_zoom(id);
        if self.layout.has(id) {
            return self.layout.choose(id);
        }
        let spot = self.beside(chat, Side::Bottom);
        if self.layout.place(id, &spot) && matches!(spot, Spot::Beside(..)) {
            self.layout.give(id, share);
        }
    }

    /// As it is kept: only one chat, whichever that will be.
    pub fn kept(&self, chat: u64) -> Layout {
        let mut kept = self.layout.clone();
        for block in kept.blocks() {
            // What is of another computer is only in this window.
            let is_there = matches!(Block::parse(&block), Some(Block::There(..)));
            if is_there || matches!(Block::parse(&block), Some(Block::Chat(column)) if column != chat) {
                kept.remove(&block);
            }
        }
        kept.replace(&Block::Chat(chat).id(), "chat:0");
        kept
    }

    /// From what was kept, or with nothing but the chat.
    pub fn restore(&mut self, kept: Option<Layout>, chat: u64) {
        // Views that are gone go once it is known which there are.
        let known = |id: &str| {
            use Block::{Chat, List, Page, Pull, Shell, Tool, View};
            matches!(Block::parse(id), Some(Chat(0) | List | Pull | Tool(_) | View(_) | Shell(_) | Page(_)))
        };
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
        for block in [
            Block::Chat(7),
            Block::List,
            Block::Pull,
            Block::There(4, Tool::Files),
            Block::Tool(Tool::Terminal),
            Block::View("v-1".into()),
            Block::Shell("t".into()),
            Block::Page("p".into()),
        ] {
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
    fn beside_a_terminal_or_a_page_the_other_tools_are_offered() {
        for (first, second) in [("terminal:a", "page:b"), ("page:b", "terminal:a")] {
            let mut blocks = blocks();
            blocks.layout.place(first, &Spot::Beside("chat:3".into(), Side::Right));
            assert!(blocks.offers(first) && !blocks.offers("chat:3"));
            blocks.show_tool(Tool::Files, 3, 0.4);
            assert_eq!(blocks.stack_of(first), [first, "files"]);
            blocks.show(second.into(), 3, 0.4);
            assert_eq!(blocks.stack_of(first).len(), 3);
        }
    }

    #[test]
    fn in_another_tab_things_come_there() {
        let mut blocks = blocks();
        blocks.layout.add_tab("");
        blocks.show_shell("a", None, Side::Right, 3);
        blocks.show_shell("b", Some("terminal:a"), Side::Bottom, 3);
        blocks.show_tool(Tool::Files, 3, 0.4);
        assert_eq!(blocks.layout.tab().blocks(), ["terminal:a", "files", "terminal:b"]);
        assert_eq!(blocks.layout.tabs()[0].blocks(), ["chat:3"]);
    }

    #[test]
    fn a_tool_that_is_in_another_tab_comes_here() {
        let mut blocks = blocks();
        blocks.show_tool(Tool::Files, 3, 0.4);
        blocks.layout.add_tab("");
        blocks.show_shell("a", None, Side::Right, 3);
        blocks.show_tool(Tool::Files, 3, 0.4);
        assert_eq!(blocks.layout.tab().blocks(), ["terminal:a", "files"]);
        assert_eq!(blocks.layout.tabs()[0].blocks(), ["chat:3"]);
    }

    #[test]
    fn a_page_at_the_top_is_not_the_panel() {
        let mut blocks = blocks();
        blocks.show_tool(Tool::Changes, 3, 0.4);
        blocks.layout.place("page:a", &Spot::Beside("chat:3".into(), Side::Top));
        assert!(blocks.offers("changes") && !blocks.offers("page:a"));
        blocks.show_tool(Tool::Files, 3, 0.4);
        assert_eq!(blocks.stack_of("changes"), ["changes", "files"]);
    }

    #[test]
    fn a_view_takes_the_place_of_the_list_it_was_opened_from() {
        let mut blocks = blocks();
        blocks.show_tool(Tool::Plugins, 3, 0.4);
        blocks.show_view("a", 3, 0.4);
        assert_eq!(blocks.layout.blocks(), ["chat:3", "view:a"]);
        blocks.show_view("b", 3, 0.4);
        assert_eq!(blocks.stack_of("view:a"), ["view:a", "view:b"]);
        assert!(blocks.shows(&Block::View("b".into())));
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
    fn what_is_kept_has_one_chat() {
        let mut blocks = blocks();
        blocks.show_tool(Tool::Files, 3, 0.4);
        blocks.layout.place("chat:9", &Spot::Edge(Side::Right));
        blocks.layout.place("view:a", &Spot::With("files".into()));
        let kept = blocks.kept(3);
        blocks.restore(Some(kept), 5);
        assert_eq!(blocks.layout.blocks(), ["chat:5", "files", "view:a"]);
    }

    #[test]
    fn what_is_new_comes_from_the_side_it_is_at() {
        let room = Rect::new(0., 0., 1000., 800.);
        let right = Rect::new(600., 0., 400., 800.);
        assert_eq!(entrance(right, room, false), Rect::new(1000., 0., 0., 800.));
        let bottom = Rect::new(0., 500., 1000., 300.);
        assert_eq!(entrance(bottom, room, false), Rect::new(0., 800., 1000., 0.));
    }

    #[test]
    fn tools_of_here_do_not_join_those_of_another_computer() {
        let mut blocks = blocks();
        let there = Block::There(2, Tool::Files).id();
        blocks.layout.place(&there, &Spot::Edge(Side::Right));
        assert!(!blocks.offers(&there));
        blocks.layout.place(&Block::Tool(Tool::Changes).id(), &Spot::Edge(Side::Bottom));
        assert!(!blocks.offers(&there) && blocks.offers(&Block::Tool(Tool::Changes).id()));
    }
}
