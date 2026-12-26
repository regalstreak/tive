//! Finding text in the open chat.

use std::ops::Range;

use gpui::{AnyElement, Context, Entity, ListOffset, Subscription, Window, div, prelude::*, px};
use serde_json::json;

use crate::input::{InputEvent, TextInput};
use crate::motion::{self, SHIFT};
use crate::theme::Theme;
use crate::ui;
use crate::workspace::{Page, Workspace};

pub struct Find {
    pub field: Entity<TextInput>,
    /// Messages that have it, by number, and which of them is shown.
    at: Vec<usize>,
    shown: usize,
    /// What `at` is about.
    answered: String,
    _typed: Subscription,
}

/// Where `query` is in `text`, ignoring case.
pub fn places(text: &str, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    let query: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    let mut found = Vec::new();
    let mut starts = text.char_indices();
    while let Some((start, _)) = starts.next() {
        let mut wanted = query.iter();
        let mut end = start;
        let mut rest = text[start..].chars();
        // One letter can become several in lower case.
        let fits = loop {
            let Some(letter) = rest.next() else { break wanted.as_slice().is_empty() };
            if wanted.as_slice().is_empty() {
                break true;
            }
            end += letter.len_utf8();
            if !letter.to_lowercase().all(|lower| wanted.next() == Some(&lower)) {
                break false;
            }
        };
        if fits {
            found.push(start..end);
            while starts.as_str().len() > text.len() - end {
                starts.next();
            }
        }
    }
    found
}

impl Workspace {
    pub fn show_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Chat {
            return;
        }
        if self.find.is_none() {
            let field = cx.new(|cx| TextInput::new("Find in chat", "", cx));
            let typed = cx.subscribe_in(&field, window, |this, field, event, window, cx| match event {
                InputEvent::Changed => {
                    let query = field.read(cx).text().trim().to_owned();
                    this.command("find", json!({"query": query}), cx);
                    this.mark_finds(&query, cx);
                }
                InputEvent::Down => this.step_find(1, cx),
                // It starts at the latest, so that goes on to earlier ones.
                InputEvent::Submit | InputEvent::Up => this.step_find(-1, cx),
                InputEvent::Cancel => this.close_find(window, cx),
                InputEvent::Tab => {}
            });
            self.find = Some(Find { field, at: Vec::new(), shown: 0, answered: String::new(), _typed: typed });
        }
        if let Some(composer) = &self.composer {
            composer.blur();
        }
        let field = self.find.as_ref().map(|find| gpui::Focusable::focus_handle(find.field.read(cx), cx));
        if let Some(field) = field {
            window.focus(&field, cx);
        }
        cx.notify();
    }

    /// Opens the search in this chat with something already in it.
    pub fn find_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_find(window, cx);
        if let Some(find) = &self.find {
            find.field.clone().update(cx, |field, cx| field.set_text(text, cx));
        }
    }

    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.take().is_some() {
            self.mark_finds("", cx);
            self.focus_main(window, cx);
        }
        cx.notify();
    }

    fn mark_finds(&mut self, query: &str, cx: &mut Context<Self>) {
        self.transcript.update(cx, |transcript, cx| {
            transcript.finding = query.to_owned();
            cx.notify();
        });
        cx.notify();
    }

    pub fn found_matches(&mut self, query: String, at: Vec<usize>, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        if find.field.read(cx).text().trim() != query {
            return;
        }
        // The latest first, as that is what is on screen.
        find.shown = at.len().saturating_sub(1);
        find.at = at;
        find.answered = query;
        self.show_match(cx);
    }

    fn step_find(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut().filter(|find| !find.at.is_empty()) else { return };
        find.shown = (find.shown as isize + by).rem_euclid(find.at.len() as isize) as usize;
        self.show_match(cx);
    }

    /// Brings the chosen message on screen, from the bridge if need be.
    pub fn show_match(&mut self, cx: &mut Context<Self>) {
        let Some(at) = self.find.as_ref().and_then(|find| find.at.get(find.shown).copied()) else {
            return cx.notify();
        };
        self.transcript.update(cx, |transcript, cx| {
            if transcript.replica.load_back_to(at) {
                return;
            }
            let Some(ix) = at.checked_sub(transcript.replica.earlier) else { return };
            transcript.unfold(ix);
            transcript.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(-80.) });
            // How tall it is, and so where in it the word is, shows once drawn.
            let query = transcript.finding.clone();
            cx.spawn(async move |transcript, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(60)).await;
                transcript
                    .update(cx, |transcript, cx| {
                        let Some(text) = transcript.replica.messages.get(ix).map(|m| &m.text) else { return };
                        let Some(place) = places(text, &query).last().map(|range| range.start) else { return };
                        let Some(bounds) = transcript.list.bounds_for_item(ix) else { return };
                        let down = bounds.size.height * (place as f32 / text.len().max(1) as f32);
                        let window = transcript.list.viewport_bounds().size.height;
                        if down > window * 0.6 {
                            transcript.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: down - window * 0.4 });
                        }
                        cx.notify();
                    })
                    .ok();
            })
            .detach();
            cx.notify();
        });
        self.flush(cx);
    }

    pub fn render_find(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let find = self.find.as_ref().filter(|_| self.page == Page::Chat)?;
        let is_empty = find.field.read(cx).text().trim().is_empty();
        let count = match find.at.len() {
            _ if is_empty || find.answered != find.field.read(cx).text().trim() => String::new(),
            0 => "None".into(),
            // Numbered from the top of the chat, the way it is read.
            count => format!("{} of {count}", find.shown + 1),
        };
        let step = |id: &'static str, icon: &'static str, by: isize, cx: &mut Context<Self>| {
            ui::icon_button(id, icon, &theme)
                .size(px(24.))
                .on_click(cx.listener(move |this, _, _, cx| this.step_find(by, cx)))
        };
        let bar = div()
            .absolute()
            .top(px(40.))
            .right(px(12.))
            .w(px(300.))
            .h(px(36.))
            .pl(px(11.))
            .pr(px(5.))
            .flex()
            .items_center()
            .gap(px(4.))
            .occlude()
            .rounded(px(11.))
            .bg(theme.popover)
            .border_1()
            .border_color(theme.hairline)
            .shadow_lg()
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(theme.text)
            .child(ui::icon("search", &theme).size(px(13.)))
            .child(div().flex_1().min_w_0().px(px(4.)).child(find.field.clone()))
            .child(div().flex_none().pr(px(4.)).text_size(px(12.)).text_color(theme.faint).child(count))
            .child(step("find-up", "up", -1, cx))
            .child(step("find-down", "down", 1, cx))
            .child(
                ui::icon_button("find-close", "close", &theme)
                    .size(px(24.))
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            );
        let bar = bar.with_animation("find-in", motion::fade(), |d, t| d.opacity(t).top(px(40. - SHIFT * (1. - t))));
        Some(bar.into_any_element())
    }
}

use gpui::AnimationExt as _;

#[cfg(test)]
mod tests {
    use super::places;

    #[test]
    fn finds_every_place_whatever_the_case() {
        assert_eq!(places("Plum, plum and PLUMS", "plum"), [0..4, 6..10, 15..19]);
        assert_eq!(places("aaaa", "aa"), [0..2, 2..4]);
        assert_eq!(places("éÉ x", "é"), [0..2, 2..4]);
        assert!(places("abc", "").is_empty() && places("ab", "abc").is_empty());
    }
}
