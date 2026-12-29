//! The pull request of the branch, as one page of the Changes tool: how it
//! stands, its checks, what was said about it, and merging it.

use std::time::{Duration, Instant};

use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div, prelude::*, px};
use serde_json::json;
use tive_core::layout::{Side, Spot};
use tive_core::replica::{Check, Comment, DEVICE, Pull, PullRow};

use crate::blocks::Block;
use crate::changes::{Changes, counts};
use crate::glass::{Glass, Material as _};
use crate::lang::tr;
use crate::theme::{MONO, Theme};
use crate::ui::{self, Hinted as _};
use crate::workspace::{Page, Workspace};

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
        (changes.pulls, changes.pull_other) = (true, None);
        changes.confirming = None;
        self.ask_pull(cx);
        self.command("pulls", json!({}), cx);
        cx.notify();
    }

    /// In a block of its own it is there without a click, and as new as a minute.
    pub fn refresh_pull(&mut self, cx: &mut Context<Self>) {
        let is_old = |at: Option<Instant>| at.is_none_or(|at| at.elapsed() > Duration::from_secs(60));
        if self.changes_here().is_some_and(|changes| changes.sid.is_some() && is_old(changes.pull_at)) {
            self.ask_pull(cx);
            self.command("pulls", json!({}), cx);
        }
    }

    pub fn has_pull_block(&self) -> bool {
        self.blocks.layout.tab().has(&Block::Pull.id())
    }

    pub fn show_pull_block(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Chat;
        let id = Block::Pull.id();
        match self.has_pull_block() {
            true => self.close_block(&id, window, cx),
            false => {
                let chat = Block::Chat(self.active).id();
                self.blocks.layout.place(&id, &Spot::Beside(chat, Side::Right));
                self.keep_layout(cx);
                self.tools_shown(window, cx);
                cx.notify();
            }
        }
    }

    fn ask_pull(&mut self, cx: &mut Context<Self>) {
        let Some(changes) = self.changes_here() else { return };
        (changes.pull_loading, changes.pull_at) = (true, Some(Instant::now()));
        let number = changes.pull_other;
        self.command("pull", json!({"number": number}), cx);
    }

    /// Looks at another one than that of the branch, or at that again.
    fn look_at_pull(&mut self, number: Option<u64>, cx: &mut Context<Self>) {
        let Some(changes) = self.changes_here() else { return };
        (changes.pull_other, changes.pull, changes.pull_problem, changes.confirming) = (number, None, None, None);
        self.ask_pull(cx);
        cx.notify();
    }

    /// What the user says about it, on GitHub and as themselves.
    fn review_pull(&mut self, number: u64, verdict: &'static str, cx: &mut Context<Self>) {
        let Some(changes) = self.changes_here().filter(|changes| !changes.working) else { return };
        // It is for everyone to see, so once more.
        if changes.confirming.as_deref() != Some(verdict) {
            changes.confirming = Some(verdict.into());
            return cx.notify();
        }
        (changes.confirming, changes.working) = (None, true);
        let (text, asked) = (changes.pull_words.read(cx).text().to_owned(), changes.pull_other);
        self.command("pull_review", json!({"number": number, "asked": asked, "verdict": verdict, "text": text}), cx);
        cx.notify();
    }

    /// The other open ones of the project.
    fn render_pull_rows(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let changes = self.changes.as_ref()?;
        let shown = changes.pull.as_ref().map(|pull| pull.number);
        let rows: Vec<_> = changes.pull_rows.iter().filter(|row| Some(row.number) != shown).collect();
        if rows.is_empty() {
            return None;
        }
        let says = if rows.len() == 1 { "1 open".to_owned() } else { format!("{} open", rows.len()) };
        let rows = rows.into_iter().map(|row| {
            let number = row.number;
            render_row(row, &theme).on_click(cx.listener(move |this, _, _, cx| this.look_at_pull(Some(number), cx)))
        });
        Some(section("Others", says, &theme).children(rows.collect::<Vec<_>>()).into_any_element())
    }

    fn render_review(&self, pull: &Pull, agent: &str, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let changes = self.changes.as_ref()?;
        let sure = |verdict: &str| changes.confirming.as_deref() == Some(verdict);
        let number = pull.number;
        let button = |verdict: &'static str, label: &'static str| {
            let label = if sure(verdict) { "Click again to post it" } else { label };
            ui::button(verdict, label, &theme)
                .when(changes.working, |d| d.opacity(0.5))
                .on_click(cx.listener(move |this, _, _, cx| this.review_pull(number, verdict, cx)))
        };
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(button("approve", "Approve"))
            .child(button("changes", "Ask for changes"))
            .child(button("comment", "Comment"));
        let asks = ui::button("pull-review", format!("Have {agent} look at it"), &theme)
            .on_click(cx.listener(|this, _, _, cx| this.pull_task("review", cx)));
        let field = ui::field(&changes.pull_words, &theme);
        let page = section("Your review", String::new(), &theme).gap(px(8.)).child(field).child(buttons);
        Some(page.child(div().flex().child(asks)).into_any_element())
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
                let own = this.has_pull_block();
                let shown = own || this.shows_tool(crate::panel::Tool::Changes);
                let is_same = this.changes_here().is_some_and(|c| (own || c.pulls) && c.sid == sid && !c.pull_loading);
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
        // The agent works on another branch, so what is wrong with this one is not for it to fix.
        let is_own = changes.pull_other.is_none();
        let back = (!is_own).then(|| {
            ui::icon_button("pull-back", "back", &theme)
                .size(px(26.))
                .hint("That of this branch")
                .on_click(cx.listener(|this, _, _, cx| this.look_at_pull(None, cx)))
        });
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
                    .children(back)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(ui::words(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .child(pull.title.clone()),
                    )
                    .child(
                        ui::icon_button("pull-open", "open", &theme)
                            .size(px(26.))
                            .hint("Open it on GitHub")
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(7.))
                    .text_size(ui::words(12.5))
                    .text_color(theme.muted)
                    .child(ui::dot(color))
                    .child(div().text_color(theme.soft).child(format!("{state} · #{}", pull.number)))
                    .child(div().min_w_0().truncate().child(tr(format!("{} into {}", pull.head, pull.base))))
                    .children(counts(pull.additions, pull.deletions, &theme)),
            );
        let is_open = matches!(&*pull.state, "open" | "draft");
        let checks = (!pull.checks.is_empty()).then(|| {
            let rows = pull.checks.iter().enumerate().map(|(ix, check)| render_check(ix, check, &theme));
            section("Checks", pull.checks_say(), &theme).children(rows.collect::<Vec<_>>()).when(
                is_open && is_own && pull.failed > 0,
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
                d.child(div().py(px(4.)).text_size(ui::words(12.)).text_color(theme.faint).child(more))
            })
            .children(comments.collect::<Vec<_>>())
            .when(is_open && is_own && !pull.comments.is_empty(), |d| {
                d.child(
                    div().mt(px(8.)).child(
                        ui::button("pull-comments", format!("Let {agent} go through them"), &theme)
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| this.pull_task("comments", cx))),
                    ),
                )
            });
        let watches = self.transcript.read(cx).replica.meta.watches_pull;
        let review = is_open.then(|| self.render_review(pull, &agent, theme, cx)).flatten();
        let others = self.render_pull_rows(theme, cx);
        let watch = (is_open && is_own).then(|| {
            let what = format!("{agent} fixes checks that fail, looks at what your team says, and resolves conflicts");
            let toggle = ui::toggle("pull-watch", watches, &theme).aria_label("Watch this pull request").on_click(
                cx.listener(move |this, _, _, cx| {
                    this.command("pull_watch", json!({"on": !watches}), cx);
                }),
            );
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
                        .child(
                            div().font_weight(FontWeight::MEDIUM).text_color(theme.text).child(tr("Keep an eye on it")),
                        )
                        .child(div().text_size(ui::words(12.)).text_color(theme.muted).child(what)),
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
                    .child(talk)
                    .children(review)
                    .children(others),
            )
            .children(is_open.then(|| self.render_merge(pull, &agent, theme, cx)))
            .into_any_element()
    }

    fn render_merge(&self, pull: &Pull, agent: &str, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let changes = self.changes.as_ref();
        let (working, sure) = changes.map_or((false, false), |c| (c.working, c.confirming.as_deref() == Some("merge")));
        let (number, commit) = (pull.number, pull.commit.clone());
        let how = changes.map_or("merge", |changes| &*changes.pull_how).to_owned();
        let asked = changes.and_then(|changes| changes.pull_other);
        // One after the other with each click, beginning with what the project usually does.
        let (way, next) = match &*how {
            "squash" => ("As one commit", "rebase"),
            "rebase" => ("Commit by commit", "merge"),
            _ => ("With a merge commit", "squash"),
        };
        let way = ui::button("pull-how", way, &theme).hint("How it is merged").on_click(cx.listener(
            move |this, _, _, cx| {
                if let Some(changes) = this.changes_here() {
                    (changes.pull_how, changes.confirming) = (next.to_owned(), None);
                }
                cx.notify();
            },
        ));
        let label = match (working, sure) {
            (true, _) => "Working…".to_owned(),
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
                let merge = json!({"number": number, "asked": asked, "how": how, "commit": commit});
                this.command("pull_merge", merge, cx);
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
            .text_size(ui::words(12.5))
            .text_color(theme.muted)
            .child(div().flex_1().min_w_0().truncate().children(pull.blocks.clone()))
            .when(can, |d| d.child(way))
            .when(pull.conflicts && asked.is_none(), |d| {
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
        let others = self.render_pull_rows(theme, cx);
        let middle = middle
            .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.soft).child(title))
            .child(div().text_size(ui::words(12.5)).text_color(theme.faint).child(detail))
            .when(can, |d| {
                d.child(
                    div().mt(px(8.)).child(
                        ui::primary("pull-create", "Create pull request", &theme)
                            .on_click(cx.listener(|this, _, _, cx| this.pull_request(cx))),
                    ),
                )
            });
        let Some(others) = others else { return middle.into_any_element() };
        let page = div().id("no-pull").flex_1().min_h_0().overflow_y_scroll().flex().flex_col();
        page.child(middle.flex_none().py(px(28.))).child(div().px(px(16.)).pb(px(16.)).child(others)).into_any_element()
    }
}

