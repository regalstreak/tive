//! Files and changes of a computer that is not looked at just now, kept in sight beside those of the one that is.
//!
//! The window has one of each tool, for the computer of the chat looked at. Those kept in sight are laid aside
//! when one crosses over to a chat of another computer, and stay on the page as blocks of their chat. To draw one,
//! or to give it an answer, it takes the place of the window's own for that moment (`as_there`). It can be read and
//! scrolled; clicking it looks at its chat first, so nothing is ever done on the wrong computer.

use std::sync::Arc;

use gpui::{AnyElement, Context, FocusHandle, MouseButton, Subscription, Window, div, prelude::*};
use tive_core::gate::Gate;
use tive_core::layout::{Layout, Side, Spot};
use tive_core::replica::{Change, Totals};

use crate::blocks::Block;
use crate::changes::Changes;
use crate::files::Files;
use crate::panel::Tool;
use crate::theme::Theme;
use crate::workspace::Workspace;

/// What of a computer is laid aside, by the chat that was looked at there last.
pub struct Aside {
    computer: Option<String>,
    changes: Option<Changes>,
    files: Option<Files>,
    gate: Option<Arc<Gate>>,
    /// The keyboard got there without the mouse.
    focus: FocusHandle,
    _reached: Subscription,
}

/// The tools that can be kept in sight. Terminals of there can be blocks here anyway, and pages are pages.
pub fn can_stay(tool: Tool) -> bool {
    matches!(tool, Tool::Files | Tool::Changes)
}

/// The same page, looked at from the chat of another computer: the tools that stay in sight are now those of `from`,
/// and those of the chats in `chats`, which are of the computer looked at now, are the window's own.
fn seen_from(mut layout: Layout, from: u64, stays: &[Tool], chats: &[u64]) -> Layout {
    for id in layout.blocks() {
        match Block::parse(&id) {
            Some(Block::Tool(tool)) if stays.contains(&tool) => layout.replace(&id, &Block::There(from, tool).id()),
            Some(Block::Chat(_) | Block::There(..)) => {}
            _ => layout.remove(&id),
        }
    }
    for id in layout.blocks() {
        if let Some(Block::There(chat, tool)) = Block::parse(&id)
            && chats.contains(&chat)
        {
            layout.replace(&id, &Block::Tool(tool).id());
        }
    }
    layout
}

/// What was arranged on a computer before, with what is kept in sight of others by now.
fn with_those_of(mut kept: Layout, seen: &Layout) -> Layout {
    let is_there = |id: &String| matches!(Block::parse(id), Some(Block::There(..)));
    for id in kept.blocks().iter().filter(|id| is_there(id) && !seen.has(id)) {
        kept.remove(id);
    }
    for id in seen.blocks().iter().filter(|id| is_there(id)) {
        let Some(Block::There(chat, _)) = Block::parse(id) else { continue };
        if !kept.has(id) {
            let chat = Block::Chat(chat).id();
            let spot = if kept.has(&chat) { Spot::Beside(chat, Side::Bottom) } else { Spot::Edge(Side::Right) };
            kept.place(id, &spot);
        }
    }
    kept
}

impl Workspace {
    /// The chats side by side are of several computers.
    pub fn is_of_several(&self) -> bool {
        self.columns.iter().any(|column| column.computer != self.computer)
    }

    pub fn keep_in_sight(&mut self, id: &str, cx: &mut Context<Self>) {
        // By its key or from the list of commands the keyboard is in the chat, and the one in sight is meant.
        let of = |id: &str| match Block::parse(id) {
            Some(Block::Tool(tool)) if can_stay(tool) => Some(tool),
            _ => None,
        };
        let in_sight = || [Tool::Files, Tool::Changes].into_iter().find(|tool| self.shows_tool(*tool));
        let Some(tool) = of(id).or_else(in_sight) else {
            return self.show_toast("Files and Changes can be kept in sight".into(), cx);
        };
        if !self.is_of_several() {
            return self.show_toast("Open a chat of another computer beside this one first".into(), cx);
        }
        // Of every computer, so that they are side by side from wherever one looks.
        if let Some(at) = self.staying.iter().position(|one| *one == tool) {
            self.staying.remove(at);
            return self.show_toast("It goes when you look at a chat of another computer".into(), cx);
        }
        self.staying.push(tool);
        self.show_toast("It stays in sight when you look at a chat of another computer".into(), cx);
    }

