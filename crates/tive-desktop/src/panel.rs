//! The panel at the right of the page, with a tab for each tool.

use gpui::{
    AnyElement, Bounds, Context, CursorStyle, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Window,
    canvas, div, prelude::*, px,
};

use std::cell::Cell;
use std::rc::Rc;

use crate::glass::{Glass, Material as _};
use crate::motion::Glide;
use crate::prefs::Prefs;
use crate::theme::Theme;
use crate::ui::{self, Reachable as _};
use crate::workspace::{Page, TITLE, Workspace};

pub const WIDTH: f32 = 440.;
const NARROWEST: f32 = 320.;
/// The page keeps at least this much.
const PAGE: f32 = 420.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Changes,
    Files,
    Browser,
    Terminal,
}

/// Tool, its shortcut and icon, and its name.
const TOOLS: [(Tool, &str, &str, &str); 4] = [
    (Tool::Changes, "changes", "changes", "Changes"),
    (Tool::Files, "files", "folder", "Files"),
    (Tool::Browser, "browser", "globe", "Browser"),
    (Tool::Terminal, "terminal-panel", "terminal", "Terminal"),
];

/// How far a tool comes in from the side its tab is on.
const TURN: f32 = 28.;

/// From one tool to the next: the mark behind the tabs glides over, and the
/// tools pass each other in the same direction.
#[derive(Default)]
pub struct Turn {
    now: Option<Tool>,
    before: Option<Tool>,
    side: f32,
    done: Glide,
    mark: [Glide; 2],
    /// Where the chosen tab is in its row, as it was drawn.
    tab: Rc<Cell<Option<(f32, f32)>>>,
    row: Rc<Cell<Bounds<Pixels>>>,
}

/// The panel leaves room for the page.
pub fn fitting(width: f32, room: f32) -> f32 {
    width.min(room - PAGE).max(NARROWEST)
}

