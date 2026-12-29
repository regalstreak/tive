//! All tabs of the project at once, each as small as fits and as it is right now:
//! terminals go on being drawn, only smaller, and none of them gets another size.
//! Also the card that tells what is in a tab while the mouse rests on it.

use gpui::{
    AnimationExt as _, Context, FontWeight, Keystroke, ObjectFit, Render, SharedString, Window, div, img, prelude::*,
    px,
};
use tive_core::layout::{Placed, Rect};
use tive_proto::Role;

use crate::blocks::Block;
use crate::glass::{Glass, Material as _};
use crate::motion;
use crate::panel::{Tool, placed};
use crate::prefs::Prefs;
use crate::theme::Theme;
use crate::ui;
use crate::workspace::{Page, RADIUS, Workspace};

/// Between the small tabs, and what is below each.
const APART: f32 = 26.;
const NAME: f32 = 30.;
/// No picture is larger than so much of the page.
const LARGEST: f32 = 0.62;

/// How many are beside each other, and how large each is, so that all fit and are as large as can be.
fn grid(count: usize, room: (f32, f32)) -> (usize, f32) {
    let shape = room.1 / room.0.max(1.);
    let fits = |columns: usize| {
        let rows = count.div_ceil(columns);
        let wide = (room.0 - APART * (columns as f32 + 1.)) / columns as f32;
        let tall = (room.1 - APART * (rows as f32 + 1.)) / rows as f32 - NAME;
        (columns, (wide / room.0).min(tall / shape / room.0).clamp(0.05, LARGEST))
    };
    (1..=count.max(1)).map(fits).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((1, LARGEST))
}

/// What a tab says of itself while the mouse rests on it.
struct Card(Vec<CardLine>);

#[derive(Clone)]
struct CardLine {
    icon: &'static str,
    name: String,
    about: String,
    state: String,
}

impl Render for Card {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(window.appearance());
        let lines = self.0.iter().map(|line| {
            let mark = match &*line.state {
                "working" => Some(theme.accent),
                "waiting" => Some(theme.working),
                "failed" => Some(theme.removed),
                "done" => Some(theme.added),
                _ => None,
            };
            div()
                .flex()
                .items_center()
                .gap(px(9.))
                .child(ui::icon(line.icon, &theme).size(px(14.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().text_color(theme.text).child(line.name.clone()))
                        .when(!line.about.is_empty(), |d| {
                            d.child(
                                div()
                                    .truncate()
                                    .text_size(ui::words(11.5))
                                    .text_color(theme.muted)
                                    .child(line.about.clone()),
                            )
                        }),
                )
                .children(mark.map(ui::dot))
        });
        div()
            .w(px(290.))
            .px(px(13.))
            .py(px(10.))
            .flex()
            .flex_col()
            .gap(px(9.))
            .glass(Glass::Menu, 12., &theme)
            .font_family(crate::theme::SANS)
            .text_size(ui::words(12.5))
            .line_height(ui::words(17.))
            .children(lines)
    }
}

impl Workspace {
    /// What is in a tab, for the card.
    pub fn tab_card(
        &self,
        at: usize,
        cx: &Context<Self>,
    ) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + use<> {
        let replica = &self.transcript.read(cx).replica;
        let blocks = self.blocks.layout.tabs().get(at).map(|tab| tab.blocks()).unwrap_or_default();
        let lines = blocks.iter().take(8).map(|id| {
            let (name, icon) = self.name_of(id, cx);
            let mut line = CardLine { icon, name, about: String::new(), state: String::new() };
            match Block::parse(id) {
                Some(Block::Shell(id)) => {
                    if let Some(shell) = replica.terminals.iter().find(|shell| shell.id == id) {
                        let folder = shell.at.as_deref().unwrap_or(&shell.folder);
                        let ports = shell.ports.iter().map(|port| format!("port {port}"));
                        let runs = shell.job.as_ref().map(|job| job.command.clone()).filter(|runs| *runs != line.name);
                        let says = shell.says.as_ref().and_then(|says| says.message.clone());
                        let parts = says.into_iter().chain(runs).chain(ports);
                        let folder = crate::palette::folder_name(folder).to_owned();
                        line.about = parts.chain([folder]).collect::<Vec<_>>().join(" · ");
                        line.state = shell.says.as_ref().map(|says| says.stand.clone()).unwrap_or_default();
                        if let Some(job) = shell.job.as_ref().filter(|_| line.state.is_empty()) {
                            let ended = if job.code == Some(0) { "done" } else { "failed" };
                            line.state = if job.has_ended { ended } else { "working" }.into();
                        }
                    }
                }
                Some(Block::Chat(_)) => {
                    let row = replica.sessions.iter().find(|row| Some(&row.sid) == replica.open.as_ref());
                    if let Some(row) = row {
                        line.about = row.activity.clone();
                        line.state = match () {
                            () if row.blocked => "waiting",
                            () if row.busy => "working",
                            () => "",
                        }
                        .into();
                    }
                }
                Some(Block::Page(page)) => {
                    let known = replica.board.by_id(&page);
                    line.about = known.and_then(|card| card.address.clone()).unwrap_or_default();
                }
                _ => {}
            }
            line
        });
        let lines: Vec<_> = lines.collect();
        move |_, cx| {
            let lines = lines.clone();
            cx.new(|_| Card(lines)).into()
        }
    }