    /// The page as it is seen from the computer looked at now, coming from the chat `from` of another.
    /// None if nothing is kept in sight.
    pub fn arranged_with_aside(&self, from: u64, kept: Option<Layout>) -> Option<Layout> {
        let layout = &self.blocks.layout;
        let stays: Vec<_> = self.staying.iter().copied().filter(|tool| layout.has(&Block::Tool(*tool).id())).collect();
        let is_any = |layout: &Layout| layout.blocks().iter().any(|id| id.starts_with("there:"));
        if stays.is_empty() && !is_any(layout) && !kept.as_ref().is_some_and(is_any) {
            return None;
        }
        let chats = self.columns.iter().filter(|column| column.computer == self.computer);
        let seen = seen_from(layout.clone(), from, &stays, &chats.map(|column| column.id).collect::<Vec<_>>());
        Some(match kept {
            Some(kept) => with_those_of(kept, &seen),
            None => seen,
        })
    }

    /// Before the window lets go of the tools of the computer `before`, whose chat `from` was looked at.
    pub fn lay_aside(&mut self, from: u64, before: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.blocks.layout.blocks().iter().any(|id| id.starts_with(&format!("there:{from}:"))) {
            return;
        }
        let focus = cx.focus_handle();
        let reached = cx.on_focus_in(&focus, window, move |this, window, cx| this.look_at(from, window, cx));
        let (changes, files, gate) = (self.changes.take(), self.files.take(), self.gate.take());
        self.aside.insert(from, Aside { computer: before, changes, files, gate, focus, _reached: reached });
    }

    /// The tools of the computer looked at now, if they were laid aside.
    pub fn take_back(&mut self) {
        let own = self.aside.iter().find(|(_, aside)| aside.computer == self.computer).map(|(chat, _)| *chat);
        if let Some(aside) = own.and_then(|chat| self.aside.remove(&chat)) {
            (self.changes, self.files, self.gate) = (aside.changes, aside.files, aside.gate);
        }
    }

    /// What nothing on the page shows any more.
    pub fn forget_aside(&mut self) {
        let shown = self.blocks.layout.blocks();
        self.aside.retain(|chat, _| shown.iter().any(|id| id.starts_with(&format!("there:{chat}:"))));
    }

    /// Closed here, one of another computer is not there either when one looks there again.
    pub fn close_there(&mut self, chat: u64, tool: Tool) {
        let computer = self.columns.iter().find(|column| column.id == chat).map(|column| column.computer.clone());
        if let Some(arranged) = computer.and_then(|computer| self.arranged.get_mut(&computer)) {
            arranged.remove(&Block::Tool(tool).id());
        }
    }

    /// Runs something as if the chat that has this aside were looked at.
    pub fn as_there<T>(&mut self, chat: u64, run: impl FnOnce(&mut Self) -> T) -> Option<T> {
        let transcript = self.columns.iter().find(|column| column.id == chat)?.transcript.clone();
        let mut aside = self.aside.remove(&chat)?;
        let mut transcript = transcript;
        let mut active = chat;
        let mut swap = |this: &mut Self, aside: &mut Aside| {
            std::mem::swap(&mut this.computer, &mut aside.computer);
            std::mem::swap(&mut this.changes, &mut aside.changes);
            std::mem::swap(&mut this.files, &mut aside.files);
            std::mem::swap(&mut this.gate, &mut aside.gate);
            std::mem::swap(&mut this.transcript, &mut transcript);
            std::mem::swap(&mut this.active, &mut active);
        };
        swap(self, &mut aside);
        let before = self.drawn_there.replace(chat);
        let done = run(self);
        self.drawn_there = before;
        swap(self, &mut aside);
        self.aside.insert(chat, aside);
        Some(done)
    }

    /// The same for a row that is drawn a moment later than the list it is in.
    pub fn as_drawn<T>(&mut self, chat: Option<u64>, run: impl FnOnce(&mut Self) -> T, gone: T) -> T {
        match chat {
            Some(chat) if self.drawn_there != Some(chat) => self.as_there(chat, run).unwrap_or(gone),
            _ => run(self),
        }
    }