fn section(title: &'static str, says: String, theme: &Theme) -> gpui::Div {
    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .pb(px(4.))
        .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.text).child(title))
        .child(div().text_size(ui::words(12.)).text_color(theme.muted).child(says));
    div().flex().flex_col().child(head)
}

fn render_row(row: &PullRow, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    let hover = theme.hover;
    let review = match &*row.review {
        "approved" => "approved",
        "changes" => "changes asked for",
        _ if row.draft => "draft",
        _ => "",
    };
    let about =
        [format!("#{} by {}", row.number, row.by), review.to_owned()].into_iter().filter(|part| !part.is_empty());
    let checks = (!row.checks.is_empty()).then(|| mark(&row.checks, theme));
    div()
        .id(("pull-row", row.number as usize))
        .mx(px(-8.))
        .px(px(8.))
        .py(px(5.))
        .flex()
        .items_center()
        .gap(px(9.))
        .rounded(px(7.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(div().w(px(20.)).flex_none().flex().justify_center().children(checks))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_size(ui::words(13.)).text_color(theme.text).child(row.title.clone()))
                .child(
                    div()
                        .truncate()
                        .text_size(ui::words(12.))
                        .text_color(theme.faint)
                        .child(about.collect::<Vec<_>>().join(" · ")),
                ),
        )
        .children(row.at.map(|at| {
            div().flex_none().text_size(ui::words(12.)).text_color(theme.faint).child(crate::sidebar::ago(at as f64))
        }))
}

fn render_check(ix: usize, check: &Check, theme: &Theme) -> AnyElement {
    let hover = theme.hover;
    let of = check.of.as_ref().map(|of| div().flex_none().text_color(theme.faint).child(of.clone()));
    let row = div()
        .id(("check", ix))
        .h(ui::row(28.))
        .mx(px(-8.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(9.))
        .rounded(px(7.))
        .text_size(ui::words(12.5))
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
        .text_size(ui::words(12.5))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.text).child(one.by.clone()))
                .children(place.map(|place| {
                    let line = div().min_w_0().truncate().font_family(MONO).text_size(ui::words(11.));
                    line.text_color(theme.muted).child(place)
                }))
                .child(div().flex_1())
                .children(ago.map(|ago| div().flex_none().text_color(theme.faint).child(ago))),
        )
        .child(div().text_color(theme.soft).child(text))
        .when_some(url, |d, url| d.cursor_pointer().on_click(move |_, _, cx| cx.open_url(&url)))
        .into_any_element()
}