impl Workspace {
    /// Shows a tool, or closes the panel if it is the one on show.
    pub fn toggle_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel == Some(tool) && self.page == Page::Chat {
            return self.close_panel(window, cx);
        }
        self.show_tool(tool, window, cx);
    }

    pub fn show_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Chat;
        // The keyboard must not stay in what is gone.
        if tool != Tool::Terminal && self.panel == Some(Tool::Terminal) && self.has_terminal_focus(window, cx) {
            self.focus_main(window, cx);
        }
        self.panel = Some(tool);
        self.last_tool = tool;
        match tool {
            Tool::Changes => self.show_changes(window, cx),
            Tool::Files => self.show_files_tool(window, cx),
            Tool::Browser => self.show_browser(window, cx),
            Tool::Terminal => {
                self.terminals.open = false;
                self.show_terminal();
            }
        }
        cx.notify();
    }

    pub fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = None;
        self.panel_full = false;
        self.focus_main(window, cx);
        cx.notify();
    }

    pub fn render_panel_button(&self, theme: Theme, cx: &Context<Self>) -> impl IntoElement + use<> {
        ui::icon_button("panel", "panel", &theme)
            .size(px(26.))
            .when(self.panel.is_some(), |d| d.glass(Glass::Chosen, 9., &theme))
            .tooltip(ui::tip_of(crate::sidebar::tip("panel", cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| this.toggle_panel(window, cx)))
    }

    pub fn toggle_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.panel {
            Some(_) => self.close_panel(window, cx),
            None => self.show_tool(self.last_tool, window, cx),
        }
    }

    /// `width` is its own, which it keeps while it slides in.
    pub fn render_panel(
        &mut self,
        width: f32,
        beside_buttons: f32,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // While it closes, it shows what it showed.
        let tool = self.panel.unwrap_or(self.last_tool);
        let is_open = self.panel.is_some() && self.turn.now.is_some();
        let turn = &mut self.turn;
        if turn.now != Some(tool) {
            // Opening the panel is motion enough.
            turn.before = turn.now.filter(|_| is_open);
            turn.side = if turn.before.is_some_and(|before| before as usize > tool as usize) { -1. } else { 1. };
            turn.done = Glide::from(if turn.before.is_some() { 0. } else { 1. });
            turn.now = Some(tool);
        }
        let done = turn.done.to(1., window, cx).clamp(0., 1.);
        let side = turn.side;
        if done == 1. {
            turn.before = None;
        }
        let before = turn.before;
        let mark =
            turn.tab.get().map(|(left, width)| [turn.mark[0].to(left, window, cx), turn.mark[1].to(width, window, cx)]);
        let row = turn.row.clone();
        let measure_row = canvas(move |bounds, _, _| row.set(bounds), |_, (), _, _| {});
        // Names only where there is room for all of them.
        let named = width >= 420.;
        let tabs = TOOLS.map(|(each, shortcut, icon, name)| {
            let chosen = each == tool;
            div()
                .id(name)
                .reachable(&theme)
                .h(px(26.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(8.))
                .cursor_pointer()
                .text_color(if chosen { theme.text } else { theme.muted })
                .relative()
                .when(chosen, |d| d.font_weight(FontWeight::MEDIUM))
                .when(chosen && mark.is_none(), |d| d.glass(Glass::Chosen, 9., &theme))
                .when(chosen, |d| {
                    let (tab, row, page) = (self.turn.tab.clone(), self.turn.row.clone(), cx.entity().downgrade());
                    let measure = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut gpui::App| {
                        let at = (f32::from(bounds.origin.x - row.get().origin.x), f32::from(bounds.size.width));
                        if tab.replace(Some(at)) != Some(at) {
                            window.on_next_frame(move |_, cx| drop(page.update(cx, |_, cx| cx.notify())));
                        }
                    };
                    d.child(canvas(measure, |_, (), _, _| {}).absolute().inset_0())
                })
                .hover(move |s| s.text_color(theme.text))
                .tooltip(ui::tip_of(crate::sidebar::tip(shortcut, cx)))
                .child(ui::icon(icon, &theme).size(px(14.)).when(chosen, |d| d.text_color(theme.text)))
                .when(named || chosen, |d| d.child(name))
                .on_click(cx.listener(move |this, _, window, cx| this.show_tool(each, window, cx)))
        });
        let full = self.panel_full;
        let head = div()
            .flex_none()
            .h(px(TITLE))
            .pl(px(7. + beside_buttons))
            .pr(px(4.))
            .flex()
            .items_center()
            .gap(px(2.))
            .text_size(px(12.5))
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(measure_row.absolute().inset_0())
                    .children(mark.map(|[left, width]| {
                        div().absolute().top_0().bottom_0().left(px(left)).w(px(width)).glass(Glass::Chosen, 9., &theme)
                    }))
                    .children(tabs),
            )
            .child(div().flex_1())
            .child(
                ui::icon_button("full-panel", if full { "shrink" } else { "grow" }, &theme)
                    .tooltip(ui::tip_of(if full { "Back beside the chat" } else { "Fill the window" }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.panel_full = !this.panel_full;
                        cx.notify();
                    })),
            )
            .child(
                ui::icon_button("close-panel", "close", &theme)
                    .on_click(cx.listener(|this, _, window, cx| this.close_panel(window, cx))),
            );
        if let Some(web) = self.browser.as_ref().and_then(|browser| browser.web()) {
            web.set_opacity(done);
        }
        let mut body = |tool| match tool {
            Tool::Changes => self.render_changes(theme, window, cx),
            Tool::Files => self.render_files(width, theme, cx),
            Tool::Browser => self.render_browser(theme, cx),
            Tool::Terminal => self.render_terminal(theme, cx),
        };
        let layer = |body, left: f32, opacity: f32| {
            div().absolute().top_0().left(px(left)).w_full().h_full().flex().flex_col().opacity(opacity).child(body)
        };
        // What leaves is gone halfway, so that the two are never read at once.
        let leaving = before.map(|tool| layer(body(tool), -side * TURN * done, (1. - 2. * done).max(0.)));
        let coming = layer(body(tool), side * TURN * (1. - done), done);
        div()
            .w(px(width))
            .h_full()
            .bg(theme.canvas)
            .flex()
            .flex_col()
            .when(!full, |d| d.border_l_1().border_color(theme.hairline))
            .text_size(px(13.))
            .text_color(theme.text)
            .child(head)
            .child(div().flex_1().min_h_0().relative().overflow_hidden().children(leaving).child(coming))
            .into_any_element()
    }

    pub fn render_panel_edge(&self, left: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let handle = div()
            .id("panel-edge")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(left - 4.))
            .w(px(8.))
            .occlude()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    if event.click_count == 2 {
                        this.resizing_panel = None;
                        Prefs::change(cx, |prefs| prefs.changes_width = WIDTH);
                    } else {
                        this.resizing_panel = Some(cx.global::<Prefs>().changes_width);
                    }
                }),
            );
        if self.resizing_panel.is_none() {
            return handle;
        }
        handle
            .left_0()
            .w_full()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                let right: Pixels = window.viewport_size().width - event.position.x;
                this.resizing_panel = Some(f32::from(right).clamp(NARROWEST, 1600.));
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(width) = this.resizing_panel.take() {
                        Prefs::change(cx, |prefs| prefs.changes_width = width);
                    }
                }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::fitting;

    #[test]
    fn the_page_keeps_its_room() {
        assert_eq!(fitting(440., 1000.), 440.);
        assert_eq!(fitting(900., 1000.), 580.);
        assert_eq!(fitting(440., 500.), 320.);
    }
}
