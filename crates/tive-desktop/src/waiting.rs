//! What sits around a message: the ones waiting for the agent, the earlier one
//! being edited, and how much room the conversation has left.

use gpui::{
    AnimationExt as _, AnyElement, Context, FontWeight, MouseButton, PathBuilder, SharedString, Window, canvas, div,
    point, prelude::*, px,
};
use serde_json::{Value, json};
use tive_core::replica::{Queued, Usage};

use crate::motion;
use crate::theme::Theme;
use crate::ui;
use crate::workspace::Workspace;

/// Height of one waiting message, with the gap below it.
pub const ROW: f32 = 38.;
/// Messages shown before the rest are only counted.
const MOST: usize = 4;
/// From here on the meter says that it gets tight.
const TIGHT: f32 = 0.8;

/// Something the transcript asks the window to do.
pub enum Asked {
    /// To go on after the turn broke off.
    Continue,
    /// Go on from this message in a new chat.
    Branch(String),
    /// Write this message again.
    Edit(String),
    /// Show a file of the project.
    File(String),
    /// Something was put on the clipboard; say so.
    Copied,
}

impl Workspace {
    pub fn transcript_asked(&mut self, asked: &Asked, window: &mut Window, cx: &mut Context<Self>) {
        match asked {
            // Copying keeps the keyboard where it is, so that it can be done again.
            Asked::Copied => return self.show_toast("Copied".into(), cx),
            Asked::Continue => self.send("Continue", window, cx),
            Asked::Branch(message) => {
                self.stash_draft(cx);
                self.replica(cx, |r| r.branch(message, false));
                self.flush(cx);
                if let Some(composer) = &self.composer {
                    composer.set_text("");
                }
                self.show_toast("A branch: the original chat stays as it is".into(), cx);
            }
            Asked::File(path) => self.show_file(path, window, cx),
            Asked::Edit(message) => {
                let messages = &self.transcript.read(cx).replica.messages;
                let Some(text) = messages.iter().find(|m| m.id == *message).map(|m| m.text.clone()) else { return };
                self.editing = Some(message.clone());
                if let Some(composer) = &self.composer {
                    composer.set_text(&text);
                }
            }
        }
        self.focus_main(window, cx);
        cx.notify();
    }

    pub fn stop_editing(&mut self, cx: &mut Context<Self>) {
        if self.editing.take().is_some()
            && let Some(composer) = &self.composer
        {
            composer.set_text("");
        }
        cx.notify();
    }

    /// Takes a waiting message back into the composer.
    fn edit_queued(&mut self, queued: &Queued, window: &mut Window, cx: &mut Context<Self>) {
        self.command("unqueue", json!({"message": queued.id}), cx);
        if let Some(composer) = &self.composer {
            let typed = composer.text();
            let gap = if typed.trim().is_empty() { "" } else { "\n" };
            composer.set_text(&format!("{}{gap}{typed}", queued.text));
        }
        self.focus_main(window, cx);
    }

    /// How tall [`Self::render_waiting`] is.
    pub fn waiting_height(&self, cx: &Context<Self>) -> f32 {
        let replica = &self.transcript.read(cx).replica;
        let queue = replica.meta.queue.len();
        let rows = replica.jobs().count().min(MOST)
            + queue.min(MOST)
            + usize::from(queue > MOST)
            + usize::from(self.editing.is_some());
        rows as f32 * ROW
    }

