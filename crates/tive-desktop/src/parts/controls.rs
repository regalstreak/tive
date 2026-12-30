//! Parts to use: buttons, fields, choices, and forms of them.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable as _, Subscription, Task, Window, div,
    prelude::*, px,
};
use serde_json::{Map, Value, json};
use tive_core::parts::id_of;

use super::{Parts, children, element, inside, key_of, list, said, some, text, tone};
use crate::glass::{Glass, Material as _};
use crate::input::{InputEvent, TextInput};
use crate::theme::Theme;
use crate::ui::{self, Reachable as _};

/// After the last letter, before a search is told.
const PAUSE: Duration = Duration::from_millis(140);
/// How long a button waits for the second press it asked for.
const ASKS: Duration = Duration::from_secs(5);

pub struct Field {
    input: Entity<TextInput>,
    /// What the plugin said last that is in it.
    given: String,
    /// What the plugin was told last.
    told: String,
    does: Value,
    changes: Value,
    /// Tells with every letter, a little later.
    searches: bool,
    is_in_form: bool,
    later: Option<Task<()>>,
    _events: [Subscription; 2],
}

/// What in a form has a value.
fn inputs(part: &Value) -> Vec<&Value> {
    let of =
        |child| if matches!(text(child, "type"), "input" | "toggle" | "choice") { vec![child] } else { inputs(child) };
    children(part).flat_map(|(_, child)| of(child)).collect()
}

fn form_with<'a>(part: &'a Value, key: &str) -> Option<&'a Value> {
    if text(part, "type") == "form" && inputs(part).iter().any(|input| key_of(input, "") == key) {
        return Some(part);
    }
    inside(part, "").into_iter().find_map(|(child, _)| form_with(child, key))
}

