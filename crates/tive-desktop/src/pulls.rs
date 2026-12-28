//! The pull request of the branch, as one page of the Changes tool: how it
//! stands, its checks, what was said about it, and merging it.

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};
use serde_json::json;
use tive_core::replica::{Check, Comment, DEVICE, Pull};

use crate::changes::{Changes, counts};
use crate::glass::{Glass, Material as _};
use crate::theme::{MONO, Theme};
use crate::ui;
use crate::workspace::Workspace;

/// While checks run, it is asked again after so long.
const AGAIN: std::time::Duration = std::time::Duration::from_secs(20);

fn mark(state: &str, theme: &Theme) -> AnyElement {
    let (icon, color) = match state {
        "failed" => ("close", theme.removed),
        "running" => return ui::working("check-runs", theme).into_any_element(),
        "passed" => ("check", theme.added),
        _ => ("minimize", theme.faint),
    };
    ui::icon(icon, theme).size(px(12.)).text_color(color).into_any_element()
}

impl Workspace {
    fn changes_here(&mut self) -> Option<&mut Changes> {
        self.changes.as_mut()
    }

    pub fn show_pull(&mut self, cx: &mut Context<Self>) {
        let Some(changes) = self.changes_here() else { return };
        changes.pulls = true;
        changes.confirming = None;
        self.ask_pull(cx);
        cx.notify();
    }

    fn ask_pull(&mut self, cx: &mut Context<Self>) {
        if let Some(changes) = self.changes_here() {
            changes.pull_loading = true;
        }
        self.command("pull", json!({}), cx);
    }

    /// Asks again while it is looked at and something still runs.
    pub fn watch_pull(&mut self, cx: &mut Context<Self>) {
        let Some(changes) = self.changes_here() else { return };
        let sid = changes.sid.clone();
        if !changes.pull.as_ref().is_some_and(|pull| pull.running > 0) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AGAIN).await;
            this.update(cx, |this, cx| {
                let shown = this.shows_tool(crate::panel::Tool::Changes);
                let is_same = this.changes_here().is_some_and(|c| c.pulls && c.sid == sid && !c.pull_loading);
                if shown && is_same {
                    this.ask_pull(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn pull_task(&mut self, about: &'static str, cx: &mut Context<Self>) {
        let Some(pull) = self.changes_here().and_then(|changes| changes.pull.clone()) else { return };
        self.command("pull_task", json!({"about": about, "pull": pull, "from": DEVICE}), cx);
        self.show_toast("Handed to the agent".into(), cx);
    }

    pub fn render_pull(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(changes) = &self.changes else { return div().into_any_element() };
        let Some(pull) = &changes.pull else { return self.render_no_pull(theme, cx) };
        let agent = self.transcript.read(cx).replica.current_agent().map_or("the agent", |a| &a.name).to_owned();
        let url = pull.url.clone();
        let (state, color) = match &*pull.state {
            "merged" => ("Merged", theme.accent),
            "closed" => ("Closed", theme.removed),
            "draft" => ("Draft", theme.muted),
            _ => ("Open", theme.added),
        };
        let head = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .child(pull.title.clone()),
                    )
                    .child(
                        ui::icon_button("pull-open", "open", &theme)
                            .size(px(26.))
                            .tooltip(ui::tip_of("Open it on GitHub"))
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(7.))
                    .text_size(px(12.5))
                    .text_color(theme.muted)
                    .child(ui::dot(color))
                    .child(div().text_color(theme.soft).child(format!("{state} · #{}", pull.number)))
                    .child(div().min_w_0().truncate().child(format!("{} into {}", pull.head, pull.base)))
                    .children(counts(pull.additions, pull.deletions, &theme)),
            );
        let is_open = matches!(&*pull.state, "open" | "draft");
        let checks = (!pull.checks.is_empty()).then(|| {
            let rows = pull.checks.iter().enumerate().map(|(ix, check)| render_check(ix, check, &theme));
            section("Checks", pull.checks_say(), &theme).children(rows.collect::<Vec<_>>()).when(
                is_open && pull.failed > 0,
                |d| {
                    d.child(
                        div().mt(px(8.)).child(
                            ui::primary("pull-checks", format!("Let {agent} fix it"), &theme)
                                .justify_center()
                                .on_click(cx.listener(|this, _, _, cx| this.pull_task("checks", cx))),
                        ),
                    )
                },
            )
        });
        let comments = pull.comments.iter().enumerate().map(|(ix, one)| render_comment(ix, one, &theme));
        let talk = section("Review", pull.review_says().to_owned(), &theme)
            .when(pull.earlier > 0, |d| {
                let more = format!("{} earlier comments are on GitHub", pull.earlier);
                d.child(div().py(px(4.)).text_size(px(12.)).text_color(theme.faint).child(more))
            })
            .children(comments.collect::<Vec<_>>())
            .when(is_open && !pull.comments.is_empty(), |d| {
                d.child(
                    div().mt(px(8.)).child(
                        ui::button("pull-comments", format!("Let {agent} go through them"), &theme)
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| this.pull_task("comments", cx))),
                    ),
                )
            });
        let watches = self.transcript.read(cx).replica.meta.watches_pull;
        let watch = is_open.then(|| {
            let what = format!("{agent} fixes checks that fail, looks at what your team says, and resolves conflicts");
            let toggle = ui::toggle("pull-watch", watches, &theme).on_click(cx.listener(move |this, _, _, cx| {
                this.command("pull_watch", json!({"on": !watches}), cx);
            }));
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .py(px(10.))
                .glass(Glass::Card, 12., &theme)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.text).child("Keep an eye on it"))
                        .child(div().text_size(px(12.)).text_color(theme.muted).child(what)),
                )
                .child(toggle)
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("pull")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(16.))
                    .pt(px(12.))
                    .pb(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(head)
                    .children(watch)
                    .children(checks)
                    .child(talk),
            )
            .children(is_open.then(|| self.render_merge(pull, &agent, theme, cx)))
            .into_any_element()
    }

    fn render_merge(&self, pull: &Pull, agent: &str, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let changes = self.changes.as_ref();
        let (working, sure) = changes.map_or((false, false), |c| (c.working, c.confirming.as_deref() == Some("merge")));
        let number = pull.number;
        let label = match (working, sure) {
            (true, _) => "Merging…".to_owned(),
            (_, true) => format!("Click again to merge into {}", pull.base),
            _ => format!("Merge into {}", pull.base),
        };
        let can = pull.blocks.is_none() && !working;
        let button = ui::primary("pull-merge", label, &theme).when(!can, |d| d.opacity(0.45)).when(can, |d| {
            d.on_click(cx.listener(move |this, _, _, cx| {
                let Some(changes) = this.changes_here() else { return };
                if changes.confirming.as_deref() != Some("merge") {
                    changes.confirming = Some("merge".into());
                    return cx.notify();
                }
                (changes.confirming, changes.working) = (None, true);
                this.command("pull_merge", json!({"number": number}), cx);
                cx.notify();
            }))
        });
        div()
            .flex_none()
            .px(px(12.))
            .py(px(10.))
            .border_t_1()
            .border_color(theme.hairline)
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(12.5))
            .text_color(theme.muted)
            .child(div().flex_1().min_w_0().truncate().children(pull.blocks.clone()))
            .when(pull.conflicts, |d| {
                d.child(
                    ui::button("pull-conflicts", format!("Let {agent} resolve it"), &theme)
                        .on_click(cx.listener(|this, _, _, cx| this.pull_task("conflicts", cx))),
                )
            })
            .child(button)
            .into_any_element()
    }

    fn render_no_pull(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let middle = div().flex_1().flex().flex_col().items_center().justify_center().gap(px(6.)).px_6().text_center();
        let Some(changes) = &self.changes else { return middle.into_any_element() };
        if changes.pull_loading {
            return middle.child(ui::working("pull-loading", &theme)).into_any_element();
        }
        let (title, detail) = match &changes.pull_problem {
            Some(why) => ("Cannot ask GitHub", why.clone()),
            None if changes.standing.branch == changes.standing.default_branch => {
                ("No pull request", "One is made from a branch. Commit to a new one to start it".to_owned())
            }
            None => ("No pull request yet", "Commit and push this branch, and create one below".to_owned()),
        };
        let can = changes.pull_problem.is_none() && changes.can_propose();
        middle
            .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.soft).child(title))
            .child(div().text_size(px(12.5)).text_color(theme.faint).child(detail))
            .when(can, |d| {
                d.child(
                    div().mt(px(8.)).child(
                        ui::primary("pull-create", "Create pull request", &theme)
                            .on_click(cx.listener(|this, _, _, cx| this.pull_request(cx))),
                    ),
                )
            })
            .into_any_element()
    }
}

