//! All agents at once, of every project: who needs the user, who works and on what, and
//! who is done. Questions can be answered right here.

use gpui::{AnyElement, ClickEvent, Context, FontWeight, SharedString, div, prelude::*, px};
use serde_json::json;
use tive_core::replica::{SessionRow, roster_of};

use crate::changes::counts;
use crate::computers::{Computers, own_name};
use crate::everywhere::Everywhere;
use crate::glass::{Glass, Material as _};
use crate::lang::tr;
use crate::palette::tidy_title;
use crate::sidebar::{ago, folder_of, project};
use crate::theme::{MONO, Theme};
use crate::ui::{self, Reachable as _};
use crate::workspace::Workspace;

/// Cards in one column; the list at the left has them all.
const MOST: usize = 60;

impl Workspace {
    pub fn render_roster(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let sessions = self.transcript.read(cx).replica.sessions.clone();
        // Those of the other computers too, as far as they can be reached without a question.
        let everywhere = cx.try_global::<Everywhere>();
        let there: Vec<_> = everywhere.into_iter().flat_map(|all| all.followed(&self.computer)).collect();
        let there: Vec<_> = there.into_iter().map(|(computer, row)| (computer.clone(), row.clone())).collect();
        let here = sessions.iter().map(|row| (None, row));
        let columns = roster_of(here.chain(there.iter().map(|(computer, row)| (Some(computer), row))));
        let is_empty = columns.iter().all(Vec::is_empty);
        let heads = [
            ("Needs you", theme.working, "Nobody waits for you"),
            ("Working", theme.accent, "Nobody works"),
            ("Done", theme.added, "All read"),
            ("Later", theme.faint, ""),
        ];
        let shown = columns.into_iter().zip(heads).enumerate();
        // Nobody needs to be told that nothing was put away.
        let shown = shown.filter(|(at, (rows, _))| *at < 3 || !rows.is_empty());
        let shown: Vec<_> = shown
            .map(|(at, (rows, (name, color, nothing)))| {
                let count = rows.len();
                let cards: Vec<_> = rows
                    .into_iter()
                    .take(MOST)
                    .map(|(computer, row)| self.render_roster_card(row, computer, at, theme, cx))
                    .collect();
                let head = div()
                    .flex_none()
                    .h(ui::row(34.))
                    .px(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(ui::dot(color))
                    .child(div().font_weight(FontWeight::MEDIUM).child(name))
                    .when(count > 0, |d| d.child(div().text_color(theme.faint).child(count.to_string())));
                let list = div()
                    .id(("roster-column", at))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .pb(px(20.))
                    .when(count == 0, |d| {
                        d.child(
                            div()
                                .px(px(4.))
                                .py(px(8.))
                                .text_size(ui::words(12.5))
                                .text_color(theme.faint)
                                .child(nothing),
                        )
                    })
                    .children(cards);
                div().flex_1().min_w(px(210.)).max_w(px(420.)).h_full().flex().flex_col().child(head).child(list)
            })
            .collect();
        let page = div()
            .id("roster")
            .size_full()
            .px_6()
            .flex()
            .flex_col()
            .text_size(ui::words(13.))
            .text_color(theme.text)
            .child(
                div()
                    .flex_none()
                    .pt_2()
                    .pb_3()
                    .text_size(ui::words(22.))
                    .line_height(ui::words(30.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("All agents")),
            );
        if is_empty {
            let nothing = div().flex_1().flex().items_center().justify_center().text_color(theme.muted);
            return page
                .child(nothing.child(tr("Nothing going on. What agents do in any project shows up here.")))
                .into_any_element();
        }
        page.child(
            div().id("roster-columns").flex_1().min_h_0().flex().gap(px(16.)).overflow_x_scroll().children(shown),
        )
        .into_any_element()
    }

    /// `there` is the computer it is on, if that is not the one looked at.
    fn render_roster_card(
        &self,
        row: &SessionRow,
        there: Option<&Option<String>>,
        column: usize,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sid = row.sid.clone();
        let id = |what: &str| SharedString::from(format!("roster {what} {sid}"));
        let when = match row.since {
            since if row.busy && since > 0 => ago(since as f64),
            _ => ago(row.mtime),
        };
        // Whoever started it says best what it is for.
        let sessions = &self.transcript.read(cx).replica.sessions;
        let by = row.by.as_ref().filter(|_| there.is_none()).and_then(|by| sessions.iter().find(|one| one.sid == *by));
        let place = match by {
            Some(by) => format!("for “{}”", tidy_title(by.title())),
            None => project(folder_of(row)).to_owned(),
        };
        let place = match there {
            Some(computer) => {
                let known = cx.global::<Computers>().find(computer.as_deref()).map(|one| one.name.clone());
                format!("{} · {place}", known.unwrap_or_else(own_name))
            }
            None => place,
        };
        let there = there.cloned();
        let asked = row.dialog.as_ref().filter(|_| row.blocked);
        let is_command = asked.is_some_and(|dialog| dialog.title.starts_with("Run this"));
        let says = match (column, asked) {
            (0, Some(dialog)) if !dialog.message.is_empty() => dialog.message.clone(),
            (0 | 1, _) => row.activity.clone(),
            _ => row.outcome.clone(),
        };
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(ui::agent_icon(&row.agent, &theme).size(px(14.)))
            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(tidy_title(row.title())))
            .when(column == 1, |d| d.child(ui::working("roster-works", &theme)));
        let foot = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(ui::words(12.))
            .text_color(theme.faint)
            .child(div().min_w_0().truncate().child(place))
            .child(div().flex_none().child(when))
            .child(div().flex_1())
            .children(row.changes.map(|sum| counts(sum.additions, sum.deletions, &theme)).unwrap_or_default());
        let answers = asked.filter(|dialog| dialog.method != "secret").map(|dialog| {
            let confirms = dialog.method == "confirm";
            let options = if confirms { ["Allow", "Deny"].map(str::to_owned).to_vec() } else { dialog.options.clone() };
            let buttons = options.into_iter().enumerate().map(|(at, option)| {
                let button = if at == 0 { ui::primary } else { ui::button };
                let mut answer = json!({"type": "ui_response", "sid": row.sid, "id": dialog.id});
                match confirms {
                    true => answer["confirmed"] = (at == 0).into(),
                    false => answer["value"] = option.clone().into(),
                }
                let there = there.clone();
                button(id(&format!("answer {at}")), option, &theme).on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    match &there {
                        None => this.request(answer.clone(), cx),
                        Some(computer) if cx.global::<Everywhere>().say(computer, answer.clone()) => {}
                        Some(_) => this.show_toast("That computer cannot be reached right now".into(), cx),
                    }
                }))
            });
            div().pt(px(2.)).flex().flex_wrap().gap(px(6.)).children(buttons.collect::<Vec<_>>())
        });
        let title = asked.map(|dialog| dialog.title.clone()).filter(|title| *title != says);
        let opens = row.sid.clone();
        div()
            .id(id("card"))
            .reachable(&theme)
            .aria_label(tidy_title(row.title()))
            .flex_none()
            .p(px(11.))
            .flex()
            .flex_col()
            .gap(px(7.))
            .glass(Glass::Card, 13., &theme)
            .cursor_pointer()
            .hover(move |s| s.bg(theme.hover))
            .child(head)
            .children(title.map(|title| div().text_color(theme.soft).child(title)))
            .when(!says.is_empty(), |d| {
                d.child(
                    div()
                        .max_h(px(if column == 0 { 110. } else { 38. }))
                        .overflow_hidden()
                        .text_size(ui::words(12.5))
                        .line_height(ui::words(18.))
                        .text_color(theme.muted)
                        .when(is_command, |d| d.font_family(MONO).text_size(ui::words(12.)))
                        .child(says),
                )
            })
            .children(answers)
            .child(foot)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if let Some(computer) = &there {
                    this.look_at_computer(computer.clone(), window, cx);
                    return this.want(opens.clone());
                }
                match event.modifiers().platform {
                    true => this.open_beside(Some(&opens), window, cx),
                    false => this.open(&opens, window, cx),
                }
            }))
            .into_any_element()
    }
}