impl Parts {
    pub(super) fn button(&mut self, part: &Value, key: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (label, id) = (text(part, "label").to_owned(), element("button", key));
        let icon = some(part, "icon").map(ui::known_icon);
        let color = tone(text(part, "tone"), theme);
        let (question, action, own) = (text(part, "confirm").to_owned(), part["do"].clone(), key.to_owned());
        let is_asking = self.confirming.as_ref().is_some_and(|(asked, since)| asked == key && since.elapsed() < ASKS);
        let asks = !question.is_empty() && !is_asking;
        let click = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
            cx.stop_propagation();
            if !asks {
                this.confirming = None;
                return this.act(&action, Value::Null, cx);
            }
            this.confirming = Some((own.clone(), Instant::now()));
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(ASKS).await;
                this.update(cx, |_, cx| cx.notify()).ok();
            })
            .detach();
            cx.notify();
        });
        if is_asking {
            return ui::button(id, question, theme).text_color(theme.removed).on_click(click).into_any_element();
        }
        let is_primary = part["primary"] == true;
        let made = match icon {
            Some(icon) if label.is_empty() => ui::icon_button(id, icon, theme).size(px(26.)),
            icon if text(part, "tone") == "muted" => {
                let hover = theme.hover;
                div()
                    .id(id)
                    .reachable(theme)
                    .aria_label(label.clone())
                    .flex_none()
                    .h(ui::row(24.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .rounded(px(7.))
                    .text_color(theme.muted)
                    .hover(move |s| s.bg(hover))
                    .children(icon.map(|icon| ui::icon(icon, theme).size(px(13.))))
                    .child(label)
            }
            icon => {
                let said = label.clone();
                let ink = if is_primary { gpui::white() } else { color.unwrap_or(theme.soft) };
                let icon = icon.map(|icon| ui::icon(icon, theme).size(px(14.)).text_color(ink));
                let made = if is_primary { ui::primary(id, "", theme) } else { ui::button(id, "", theme) };
                let label = div().when_some(color.filter(|_| !is_primary), |d, color| d.text_color(color)).child(label);
                made.aria_label(said).gap(px(6.)).children(icon).child(label)
            }
        };
        let made = if part["disabled"] == true { made.opacity(0.45).cursor_default() } else { made.on_click(click) };
        made.into_any_element()
    }

    pub(super) fn toggle(
        &mut self,
        part: &Value,
        key: &str,
        form: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kept = self.values.get(key).filter(|_| form);
        let on = kept.map_or(part["value"] == true, |value| *value == true);
        let (action, id) = (part["do"].clone(), key.to_owned());
        let toggle = ui::toggle(element("toggle", key), on, theme).when(part["disabled"] != true, |d| {
            d.on_click(cx.listener(move |this, _, _, cx| this.choose(&id, form, &action, (!on).into(), cx)))
        });
        let detail = some(part, "detail")
            .map(|detail| div().text_size(ui::words(12.)).text_color(theme.muted).child(detail.to_owned()));
        let words = div().flex_1().min_w_0().child(text(part, "label").to_owned()).children(detail);
        div().w_full().flex().items_center().gap(px(12.)).child(words).child(toggle).into_any_element()
    }

    pub(super) fn choice(
        &mut self,
        part: &Value,
        key: &str,
        form: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let options = list(part, "options").into_iter().map(|option| match option.is_object() {
            true => (option["id"].clone(), text(&option, "title").to_owned()),
            false => (option.clone(), said(&option)),
        });
        let options: Vec<(Value, String)> = options.collect();
        let value = self.values.get(key).filter(|_| form).unwrap_or(&part["value"]).clone();
        let action = part["do"].clone();
        let letters: usize = options.iter().map(|(_, title)| title.chars().count() + 3).sum();
        let control = if options.len() <= 4 && letters < 34 {
            let mark = gpui::SharedString::from(format!("choice {:?} {key}", cx.entity_id()));
            let buttons = options.into_iter().enumerate().map(|(ix, (id, title))| {
                let is_chosen = id == value;
                let (action, field, hover) = (action.clone(), key.to_owned(), theme.hover);
                div()
                    .id(element("option", &format!("{key}/{ix}")))
                    .reachable(theme)
                    .aria_label(title.clone())
                    .h(ui::row(22.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .rounded(px(7.))
                    .text_color(if is_chosen { theme.text } else { theme.muted })
                    .map(|d| {
                        if is_chosen {
                            d.relative().child(ui::chosen_here(mark.clone()))
                        } else {
                            d.hover(move |s| s.bg(hover))
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(&field, form, &action, id.clone(), cx)))
                    .child(title)
            });
            let buttons: Vec<_> = buttons.collect();
            let well = div().flex_none().p(px(2.)).flex().gap(px(1.)).glass(Glass::Well { typing: false }, 9., theme);
            let well = well.relative().child(ui::gliding(mark, Glass::Chosen, 7., theme));
            well.text_size(ui::words(12.)).children(buttons).into_any_element()
        } else {
            let chosen = options.iter().find(|(id, _)| *id == value).map_or("Choose", |(_, title)| title).to_owned();
            let item = |(id, title): &(Value, String)| {
                let icon = if *id == value { "check" } else { "" };
                json!({"title": title, "icon": icon, "choose": key, "form": form, "do": action, "value": id})
            };
            let items: Vec<_> = options.iter().map(item).collect();
            ui::button(element("choice", key), "", theme)
                .gap(px(6.))
                .child(div().max_w(px(260.)).truncate().child(chosen))
                .child(ui::icon("down", theme).size(px(11.)))
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    this.open_menu(items.clone(), event.position(), cx)
                }))
                .into_any_element()
        };
        let Some(label) = some(part, "label") else { return control };
        let label = div().flex_1().min_w_0().child(label.to_owned());
        div().w_full().flex().items_center().gap(px(12.)).child(label).child(control).into_any_element()
    }

    /// Takes a choice: a form keeps it until it is sent.
    pub(super) fn choose(&mut self, field: &str, form: bool, action: &Value, value: Value, cx: &mut Context<Self>) {
        if !form {
            return self.act(action, value, cx);
        }
        self.menu = None;
        self.values.insert(field.to_owned(), value);
        cx.notify();
    }

    fn new_field(
        &mut self,
        part: &Value,
        key: &str,
        given: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Field {
        let searches = text(part, "type") == "search";
        let input = cx.new(|cx| {
            let input = TextInput::new(text(part, "hint"), given, cx);
            let input = if part["secret"] == true { input.secret() } else { input };
            if part["lines"].as_u64().unwrap_or(1) > 1 { input.multiline() } else { input }
        });
        let id = key.to_owned();
        let events = cx.subscribe_in(&input, window, move |this, _, event, window, cx| match event {
            InputEvent::Submit => this.leave_field(&id, true, cx),
            InputEvent::Changed => this.field_changed(&id, cx),
            InputEvent::Cancel => window.focus(&this.focus, cx),
            InputEvent::Down if searches => {
                // On to what was found.
                this.step(1, cx);
                window.focus(&this.focus, cx);
            }
            _ => {}
        });
        let (handle, id) = (input.focus_handle(cx), key.to_owned());
        let left = cx.on_blur(&handle, window, move |this, _, cx| this.leave_field(&id, false, cx));
        if part["focus"] == true {
            window.focus(&handle, cx);
        }
        Field {
            input,
            given: given.to_owned(),
            told: given.to_owned(),
            does: Value::Null,
            changes: Value::Null,
            searches,
            is_in_form: false,
            later: None,
            _events: [events, left],
        }
    }

    pub(super) fn input(
        &mut self,
        part: &Value,
        key: &str,
        form: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let given = said(&part["value"]);
        let mut field = match self.fields.remove(key) {
            Some(field) => field,
            None => self.new_field(part, key, &given, window, cx),
        };
        (field.does, field.changes, field.is_in_form) = (part["do"].clone(), part["change"].clone(), form);
        let input = field.input.clone();
        let is_new = field.given != given;
        // What comes back while one types is older than what is there.
        let is_echo = input.focus_handle(cx).is_focused(window) && (field.searches || !field.changes.is_null());
        if is_new {
            field.given.clone_from(&given);
        }
        self.drawn.insert(key.to_owned());
        let searches = field.searches;
        let differs = is_new && !is_echo && input.read(cx).text() != given;
        if differs {
            field.told.clone_from(&given);
        }
        self.fields.insert(key.to_owned(), field);
        if differs {
            input.update(cx, |input, cx| input.set_text(&given, cx));
        }
        let well = ui::field(&input, theme).py(px(if searches { 3. } else { 5. }));
        // As many lines as the plugin thinks it takes; it grows with more.
        let lines = part["lines"].as_u64().unwrap_or(1).clamp(1, 12);
        let well = well.when(lines > 1, |d| d.min_h(ui::words(lines as f32 * 19. + 10.)).items_start());
        let lens = searches.then(|| ui::icon("search", theme).size(px(13.)).text_color(theme.faint));
        let lens = lens.map(|lens| div().absolute().left(px(9.)).top_0().bottom_0().flex().items_center().child(lens));
        let label = some(part, "label")
            .map(|label| div().text_size(ui::words(12.)).text_color(theme.muted).child(label.to_owned()));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(5.))
            .children(label)
            .child(div().relative().w_full().child(well.when(searches, |d| d.pl(px(28.)))).children(lens))
            .into_any_element()
    }

    /// What is not there any more starts anew when it comes back, and leaves the keyboard to the view.
    pub(super) fn forget_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let drawn = std::mem::take(&mut self.drawn);
        let gone = self.fields.extract_if(|key, _| !drawn.contains(key)).collect::<Vec<_>>();
        if gone.iter().any(|(_, field)| field.input.focus_handle(cx).is_focused(window)) {
            window.focus(&self.focus, cx);
        }
    }

    pub fn is_typing(&self, window: &Window, cx: &App) -> bool {
        self.fields.values().any(|field| field.input.focus_handle(cx).is_focused(window))
    }

    pub(super) fn search_field(&self, cx: &App) -> Option<FocusHandle> {
        self.fields.values().find(|field| field.searches).map(|field| field.input.focus_handle(cx))
    }

    fn field_changed(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get_mut(key) else { return };
        let action = if field.searches { &field.does } else { &field.changes };
        if action.is_null() || field.is_in_form || field.told == field.input.read(cx).text() {
            return;
        }
        let id = key.to_owned();
        field.later = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update(cx, |this, cx| this.tell_change(&id, cx)).ok();
        }));
    }

    fn tell_change(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get_mut(key) else { return };
        field.told = field.input.read(cx).text().to_owned();
        let (now, action) = (field.told.clone(), if field.searches { &field.does } else { &field.changes }.clone());
        if field.searches {
            self.cursor = None;
        }
        self.act(&action, now.into(), cx);
    }

    /// With return, or by going elsewhere.
    fn leave_field(&mut self, key: &str, is_sent: bool, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get_mut(key) else { return };
        if field.is_in_form {
            let tree = self.tree.clone();
            if let Some(form) = form_with(&tree, key).filter(|_| is_sent) {
                self.submit(form, cx);
            }
            return;
        }
        let (now, action) = (field.input.read(cx).text().to_owned(), field.does.clone());
        if field.searches || action.is_null() || (!is_sent && field.told == now) {
            return;
        }
        field.told.clone_from(&now);
        // One that adds something is empty again after that, as it was given.
        if is_sent && field.given.is_empty() {
            field.told.clear();
            let input = field.input.clone();
            input.update(cx, |input, cx| input.set_text("", cx));
        }
        self.act(&action, now.into(), cx);
    }

    pub(super) fn form(
        &mut self,
        part: &Value,
        key: &str,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let made = self.children(part, key, true, theme, window, cx);
        // Its own buttons stand beside the one that sends.
        let is_button = children(part).map(|(_, child)| text(child, "type") == "button");
        let (buttons, fields): (Vec<_>, Vec<_>) =
            made.into_iter().zip(is_button).partition(|(_, is_button)| *is_button);
        let (form, label) = (part.clone(), some(part, "submit").unwrap_or("Save").to_owned());
        let submit = ui::primary(element("submit", key), label, theme)
            .on_click(cx.listener(move |this, _, _, cx| this.submit(&form, cx)));
        let buttons = buttons.into_iter().map(|(button, _)| button);
        div()
            .w_full()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .glass(Glass::Card, 13., theme)
            .children(fields.into_iter().map(|(field, _)| field))
            .child(div().flex().justify_end().gap(px(8.)).children(buttons).child(submit))
            .into_any_element()
    }

    fn submit(&mut self, form: &Value, cx: &mut Context<Self>) {
        let mut values = Map::new();
        for input in inputs(form) {
            let Some(id) = id_of(input) else { continue };
            let key = format!("#{id}");
            let typed = self.fields.get(&key).map(|field| field.input.read(cx).text().into());
            let value = typed.or_else(|| self.values.get(&key).cloned());
            values.insert(id, value.unwrap_or_else(|| input["value"].clone()));
            // The next one starts with what it is given.
            self.fields.remove(&key);
            self.values.remove(&key);
        }
        self.act(&form["do"], values.into(), cx);
    }
}