fn section(title: &'static str, says: String, theme: &Theme) -> gpui::Div {
    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .pb(px(4.))
        .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.text).child(title))
        .child(div().text_size(px(12.)).text_color(theme.muted).child(says));
    div().flex().flex_col().child(head)
}

fn render_check(ix: usize, check: &Check, theme: &Theme) -> AnyElement {
    let hover = theme.hover;
    let of = check.of.as_ref().map(|of| div().flex_none().text_color(theme.faint).child(of.clone()));
    let row = div()
        .id(("check", ix))
        .h(px(28.))
        .mx(px(-8.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(9.))
        .rounded(px(7.))
        .text_size(px(12.5))
        .text_color(if check.state == "failed" { theme.text } else { theme.soft })
        .child(div().w(px(20.)).flex_none().flex().justify_center().child(mark(&check.state, theme)))
        .child(div().flex_1().min_w_0().truncate().child(check.name.clone()))
        .children(of);
    let url = check.url.clone().filter(|url| url.starts_with("https://"));
    let row = row.when_some(url, |d, url| {
        d.cursor_pointer().hover(move |s| s.bg(hover)).on_click(move |_, _, cx| cx.open_url(&url))
    });
    row.into_any_element()
}

fn render_comment(ix: usize, one: &Comment, theme: &Theme) -> AnyElement {
    let place = one.path.as_ref().map(|path| match one.line {
        Some(line) => format!("{path}:{line}"),
        None => path.clone(),
    });
    let ago = one.at.map(|at| crate::sidebar::ago(at as f64));
    // The first lines say what it is about; all of it is on GitHub, and goes to the agent.
    let text = one.text.lines().filter(|line| !line.trim().is_empty()).take(6).collect::<Vec<_>>().join("\n");
    let url = one.url.clone().filter(|url| url.starts_with("https://"));
    div()
        .id(SharedString::from(format!("comment {ix}")))
        .mt(px(6.))
        .p(px(11.))
        .glass(Glass::Card, 11., theme)
        .flex()
        .flex_col()
        .gap(px(4.))
        .text_size(px(12.5))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.text).child(one.by.clone()))
                .children(place.map(|place| {
                    let line = div().min_w_0().truncate().font_family(MONO).text_size(px(11.));
                    line.text_color(theme.muted).child(place)
                }))
                .child(div().flex_1())
                .children(ago.map(|ago| div().flex_none().text_color(theme.faint).child(ago))),
        )
        .child(div().text_color(theme.soft).child(text))
        .when_some(url, |d, url| d.cursor_pointer().on_click(move |_, _, cx| cx.open_url(&url)))
        .into_any_element()
}
