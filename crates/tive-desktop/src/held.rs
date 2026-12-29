//! Blocks that lie in a view of a plugin: a terminal on a whiteboard, a chart in a dashboard.
//! They are the same as anywhere, alive and to be used, at whatever size the ground they lie on
//! is looked at. What is in sight on the page already is not there twice.

use std::collections::{HashMap, HashSet};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Context, Element, ElementId, GlobalElementId, InspectorElementId,
    LayoutId, Pixels, Size, Style, Window, div, point, prelude::*, px,
};
use tive_core::layout::{Side, Spot};
use tive_core::replica::POSES;

use crate::blocks::Block;
use crate::theme::Theme;
use crate::ui;
use crate::workspace::{Page, Workspace};

/// Which blocks the views on the page hold, as they were last drawn.
#[derive(Default)]
pub struct HeldBlocks {
    by_view: HashMap<String, HashSet<String>>,
    /// Something is held that was not a frame ago, so whoever fetches things has to look again.
    is_new: bool,
}

impl HeldBlocks {
    /// A view is about to be drawn, and says again what it holds.
    pub fn begin(&mut self, view: &str) {
        self.by_view.remove(view);
    }

    pub fn forget(&mut self, is_shown: impl Fn(&str) -> bool) {
        self.by_view.retain(|view, _| is_shown(view));
    }

    /// Whether `view` lies in `block`, however deep.
    fn lies_in(&self, view: &str, block: &str) -> bool {
        let mut seen = HashSet::new();
        let mut next = vec![block.to_owned()];
        while let Some(one) = next.pop() {
            if one == view {
                return true;
            }
            if seen.insert(one.clone()) {
                let inside = self.by_view.get(&one).into_iter().flatten();
                next.extend(inside.filter_map(|id| id.strip_prefix("view:")).map(str::to_owned));
            }
        }
        false
    }

    /// The views among them, held by one of these or by another that is.
    pub fn views<'a>(&self, shown: impl Iterator<Item = &'a String>) -> HashSet<String> {
        let mut found = HashSet::new();
        let mut next: Vec<String> = shown.cloned().collect();
        while let Some(one) = next.pop() {
            for id in self.by_view.get(&one).into_iter().flatten().filter_map(|id| id.strip_prefix("view:")) {
                if found.insert(id.to_owned()) {
                    next.push(id.to_owned());
                }
            }
        }
        found
    }
}

/// Draws something of a certain size as large as `zoom` makes it.
pub struct Zoomed {
    child: AnyElement,
    size: Size<Pixels>,
    zoom: f32,
}

pub fn zoomed(size: Size<Pixels>, zoom: f32, child: AnyElement) -> Zoomed {
    Zoomed { child, size, zoom }
}

impl Element for Zoomed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = (self.size.width * self.zoom).into();
        style.size.height = (self.size.height * self.zoom).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (zoom, room) = (self.zoom, self.size.map(AvailableSpace::Definite));
        let corner = point(bounds.origin.x / zoom, bounds.origin.y / zoom);
        window.with_zoom(zoom, |window| self.child.prepaint_as_root(corner, room, window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_zoom(self.zoom, |window| self.child.paint(window, cx));
    }
}

