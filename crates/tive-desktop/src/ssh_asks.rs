//! What `ssh` wants to know on its way to another computer: whether that is the
//! right one, and a passphrase, a password or a code. Shown over everything, one
//! after the other, and never kept.

use std::collections::VecDeque;
use std::time::Duration;

use futures::StreamExt as _;
use gpui::{App, Context, Entity, Subscription, Window, div, prelude::*, px};
use tive_core::ssh::{Asker, Question, Wants};

use crate::glass::{Glass, Material as _};
use crate::input::{InputEvent, TextInput};
use crate::theme::Theme;
use crate::ui;
use crate::workspace::Workspace;

type Asked = futures::channel::mpsc::UnboundedSender<Question>;

/// Where questions go, whichever window made the connection.
pub struct Asks(Asked);

impl gpui::Global for Asks {}

pub fn listen(cx: &mut App) {
    let (asked, mut questions) = futures::channel::mpsc::unbounded::<Question>();
    cx.set_global(Asks(asked));
    cx.spawn(async move |cx| {
        while let Some(question) = questions.next().await {
            cx.update(|cx| {
                // The one in front; without a window nobody can be asked, which is a no.
                let window = cx.active_window().or_else(|| cx.windows().first().copied());
                let window = window.and_then(|window| window.downcast::<Workspace>());
                if let Some(window) = window {
                    window.update(cx, |this, window, cx| this.ssh_asks(question, window, cx)).ok();
                }
            });
        }
    })
    .detach();
}

pub fn asker(cx: &App) -> Asker {
    let asked = cx.global::<Asks>().0.clone();
    Asker::App(std::sync::Arc::new(move |question| drop(asked.unbounded_send(question))))
}

pub struct Asking {
    question: Question,
    input: Entity<TextInput>,
    _typed: Subscription,
}

pub type AllAsked = VecDeque<Asking>;

/// The words of `ssh` that are for a terminal.
fn worded(text: &str) -> String {
    let text = text.replace("Are you sure you want to continue connecting (yes/no/[fingerprint])?", "");
    let text = text.replace("Are you sure you want to continue connecting (yes/no)?", "");
    text.trim().trim_end_matches(':').to_owned()
}

impl Workspace {
    fn ssh_asks(&mut self, question: Question, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| TextInput::new("", "", cx).secret());
        let typed = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Submit => this.answer_ssh(true, window, cx),
            InputEvent::Cancel => this.answer_ssh(false, window, cx),
            _ => {}
        });
        self.ssh_asked.push_back(Asking { question, input, _typed: typed });
        self.show_ssh_question(window, cx);
        // It is over when a key was touched, or `ssh` waited long enough.
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                let goes_on = this.update_in(cx, |this, window, cx| {
                    let count = this.ssh_asked.len();
                    this.ssh_asked.retain(|asking| !asking.question.is_over());
                    if this.ssh_asked.len() != count {
                        this.show_ssh_question(window, cx);
                    }
                    !this.ssh_asked.is_empty()
                });
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The first of them has the keyboard; without any, the chat has it back.
    fn show_ssh_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.ssh_asked.front() {
            Some(asking) => {
                if let Some(composer) = &self.composer {
                    composer.blur();
                }
                crate::mac::take_keyboard(window);
                window.focus(&gpui::Focusable::focus_handle(asking.input.read(cx), cx), cx);
            }
            None => self.focus_main(window, cx),
        }
        cx.notify();
    }

    pub fn answer_ssh(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asking) = self.ssh_asked.pop_front() else { return };
        let typed = asking.input.read(cx).text().to_owned();
        asking.question.answer(yes.then_some(typed));
        self.show_ssh_question(window, cx);
    }

    pub fn render_ssh_question(&self, theme: Theme, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let asking = self.ssh_asked.front()?;
        let wants = asking.question.wants;
        let (title, yes) = match wants {
            Wants::Secret => ("ssh needs something from you", "Continue"),
            Wants::Consent => ("Is this the right computer?", "Yes, connect"),
            Wants::Nothing => ("ssh waits for you", ""),
        };
        let no = if wants == Wants::Nothing { "Hide" } else { "Cancel" };
        let buttons = div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                ui::button("ssh-no", no, &theme)
                    .on_click(cx.listener(|this, _, window, cx| this.answer_ssh(false, window, cx))),
            )
            .children((wants != Wants::Nothing).then(|| {
                ui::primary("ssh-yes", yes, &theme)
                    .on_click(cx.listener(|this, _, window, cx| this.answer_ssh(true, window, cx)))
            }));
        let field = match wants {
            Wants::Secret => ui::field(&asking.input, &theme).into_any_element(),
            // It has the keyboard, so that return and escape answer.
            _ => div().size(px(1.)).overflow_hidden().opacity(0.).child(asking.input.clone()).into_any_element(),
        };
        let card = div()
            .w(px(460.))
            .p(px(18.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .glass(Glass::Menu, 16., &theme)
            .text_size(ui::words(13.5))
            .text_color(theme.text)
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
            .child(div().text_size(ui::words(12.5)).text_color(theme.muted).child(worded(&asking.question.text)))
            .child(field)
            .child(buttons);
        let page = div().absolute().inset_0().occlude().flex().justify_center().items_start().pt(px(130.));
        Some(page.bg(gpui::black().opacity(0.25)).child(crate::motion::opens("ssh-question", card)))
    }
}

#[cfg(test)]
mod tests {
    use super::worded;

    #[test]
    fn a_question_reads_as_one_of_an_app() {
        let asked = "The authenticity of host 'mini (10.0.0.7)' can't be established.\nED25519 key fingerprint is \
                     SHA256:abc.\nAre you sure you want to continue connecting (yes/no/[fingerprint])?";
        assert!(worded(asked).ends_with("SHA256:abc.") && worded(asked).contains("mini"));
        assert_eq!(worded("Enter passphrase for key '/a/id': "), "Enter passphrase for key '/a/id'");
    }
}
