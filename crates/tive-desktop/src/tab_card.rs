//! The card that tells what is in a tab while the mouse rests on it.

use gpui::{Context, Render, Window, div, prelude::*, px};

use crate::blocks::Block;
use crate::glass::{Glass, Material as _};
use crate::theme::Theme;
use crate::ui;
use crate::workspace::Workspace;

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
}