impl Workspace {
    /// What is in a block that a view holds, for as much room.
    pub fn render_held(
        &mut self,
        by: &str,
        id: &str,
        size: Size<Pixels>,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let block = Block::parse(id);
        let is_in_sight = block.as_ref().is_some_and(|block| self.page == Page::Chat && self.blocks.shows(block));
        if is_in_sight {
            return self.stand_in(id, "Is open beside this", theme, cx);
        }
        // For a picture, one looks again anyway.
        let is_new = self.held.by_view.entry(by.to_owned()).or_default().insert(id.to_owned());
        if is_new && !by.starts_with(POSES) && !std::mem::replace(&mut self.held.is_new, true) {
            // Not in the middle of drawing.
            cx.on_next_frame(window, |this, _, cx| {
                this.held.is_new = false;
                cx.notify();
            });
        }
        match block {
            // A terminal takes the size at which it is drawn, and people may be working in it.
            Some(Block::Shell(_)) if by.starts_with(POSES) => {
                self.stand_in(id, "Alive in the app, not in pictures", theme, cx)
            }
            Some(Block::Shell(shell)) => {
                if !self.transcript.read(cx).replica.terminals.iter().any(|known| known.id == shell) {
                    return self.stand_in(id, "Was closed", theme, cx);
                }
                self.know_terminal(&shell, window, cx);
                let terminal = self.shell_of(&shell);
                div().size_full().bg(theme.canvas).pt(px(4.)).children(terminal).into_any_element()
            }
            Some(Block::View(view)) => {
                if self.held.lies_in(by, &view) {
                    return self.stand_in(id, "Cannot lie in itself", theme, cx);
                }
                if !view.starts_with(POSES) && self.view(&view, cx).is_none() {
                    return self.stand_in(id, "Was closed", theme, cx);
                }
                let body = self.render_view(&view, f32::from(size.width), *theme, cx);
                div().size_full().bg(theme.canvas).pt(px(8.)).child(body).into_any_element()
            }
            _ => self.stand_in(id, "Press to open it", theme, cx),
        }
    }

    /// Where a block cannot be itself: what it is called, and a way to it.
    fn stand_in(&mut self, id: &str, why: &'static str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (hover, opened) = (theme.hover, id.to_owned());
        let (name, icon) = self.name_of_any(id, cx);
        div()
            .id(ElementId::Name(format!("held {id}").into()))
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(5.))
            .p(px(10.))
            .overflow_hidden()
            .text_center()
            .hover(move |s| s.bg(hover))
            .child(ui::icon(icon, theme).size(px(20.)))
            .child(div().max_w_full().truncate().text_size(ui::words(13.)).text_color(theme.text).child(name))
            .child(div().text_size(ui::words(11.5)).text_color(theme.faint).child(why))
            .on_click(cx.listener(move |this, _, window, cx| this.open_any_block(&opened, window, cx)))
            .into_any_element()
    }

    /// Also of chats that are not open, which a plugin knows by their id.
    fn name_of_any(&self, id: &str, cx: &App) -> (String, &'static str) {
        if let Some(sid) = id.strip_prefix("chat:") {
            let row = self.transcript.read(cx).replica.sessions.iter().find(|row| row.sid == sid);
            return (row.map_or_else(|| "Chat".into(), |row| row.title().to_owned()), "chat");
        }
        let (name, icon) = self.name_of(id, cx);
        (if name.is_empty() { id.to_owned() } else { name }, icon)
    }

    fn open_any_block(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sid) = id.strip_prefix("chat:") {
            return self.open_at(Some(sid), None, window, cx);
        }
        let Some(block) = Block::parse(id) else { return };
        if !self.blocks.layout.has(id) {
            let anchor = Block::Chat(self.active).id();
            self.blocks.layout.place(&block.id(), &Spot::Beside(anchor, Side::Right));
        }
        self.choose_block(id, window, cx);
        self.tools_shown(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_lies_in_itself() {
        let mut held = HeldBlocks::default();
        let mut put = |by: &str, ids: &[&str]| {
            held.by_view.insert(by.into(), ids.iter().map(|id| id.to_string()).collect());
        };
        put("a", &["view:b", "terminal:1"]);
        put("b", &["view:c"]);
        assert!(held.lies_in("c", "a") && held.lies_in("a", "a") && !held.lies_in("a", "b"));
        assert_eq!(held.views(["a".to_owned()].iter()), ["b".to_owned(), "c".to_owned()].into());
        held.forget(|view| view == "a");
        assert_eq!(held.views(["a".to_owned()].iter()).len(), 1);
    }
}