    pub fn toggle_overview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.overview {
            Some(_) => self.leave_overview(None, window, cx),
            None => {
                self.page = Page::Chat;
                self.palette = None;
                self.overview = Some(self.blocks.layout.active());
                self.composer.iter().for_each(|composer| composer.blur());
                window.focus(&self.focus, cx);
                cx.notify();
            }
        }
    }

    /// Back to where one was, or to the tab that was chosen.
    pub fn leave_overview(&mut self, to: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if self.overview.take().is_none() {
            return;
        }
        self.whole_terminals(cx);
        self.stop_glancing();
        match to {
            Some(at) if at >= self.blocks.layout.tabs().len() => {
                self.act_on_block(crate::keys::BlockAction::AddTab, window, cx)
            }
            Some(at) => self.show_tab(at, window, cx),
            None => self.focus_main(window, cx),
        }
        cx.notify();
    }

    /// While all tabs are shown, the keys go through them.
    pub fn key_of_overview(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.overview else { return };
        let held = key.modifiers;
        if held.platform || held.control || held.alt {
            return;
        }
        cx.stop_propagation();
        // With the place for a new one at the end.
        let count = self.blocks.layout.tabs().len() + 1;
        let room = self.blocks.room();
        let (columns, _) = grid(count, (room.w, room.h));
        let to = match &*key.key {
            "escape" => return self.leave_overview(None, window, cx),
            "enter" | "space" => return self.leave_overview(Some(at), window, cx),
            "right" | "tab" if !held.shift => (at + 1) % count,
            "left" | "tab" => (at + count - 1) % count,
            "down" => (at + columns).min(count - 1),
            "up" => at.saturating_sub(columns),
            digit => match digit.parse::<usize>() {
                Ok(number @ 1..=9) if number < count => return self.leave_overview(Some(number - 1), window, cx),
                _ => at,
            },
        };
        self.overview = Some(to);
        let name = if to + 1 == count { "New tab".into() } else { self.tab_name(to, cx) };
        crate::mac::announce(&name);
        cx.notify();
    }

    pub fn render_overview(
        &mut self,
        theme: Theme,
        room: Rect,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let chosen = self.overview?;
        let count = self.blocks.layout.tabs().len();
        let (columns, small) = grid(count + 1, (room.w, room.h));
        let (wide, tall) = (room.w * small, room.h * small);
        for id in self.blocks.layout.blocks() {
            if let Some(Block::Shell(shell)) = Block::parse(&id) {
                self.glance_at_terminal(&shell, small, window, cx);
            }
        }
        let tiles = (0..=count).map(|at| {
            let is_new = at == count;
            let inside: Vec<_> = if is_new {
                let plus = div().absolute().inset_0().flex().items_center().justify_center();
                vec![plus.child(ui::icon("plus", &theme).size(px(26.))).into_any_element()]
            } else {
                let stacks = self.blocks.layout.places_of(at, Rect::new(0., 0., room.w, room.h));
                stacks.into_iter().map(|stack| self.render_small(&stack, small, theme, cx)).collect()
            };
            let name = if is_new { "New tab".to_owned() } else { self.tab_name(at, cx) };
            let is_chosen = at == chosen;
            div()
                .id(("small-tab", at))
                .role(gpui::Role::Tab)
                .aria_selected(is_chosen)
                .aria_label(name.clone())
                .w(px(wide))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| this.leave_overview(Some(at), window, cx)))
                .on_hover(cx.listener(move |this, is_over: &bool, _, cx| {
                    if *is_over && this.overview.is_some() {
                        this.overview = Some(at);
                        cx.notify();
                    }
                }))
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(tall))
                        .rounded(px(RADIUS))
                        .overflow_hidden()
                        .bg(if is_new { theme.code } else { theme.canvas })
                        .border_2()
                        .border_color(if is_chosen { theme.accent } else { theme.hairline })
                        .children(inside),
                )
                .child(
                    div()
                        .h(px(NAME))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(ui::words(12.5))
                        .text_color(if is_chosen { theme.text } else { theme.muted })
                        .child(div().truncate().child(name)),
                )
        });
        let tiles: Vec<_> = tiles.collect();
        // A row is as wide as its pictures, so that the last one begins where the others do.
        let list = div()
            .w(px(columns as f32 * (wide + APART)))
            .flex()
            .flex_wrap()
            .gap(px(APART))
            .children(tiles)
            .with_animation("overview", motion::fade(), |d, t| d.opacity(t));
        let page = placed(room).id("overview").flex().items_center().justify_center().bg(theme.frame.alpha(1.));
        let leave = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, window, cx| {
            // Beside the pictures. One of them has left already.
            this.leave_overview(None, window, cx);
        });
        Some(page.on_click(leave).child(list).into_any_element())
    }

    /// One block of a small tab: what it shows, as far as that can be drawn small.
    fn render_small(&self, stack: &Placed, small: f32, theme: Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Rect { x, y, w, h } = stack.bounds;
        let at = placed(Rect::new(x * small, y * small, (w * small - 1.).max(0.), (h * small - 1.).max(0.)));
        let text = (cx.global::<Prefs>().text_size * small).max(3.);
        let (name, icon) = self.name_of(stack.shown(), cx);
        let block = Block::parse(stack.shown());
        let head = div()
            .flex_none()
            .h(px(crate::blocks::HEAD * small))
            .px(px(12. * small))
            .flex()
            .items_center()
            .gap(px(6. * small))
            .child(ui::icon(icon, &theme).size(px(14. * small)))
            .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(SharedString::from(name.clone())));
        let body = div().flex_1().min_h_0().relative().overflow_hidden();
        let body = match &block {
            Some(Block::Shell(shell)) => body.children(self.shell_of(shell)),
            Some(Block::Chat(column)) => {
                let transcript = self.columns.iter().find(|one| one.id == *column).map(|one| one.transcript.clone());
                let messages = transcript.map(|t| {
                    let messages = &t.read(cx).replica.messages;
                    let said = messages.iter().rev().filter(|m| m.role != Role::Tool && !m.text.trim().is_empty());
                    let mut said: Vec<_> = said.take(6).map(|m| (m.role == Role::User, m.text.clone())).collect();
                    said.reverse();
                    said
                });
                let said = messages.unwrap_or_default().into_iter().map(|(is_user, text)| {
                    let text: String = text.chars().take(1200).collect();
                    let line = div().w_full().flex().when(is_user, |d| d.justify_end());
                    line.child(
                        div()
                            .max_w(gpui::relative(if is_user { 0.8 } else { 1. }))
                            .when(is_user, |d| d.p(px(10. * small)).rounded(px(12. * small)).bg(theme.active))
                            .child(text),
                    )
                });
                // The end of it is what one knows it by.
                body.child(
                    div()
                        .absolute()
                        .bottom(px(70. * small))
                        .left(px(((w - 720.) / 2.).max(24.) * small))
                        .right(px(((w - 720.) / 2.).max(24.) * small))
                        .flex()
                        .flex_col()
                        .gap(px(14. * small))
                        .text_color(theme.soft)
                        .children(said),
                )
            }
            Some(Block::Page(page)) => match self.still_of(page) {
                Some(picture) => body.child(img(picture).size_full().object_fit(ObjectFit::Cover)),
                None => body.child(large_icon("globe", small, &theme)),
            },
            Some(Block::Tool(Tool::Browser)) => match self.still_of_browser() {
                Some(picture) => body.child(img(picture).size_full().object_fit(ObjectFit::Cover)),
                None => body.child(large_icon(icon, small, &theme)),
            },
            _ => body.child(large_icon(icon, small, &theme)),
        };
        at.flex()
            .flex_col()
            .overflow_hidden()
            .bg(theme.canvas)
            .border_r_1()
            .border_b_1()
            .border_color(theme.hairline)
            .text_size(px(text))
            .line_height(px(text * 1.5))
            .text_color(theme.text)
            .child(head)
            .child(body)
            .into_any_element()
    }
}

fn large_icon(icon: &'static str, small: f32, theme: &Theme) -> gpui::Div {
    let icon = ui::icon(icon, theme).size(px(64. * small)).text_color(theme.faint);
    div().absolute().inset_0().flex().items_center().justify_center().child(icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_tabs_fit_and_are_as_large_as_can_be() {
        let room = (1000., 700.);
        for count in 1..=30 {
            let (columns, small) = grid(count, room);
            let rows = count.div_ceil(columns) as f32;
            assert!(columns as f32 * (room.0 * small + APART) + APART <= room.0 + 1., "{count} are too wide");
            assert!(rows * (room.1 * small + NAME + APART) + APART <= room.1 + 1., "{count} are too tall");
        }
        assert_eq!(grid(4, room).0, 2);
        assert!(grid(2, (1000., 300.)).0 == 2 && grid(2, (300., 1000.)).0 == 1);
    }
}