    pub fn render_waiting(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let meta = &self.transcript.read(cx).replica.meta;
        let (queue, busy) = (meta.queue.clone(), meta.busy);
        let jobs = self.transcript.read(cx).replica.jobs().take(MOST).cloned().collect::<Vec<_>>();
        if queue.is_empty() && jobs.is_empty() && self.editing.is_none() {
            return None;
        }
        let strip = |id: SharedString| {
            div()
                .id(id)
                .group("waiting")
                .h(px(ROW - 6.))
                .pl(px(12.))
                .pr(px(5.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(11.))
                .bg(theme.popover)
                .border_1()
                .border_color(theme.hairline)
                .text_size(px(12.5))
                .text_color(theme.soft)
        };
        let editing = self.editing.is_some().then(|| {
            strip("editing".into())
                .child(ui::icon("edit", &theme).size(px(13.)))
                .child(div().flex_1().min_w_0().truncate().child("Sends as a branch from this point"))
                .child(
                    ui::icon_button("stop-editing", "close", &theme)
                        .size(px(22.))
                        .on_click(cx.listener(|this, _, _, cx| this.stop_editing(cx))),
                )
        });
        let jobs = jobs.into_iter().map(|shell| {
            let runs = shell.job.as_ref().is_some_and(|job| !job.has_ended);
            let [opens, ends] = [(); 2].map(|()| shell.id.clone());
            let (icon, tip) = if runs { ("stop", "Stop it") } else { ("close", "Close it") };
            strip(format!("job {}", shell.id).into())
                .cursor_pointer()
                .hover(move |s| s.bg(theme.raised))
                .child(ui::icon("terminal", &theme).size(px(13.)).text_color(theme.faint))
                .child(div().flex_1().min_w_0().truncate().child(shell.said()))
                .children(runs.then(|| ui::working("job", &theme)))
                .child(
                    ui::icon_button(SharedString::from(format!("end {}", shell.id)), icon, &theme)
                        .size(px(22.))
                        .rounded(px(6.))
                        .tooltip(ui::tip_of(tip))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.end_terminal(&ends, cx);
                        })),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.open_terminal(&opens, cx)))
        });
        let jobs: Vec<_> = jobs.collect();
        let hidden = queue.len().saturating_sub(MOST);
        let rows = queue.into_iter().take(MOST).map(|queued| {
            let tool = |name: &'static str, icon: &'static str, tip: &'static str| {
                ui::icon_button(SharedString::from(format!("{name} {}", queued.id)), icon, &theme)
                    .size(px(22.))
                    .rounded(px(6.))
                    .tooltip(ui::tip_of(tip))
            };
            let [sends, removes] = [(); 2].map(|()| queued.id.clone());
            let edits = queued.clone();
            let files = match queued.attachments {
                0 => None,
                1 => Some("1 file".to_owned()),
                count => Some(format!("{count} files")),
            };
            let text = queued.text.split_whitespace().collect::<Vec<_>>().join(" ");
            let text = if text.is_empty() { "Files".to_owned() } else { text };
            strip(format!("queued {}", queued.id).into())
                .child(ui::icon("clock", &theme).size(px(13.)).text_color(theme.faint))
                .child(div().flex_1().min_w_0().truncate().child(text))
                .children(files.map(|files| div().flex_none().text_color(theme.faint).child(files)))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        // Held after a stop, so say what can be done with it.
                        .when(busy, |d| d.invisible().group_hover("waiting", |s| s.visible()))
                        .child(tool("send", "send", if busy { "Send now, without waiting" } else { "Send" }).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.command("send_queued", json!({"message": sends}), cx);
                            }),
                        ))
                        .child(
                            tool("edit", "edit", "Edit")
                                .on_click(cx.listener(move |this, _, window, cx| this.edit_queued(&edits, window, cx))),
                        )
                        .child(tool("remove", "close", "Remove").on_click(cx.listener(move |this, _, _, cx| {
                            this.command("unqueue", json!({"message": removes}), cx);
                        }))),
                )
        });
        let rows: Vec<_> = rows.collect();
        Some(
            div()
                .occlude()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(jobs)
                .children(rows)
                .children((hidden > 0).then(|| strip("more".into()).child(format!("{hidden} more waiting"))))
                .children(editing)
                .with_animation("waiting", motion::fade(), |d, t| d.opacity(t))
                .into_any_element(),
        )
    }

    // --- the meter ---

    /// How full the context is; more of it on a click.
    pub fn render_usage_button(&self, theme: Theme, cx: &Context<Self>) -> Option<AnyElement> {
        let share = share(self.transcript.read(cx).replica.meta.usage?)?;
        let color = if share >= TIGHT { theme.working } else { theme.muted };
        let is_open = self.usage_open;
        Some(
            div()
                .id("usage")
                .flex_none()
                .size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .cursor_pointer()
                .when(is_open, |d| d.bg(theme.active))
                .hover(move |s| s.bg(theme.hover))
                .tooltip(ui::tip_of(format!("Context {}% full", (share * 100.).round())))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.usage_open = !this.usage_open;
                    cx.notify();
                }))
                .child(ring(share, 14., theme.hairline, color))
                .into_any_element(),
        )
    }

    pub fn render_usage(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.usage_open {
            return None;
        }
        let replica = &self.transcript.read(cx).replica;
        let usage = replica.meta.usage?;
        let share = share(usage)?;
        let busy = replica.meta.busy;
        let color = if share >= TIGHT { theme.working } else { theme.accent };
        let line = |label: &'static str, value: String| {
            div()
                .flex()
                .justify_between()
                .child(div().text_color(theme.muted).child(label))
                .child(div().text_color(theme.text).child(value))
        };
        let left = 1. - share;
        Some(
            div()
                .id("usage-card")
                .absolute()
                .top(px(40.))
                .right(px(10.))
                .w(px(248.))
                .p(px(14.))
                .flex()
                .flex_col()
                .gap(px(9.))
                .occlude()
                .rounded(px(14.))
                .bg(theme.popover)
                .border_1()
                .border_color(theme.hairline)
                .shadow_lg()
                .text_size(px(12.5))
                .text_color(theme.text)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.usage_open = false;
                    cx.notify();
                }))
                .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(theme.text).child("Context"))
                .child(
                    div()
                        .h(px(5.))
                        .w_full()
                        .rounded_full()
                        .bg(theme.active)
                        .child(div().h_full().w(gpui::relative(share.max(0.015))).rounded_full().bg(color)),
                )
                .child(line("Used", format!("{} of {}", thousands(usage.used), thousands(usage.size))))
                .child(line("Left", format!("{}%", (left * 100.).round())))
                .children(usage.cost.filter(|cost| *cost > 0.).map(|cost| line("Cost", dollars(cost))))
                .child(
                    ui::button("compact", "Compact", &theme)
                        .mt(px(2.))
                        .justify_center()
                        .when(busy, |d| d.opacity(0.5))
                        .tooltip(ui::tip_of("Sums the conversation up to make room"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.usage_open = false;
                            this.command("compact", Value::Null, cx);
                        })),
                )
                .into_any_element(),
        )
    }
}