    /// Something for a chat whose tools are laid aside.
    pub fn aside_told(&mut self, chat: u64, changes: &[Change], window: &mut Window, cx: &mut Context<Self>) {
        if !self.aside.contains_key(&chat) {
            return;
        }
        self.as_there(chat, |this| {
            let mut is_stale = false;
            for change in changes {
                match change {
                    Change::Git(frame) => this.git_answered(frame, cx),
                    Change::File(frame) => this.tool_file_answered(frame, window, cx),
                    Change::Files { query, files } => this.files_found(query, files, cx),
                    Change::Comments => this.comments_told(cx),
                    Change::Meta | Change::Reset => is_stale = true,
                    _ => {}
                }
            }
            let replica = &this.transcript.read(cx).replica;
            let now = (replica.open.clone(), replica.meta.changes, replica.meta.busy);
            if is_stale && now.0.is_some() && this.aside_seen.get(&chat) != Some(&now) {
                this.aside_seen.insert(chat, now);
                this.refresh_changes(cx);
                this.refresh_files(cx);
            }
        });
    }

    pub fn render_there(
        &mut self,
        chat: u64,
        tool: Tool,
        width: f32,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(focus) = self.aside.get(&chat).map(|aside| aside.focus.clone()) else {
            return div().into_any_element();
        };
        let body = self.as_there(chat, |this| {
            let edits = tool == Tool::Files && this.files.as_ref().is_some_and(|files| files.editor().is_some());
            if let Some(files) = &this.files {
                files.show_editor(false);
            }
            match edits {
                // The editor is a view of the system, which takes clicks and keys by itself.
                true => {
                    let words = crate::lang::tr("You are editing a file here. Click to go on");
                    let middle = div().size_full().flex().items_center().justify_center();
                    middle.text_color(theme.faint).child(words).into_any_element()
                }
                false => this.render_tool(tool, width, theme, window, cx),
            }
        });
        let over = div()
            .id("look-there")
            .absolute()
            .inset_0()
            .block_mouse_except_scroll()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| this.look_at(chat, window, cx)));
        div()
            .id(("there", chat))
            .size_full()
            .relative()
            .track_focus(&focus)
            .children(body)
            .child(over)
            .into_any_element()
    }
}

/// What a computer had told about a chat when its tools were asked for last.
pub type Seen = std::collections::HashMap<u64, (Option<String>, Option<Totals>, bool)>;

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(layout: &Layout) -> Vec<String> {
        let mut blocks = layout.blocks();
        blocks.sort();
        blocks
    }

    /// Chat 0 is of this computer and chat 1 of another.
    fn page() -> Layout {
        let mut page = Layout::default();
        page.place("chat:0", &Spot::Edge(Side::Left));
        page.place("chat:1", &Spot::Edge(Side::Right));
        page.place("files", &Spot::Beside("chat:0".into(), Side::Bottom));
        page.place("terminal:a", &Spot::Edge(Side::Bottom));
        page
    }

    #[test]
    fn files_of_two_computers_are_side_by_side() {
        let mut there = seen_from(page(), 0, &[Tool::Files], &[1]);
        assert_eq!(sorted(&there), ["chat:0", "chat:1", "there:0:files"], "a terminal of here is not one of there");
        there.place("files", &Spot::Beside("chat:1".into(), Side::Bottom));
        // Back here, both have changed places in name only.
        let seen = seen_from(there, 1, &[Tool::Files], &[0]);
        assert_eq!(sorted(&seen), ["chat:0", "chat:1", "files", "there:1:files"]);
        let back = with_those_of(page(), &seen);
        assert_eq!(sorted(&back), ["chat:0", "chat:1", "files", "terminal:a", "there:1:files"]);
    }

    #[test]
    fn what_is_not_kept_goes() {
        assert_eq!(sorted(&seen_from(page(), 0, &[], &[1])), ["chat:0", "chat:1"]);
        let mut kept = page();
        kept.place("there:1:files", &Spot::Edge(Side::Right));
        assert_eq!(sorted(&with_those_of(kept, &page())), sorted(&page()), "it was closed meanwhile");
    }
}
