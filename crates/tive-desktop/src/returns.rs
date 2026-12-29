//! What comes back after a restart of the computer, in the settings: how much of
//! it, and for each terminal what will become of it and why.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};
use serde_json::json;

use crate::glass::{Glass, Material as _};
use crate::theme::Theme;
use crate::ui;
use crate::workspace::Workspace;

impl Workspace {
    pub fn render_returns(&self, theme: Theme, cx: &Context<Self>) -> Option<AnyElement> {
        // An older bridge does not say.
        let returns = self.transcript.read(cx).replica.returns.clone()?;
        let ways = [("All that may", "all"), ("Nothing by itself", "still"), ("Start empty", "none")];
        let ways = ways.into_iter().map(|(label, how)| {
            ui::tab(("returns", how.len()), label, returns.how == how, &theme)
                .when(returns.how == how, |d| d.glass(Glass::Chosen, 8., &theme).font_weight(FontWeight::MEDIUM))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.request(json!({"type": "returns_set", "how": how}), cx);
                }))
        });
        let agents = returns.agents;
        let about = match &*returns.how {
            "still" => "Everything is there with what it had said, and a shell starts once you look at it",
            "none" => "Terminals are gone then. Chats, pages and tabs stay",
            _ => "Shells where they were, and programs that say how they start again",
        };
        let mut rows = vec![
            ui::setting(
                "What comes back",
                Some(about.into()),
                div().flex_none().p(px(2.)).flex().glass(Glass::Card, 10., &theme).children(ways),
                &theme,
            )
            .into_any_element(),
        ];
        if returns.how == "all" {
            rows.push(
                ui::setting(
                    "Agents in terminals go on",
                    Some("Claude Code, Codex, OpenCode and Pi, in the same conversation".into()),
                    ui::toggle("returns-agents", agents, &theme).aria_label("Agents as well").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.request(json!({"type": "returns_set", "agents": !agents}), cx);
                        },
                    )),
                    &theme,
                )
                .into_any_element(),
            );
            let add = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                this.show_palette(crate::palette::Kind::ReturnsAdd, window, cx);
            });
            rows.push(
                ui::setting(
                    "Commands that may start again",
                    Some("If one ran in a terminal, word for word. Only in folders you trust".into()),
                    ui::button("returns-add", "Add…", &theme).on_click(add),
                    &theme,
                )
                .into_any_element(),
            );
            for (ix, line) in returns.programs.iter().enumerate() {
                let left: Vec<_> = returns.programs.iter().filter(|one| *one != line).cloned().collect();
                let remove = ui::button(("returns-remove", ix), "Remove", &theme).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.request(json!({"type": "returns_set", "programs": left}), cx);
                    },
                ));
                let icon = ui::icon("terminal", &theme);
                rows.push(crate::settings::row(
                    icon,
                    line.clone(),
                    String::new(),
                    remove.into_any_element(),
                    false,
                    theme,
                ));
            }
        }
        let known: Vec<_> = returns
            .terminals
            .iter()
            .map(|one| {
                let what = match &*one.comes {
                    "program" => one.command.clone().unwrap_or_default(),
                    "shell" => "A new shell".into(),
                    "text" => "Only its text".into(),
                    _ => "Nothing".into(),
                };
                let folder = one.folder.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default();
                let color = if one.comes == "program" { theme.added } else { theme.faint };
                let what =
                    div().max_w(px(260.)).truncate().text_size(ui::words(12.5)).text_color(theme.muted).child(what);
                crate::settings::row(
                    ui::icon("terminal", &theme).text_color(color),
                    format!("{} in {folder}", one.name),
                    one.why.clone(),
                    what.into_any_element(),
                    one.comes == "program",
                    theme,
                )
            })
            .collect();
        Some(
            div()
                .child(ui::section("After a restart of the computer", &theme))
                .child(ui::card(rows, &theme))
                .when(!known.is_empty(), |d| {
                    d.child(ui::section("If it were now", &theme)).child(ui::card(known, &theme))
                })
                .into_any_element(),
        )
    }
}