fn share(usage: Usage) -> Option<f32> {
    let (used, size) = (usage.used?, usage.size.filter(|size| *size > 0)?);
    Some((used as f32 / size as f32).min(1.))
}

/// 24_101 is "24k".
fn thousands(tokens: Option<u64>) -> String {
    match tokens.unwrap_or(0) {
        tokens @ 0..1_000 => tokens.to_string(),
        tokens @ 1_000..1_000_000 => format!("{}k", (tokens as f64 / 1_000.).round()),
        tokens => format!("{:.1}M", tokens as f64 / 1_000_000.).replace(".0M", "M"),
    }
}

fn dollars(cost: f64) -> String {
    if cost < 0.01 { "under $0.01".into() } else { format!("${cost:.2}") }
}

/// A circle filled clockwise from the top.
fn ring(share: f32, size: f32, track: gpui::Hsla, color: gpui::Hsla) -> impl IntoElement {
    const WIDTH: f32 = 2.;
    let arc = move |share: f32| {
        let radius = (size - WIDTH) / 2.;
        let steps = (48. * share).ceil().max(2.) as usize;
        (0..=steps).map(move |step| {
            let angle = std::f32::consts::TAU * share * step as f32 / steps as f32;
            (size / 2. + radius * angle.sin(), size / 2. - radius * angle.cos())
        })
    };
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            for (share, color) in [(1., track), (share.max(0.03), color)] {
                let mut path = PathBuilder::stroke(px(WIDTH));
                for (ix, (x, y)) in arc(share).enumerate() {
                    let at = bounds.origin + point(px(x), px(y));
                    if ix == 0 { path.move_to(at) } else { path.line_to(at) }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .size(px(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short() {
        assert_eq!(
            [Some(950), Some(24_101), Some(200_000), Some(1_048_576), None].map(thousands),
            ["950", "24k", "200k", "1M", "0"]
        );
        assert_eq!((dollars(0.004), dollars(1.239)), ("under $0.01".into(), "$1.24".into()));
    }

    #[test]
    fn nothing_is_measured_without_both_numbers() {
        assert_eq!(share(Usage { used: Some(5), size: None, cost: None }), None);
        assert_eq!(share(Usage { used: Some(5), size: Some(10), cost: None }), Some(0.5));
    }
}
