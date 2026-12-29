//! Draws what a plugin shows. A plugin only says which parts there are; how they look and
//! move is decided here, so that all of them are at home in the app.

mod beside;
mod charts;
mod controls;
mod drawing;
mod lists;
pub mod player;
mod reading;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    AnimationExt as _, AnyElement, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla,
    KeyDownEvent, Keystroke, Pixels, Point, Render, ScrollHandle, UniformListScrollHandle, WeakEntity, Window, canvas,
    div, prelude::*, px,
};
use serde_json::Value;
use tive_core::gate::Gate;
use tive_core::parts::id_of;

use crate::glass::{Glass, Material as _};
use crate::theme::Theme;
use crate::transcript::Transcript;
use crate::ui::{self, Reachable as _};
use crate::workspace::Workspace;

pub use lists::{DraggedFile, Elsewhere};

/// From here on, a list and what is chosen in it are side by side.
pub const WIDE: f32 = 600.;

pub enum PartsEvent {
    /// Someone used a part: what it said to do, and with what.
    Act { action: Value, value: Value },
    /// Files were dropped on a list, or on a drawing, there.
    Dropped { action: Value, paths: Vec<PathBuf>, at: Option<(f32, f32)> },
    /// Rows are wanted: the connection has something to send.
    Flush,
    /// The last thing that was shared, or what was undone again.
    Undo { again: bool },
    /// Something to look at on all of the panel: a film, or a file of an archive.
    Look { path: String, entry: Option<String>, is_picture: bool },
}

struct Menu {
    at: Point<Pixels>,
    items: Vec<Value>,
    /// The one that asked whether it is meant.
    asked: Option<usize>,
}

pub struct Parts {
    view: String,
    transcript: Entity<Transcript>,
    gate: Option<Arc<Gate>>,
    /// The files it names are on another computer.
    pub is_elsewhere: bool,
    /// Draws the blocks that lie in this one.
    page: WeakEntity<Workspace>,
    tree: Rc<Value>,
    /// Of the room it has.
    pub width: f32,
    fields: HashMap<String, controls::Field>,
    /// Those that were just drawn.
    drawn: HashSet<String>,
    /// Toggles and choices of forms, which are only told when the form is.
    values: HashMap<String, Value>,
    scrolls: HashMap<String, ScrollHandle>,
    lists: HashMap<String, UniformListScrollHandle>,
    /// How many letters fit into each column of a table, with what its columns are called.
    widths: HashMap<String, (Vec<String>, Vec<usize>)>,
    strips: HashMap<String, ui::Strip>,
    written: HashMap<String, reading::Written>,
    shots: reading::Shots,
    folded: HashMap<String, bool>,
    drawings: HashMap<String, drawing::Drawing>,
    /// How much room parts beside each other have, once someone moved what is between them.
    shares: HashMap<String, Vec<f32>>,
    pulled: Option<beside::Pulled>,
    players: HashMap<String, player::Player>,
    /// Where one points at in which chart.
    pointed: Option<(String, usize)>,
    menu: Option<Menu>,
    /// The button that asked whether it is meant.
    confirming: Option<(String, Instant)>,
    /// The row that arrows move, by list.
    cursor: Option<(String, usize)>,
    /// A card is held over this column of this board.
    over: Option<(String, String)>,
    origin: Rc<Cell<Point<Pixels>>>,
    focus: FocusHandle,
}

impl EventEmitter<PartsEvent> for Parts {}

impl Focusable for Parts {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

fn text<'a>(part: &'a Value, key: &str) -> &'a str {
    part[key].as_str().unwrap_or_default()
}

/// The same, or nothing when it is empty.
fn some<'a>(part: &'a Value, key: &str) -> Option<&'a str> {
    part[key].as_str().filter(|text| !text.is_empty())
}

fn list(part: &Value, key: &str) -> Vec<Value> {
    part[key].as_array().cloned().unwrap_or_default()
}

fn said(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// What is in it, without the gaps that a condition leaves.
fn children(part: &Value) -> impl Iterator<Item = (usize, &Value)> {
    let all = part["children"].as_array().map(Vec::as_slice).unwrap_or_default();
    all.iter().enumerate().filter(|(_, child)| !child.is_null() && **child != false)
}

/// Everything directly in a part, with the key it has there.
fn inside<'a>(part: &'a Value, key: &str) -> Vec<(&'a Value, String)> {
    let own = children(part).map(|(ix, child)| (child, format!("{key}/{ix}")));
    let named = ["list", "detail"].into_iter().filter(|name| part[*name].is_object());
    let named = named.map(|name| (&part[name], format!("{key}/{name}")));
    let panes = part["items"].as_array().filter(|_| part["type"] == "panes").into_iter().flatten().enumerate();
    let panes = panes.map(|(ix, item)| (&item["part"], format!("{key}/{ix}")));
    own.chain(named).chain(panes).collect()
}

/// The part with this key.
fn find<'a>(part: &'a Value, at: &str, key: &str) -> Option<&'a Value> {
    let own = key_of(part, at);
    if own == key {
        return Some(part);
    }
    inside(part, &own).into_iter().find_map(|(child, at)| find(child, &at, key))
}

/// Whether something in it takes the height that is left, which has to be known above it.
fn grows(part: &Value) -> bool {
    match text(part, "type") {
        "board" | "split" | "panes" => true,
        "column" => part["grow"] == true || children(part).any(|(_, child)| grows(child)),
        // In a row, a column that grows does so sideways.
        "row" => children(part).any(|(_, child)| match text(child, "type") {
            "column" => children(child).any(|(_, child)| grows(child)),
            _ => grows(child),
        }),
        "list" | "table" | "code" | "diff" | "picture" | "drawing" | "block" => part["grow"] == true,
        _ => false,
    }
}

fn key_of(part: &Value, at: &str) -> String {
    id_of(part).map_or_else(|| at.to_owned(), |id| format!("#{id}"))
}

fn element(kind: &str, key: &str) -> ElementId {
    ElementId::Name(format!("{kind} {key}").into())
}

fn gap(part: &Value, usual: f32) -> f32 {
    match text(part, "gap") {
        "none" => 0.,
        "small" => 6.,
        "medium" => 10.,
        "large" => 20.,
        _ => usual,
    }
}

pub fn tone(name: &str, theme: &Theme) -> Option<Hsla> {
    Some(match name {
        "" => return None,
        "muted" => theme.muted,
        "accent" => theme.accent,
        "good" => theme.added,
        "bad" => theme.removed,
        "busy" => theme.working,
        other => theme.tint(other),
    })
}

impl Parts {
    pub fn new(
        view: String,
        transcript: Entity<Transcript>,
        gate: Option<Arc<Gate>>,
        page: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut parts = Self {
            view,
            transcript,
            gate,
            is_elsewhere: false,
            page,
            tree: Rc::new(Value::Null),
            width: 440.,
            fields: HashMap::new(),
            drawn: HashSet::new(),
            values: HashMap::new(),
            scrolls: HashMap::new(),
            lists: HashMap::new(),
            widths: HashMap::new(),
            strips: HashMap::new(),
            written: HashMap::new(),
            shots: Default::default(),
            folded: HashMap::new(),
            drawings: HashMap::new(),
            shares: HashMap::new(),
            pulled: None,
            players: HashMap::new(),
            pointed: None,
            menu: None,
            confirming: None,
            cursor: None,
            over: None,
            origin: Rc::default(),
            focus: cx.focus_handle(),
        };
        parts.refresh(cx);
        parts
    }

    pub fn waits_for_pictures(&self) -> bool {
        self.shots.are_loading()
    }

    /// The same view, over the connection of another chat.
    pub fn look_through(&mut self, transcript: Entity<Transcript>) {
        self.transcript = transcript;
    }

    /// Takes over what the bridge said last.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let replica = &self.transcript.read(cx).replica;
        let seen = replica.seen.get(&self.view);
        // What was there stays until there is something else.
        if let Some(seen) = seen.filter(|seen| !seen.tree.is_null()) {
            let shown = seen.shown(replica.is_wide(&self.view));
            if *self.tree != *shown {
                self.tree = Rc::new(shown.into_owned());
            }
        }
        cx.notify();
    }

    fn act(&mut self, action: &Value, value: Value, cx: &mut Context<Self>) {
        self.menu = None;
        if !action.is_null() {
            let view = self.view.clone();
            let left = self.transcript.update(cx, |transcript, _| match transcript.replica.seen.get_mut(&view) {
                Some(seen) => seen.act(action, value),
                None => Some((action.clone(), value)),
            });
            self.refresh(cx);
            if let Some((action, value)) = left {
                cx.emit(PartsEvent::Act { action, value });
            }
        }
        cx.notify();
    }

    fn open_menu(&mut self, items: Vec<Value>, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.menu = Some(Menu { at: at - self.origin.get(), items, asked: None });
        cx.notify();
    }

    fn part(
        &mut self,
        part: &Value,
        at: &str,
        form: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(words) = part.as_str() {
            return div().child(words.to_owned()).into_any_element();
        }
        let key = key_of(part, at);
        match text(part, "type") {
            "column" => self.column(part, &key, form, theme, window, cx),
            "row" => self.row(part, &key, form, theme, window, cx),
            "card" => self.card(part, &key, form, theme, window, cx),
            "section" => self.section(part, &key, form, theme, window, cx),
            "form" => self.form(part, &key, theme, window, cx),
            "split" => self.split(part, &key, theme, window, cx),
            "panes" => self.panes(part, &key, theme, window, cx),
            "tabs" => self.tabs(part, &key, theme, window, cx),
            "empty" => self.empty(part, &key, theme, window, cx),
            "divider" => div().h(px(1.)).w_full().bg(theme.hairline).into_any_element(),
            "space" => div().flex_1().into_any_element(),
            "text" => reading::words(part, theme),
            "markdown" => reading::markdown(part, &key, theme),
            "code" | "diff" => self.written(part, &key, theme, cx),
            "picture" => self.picture(part, &key, theme, cx),
            "media" => self.media(part, &key, theme, window, cx),
            "icon" => {
                let wide = part["size"].as_f64().unwrap_or(16.) as f32;
                let color = tone(text(part, "tone"), theme).unwrap_or(theme.soft);
                ui::icon(ui::known_icon(text(part, "name")), theme).size(px(wide)).text_color(color).into_any_element()
            }
            "badge" => {
                reading::badge(text(part, "text"), text(part, "tone"), text(part, "icon"), theme).into_any_element()
            }
            "progress" => reading::progress(part, theme),
            "chart" => self.chart(part, &key, theme, cx),
            "facts" => self.facts(part, &key, theme, cx),
            "button" => self.button(part, &key, theme, cx),
            "input" | "search" => self.input(part, &key, form, theme, window, cx),
            "toggle" => self.toggle(part, &key, form, theme, cx),
            "choice" => self.choice(part, &key, form, theme, cx),
            "list" => self.list(part, &key, theme, cx),
            "table" => self.table(part, &key, theme, cx),
            "board" => self.board(part, &key, theme, cx),
            "block" => self.block(part, &key, theme, window, cx),
            "drawing" => self.drawing(part, &key, theme, window, cx),
            // From a newer kit, or a mistake that is in the log.
            _ => div().into_any_element(),
        }
    }

    fn children(
        &mut self,
        part: &Value,
        key: &str,
        form: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        children(part).map(|(ix, child)| self.part(child, &format!("{key}/{ix}"), form, theme, window, cx)).collect()
    }

    fn column(
        &mut self,
        part: &Value,
        key: &str,
        form: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_short = |child| {
            matches!(text(child, "type"), "button" | "badge" | "icon")
                || (text(child, "type") == "choice" && child["label"].is_null())
        };
        let sizes: Vec<_> = children(part).map(|(_, child)| (grows(child), is_short(child))).collect();
        let made = self.children(part, key, form, theme, window, cx).into_iter().zip(&sizes);
        let made = made.map(|(child, (grows, is_short))| match grows {
            true => div().flex_1().min_h_0().w_full().flex().flex_col().child(child),
            // As wide as they are, at the start.
            false => div().flex_none().w_full().when(*is_short, |d| d.flex()).child(child),
        });
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(gap(part, 10.)))
            .when(part["pad"] == true, |d| d.p(px(12.)))
            .when(sizes.iter().any(|(grows, _)| *grows), |d| d.flex_1().min_h_0().h_full())
            .children(made)
            .into_any_element()
    }

    fn row(
        &mut self,
        part: &Value,
        key: &str,
        form: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let made = self.children(part, key, form, theme, window, cx);
        let made = made.into_iter().zip(children(part)).map(|(child, (_, kind))| match text(kind, "type") {
            "search" | "input" => div().flex_1().min_w(px(120.)).child(child).into_any_element(),
            _ if kind["grow"] == true || grows(kind) => div().flex_1().min_w_0().child(child).into_any_element(),
            "space" => child,
            // Gives way to what is beside it, rather than push that out.
            "text" | "column" | "" => div().min_w_0().child(child).into_any_element(),
            _ => div().flex_none().child(child).into_any_element(),
        });
        let align = text(part, "align");
        div()
            .w_full()
            .min_w_0()
            .flex()
            .gap(px(gap(part, 8.)))
            .map(|d| if align == "start" { d.items_start() } else { d.items_center() })
            .when(align == "center", |d| d.justify_center())
            .when(align == "end", |d| d.justify_end())
            .when(align == "between", |d| d.justify_between())
            .when(part["wrap"] == true, |d| d.flex_wrap())
            .when(part["pad"] == true, |d| d.p(px(12.)))
            .children(made.collect::<Vec<_>>())
            .into_any_element()
    }

    fn card(
        &mut self,
        part: &Value,
        key: &str,
        form: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (action, hover) = (part["do"].clone(), theme.hover);
        let made = self.children(part, key, form, theme, window, cx);
        div()
            .id(element("card", key))
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .glass(Glass::Card, 13., theme)
            .children(some(part, "title").map(|title| div().font_weight(FontWeight::MEDIUM).child(title.to_owned())))
            .children(made)
            .when(!action.is_null(), |d| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(move |this, _, _, cx| this.act(&action, Value::Null, cx)))
            })
            .into_any_element()
    }

    fn section(
        &mut self,
        part: &Value,
        key: &str,
        form: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let folds = part["folded"].is_boolean();
        let is_folded = folds && self.folded.get(key).copied().unwrap_or(part["folded"] == true);
        let action = part["action"]
            .is_object()
            .then(|| self.part(&part["action"], &format!("{key}/action"), false, theme, window, cx));
        let made = if is_folded { Vec::new() } else { self.children(part, key, form, theme, window, cx) };
        let id = key.to_owned();
        let head = div()
            .id(element("section", key))
            .flex()
            .items_center()
            .gap(px(6.))
            .min_h(px(22.))
            .text_size(ui::words(12.))
            .when(folds, |d| {
                d.cursor_pointer().child(ui::turning_arrow(element("turn", key), !is_folded, theme)).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.folded.insert(id.clone(), !is_folded);
                        cx.notify();
                    }),
                )
            })
            .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.muted).child(text(part, "title").to_owned()))
            .child(div().flex_1().min_w_0().truncate().text_color(theme.faint).child(text(part, "detail").to_owned()))
            .children(action);
        div().w_full().flex().flex_col().gap(px(8.)).child(head).children(made).into_any_element()
    }

    /// A list, and what is chosen in it: side by side, or one after the other.
    fn split(
        &mut self,
        part: &Value,
        key: &str,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_wide = self.width >= WIDE;
        let has_detail = !part["detail"].is_null() && part["detail"] != false;
        let list = (is_wide || !has_detail)
            .then(|| self.part(&part["list"], &format!("{key}/list"), false, theme, window, cx));
        if !has_detail {
            return div().size_full().flex().flex_col().children(list).into_any_element();
        }
        let inner = self.part(&part["detail"], &format!("{key}/detail"), false, theme, window, cx);
        let scroll = self.scrolls.entry(format!("{key}/detail")).or_default().clone();
        let detail = div()
            .id(element("detail", key))
            .size_full()
            .when(!grows(&part["detail"]), |d| d.overflow_y_scroll().track_scroll(&scroll))
            .when(is_wide, |d| d.pl(px(14.)))
            .flex()
            .flex_col()
            .child(inner);
        let back = part["back"].clone();
        let leave = ui::icon_button(element("back", key), if is_wide { "close" } else { "back" }, theme)
            .size(px(24.))
            .on_click(cx.listener(move |this, _, _, cx| this.act(&back, Value::Null, cx)));
        if !is_wide {
            let detail = div().flex_1().min_h_0().child(detail);
            return div().size_full().flex().flex_col().gap(px(4.)).child(leave).child(detail).into_any_element();
        }
        let ratio = part["ratio"].as_f64().unwrap_or(0.5).clamp(0.2, 0.8) as f32;
        let detail = div()
            .relative()
            .size_full()
            .child(detail)
            .child(div().absolute().top_0().right_0().child(leave))
            .into_any_element();
        let left = div().size_full().flex().flex_col().pr(px(8.)).children(list).into_any_element();
        self.beside(key, false, vec![(ratio, left), (1. - ratio, detail)], theme, cx)
    }

    fn tabs(
        &mut self,
        part: &Value,
        key: &str,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let options = list(part, "options");
        let chosen = options.iter().position(|option| option["id"] == part["value"]).unwrap_or(0);
        let tabs = options.iter().enumerate().map(|(ix, option)| {
            let (action, value) = (part["do"].clone(), option["id"].clone());
            let count = Some(said(&option["badge"])).filter(|count| !count.is_empty());
            ui::tab(element("tab", &format!("{key}/{ix}")), "", ix == chosen, theme)
                .children(some(option, "icon").map(|icon| ui::icon(ui::known_icon(icon), theme).size(px(13.))))
                .child(div().min_w_0().truncate().child(text(option, "title").to_owned()))
                .children(
                    count.map(|count| div().ml(px(3.)).text_size(ui::words(11.)).text_color(theme.faint).child(count)),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.act(&action, value.clone(), cx)))
        });
        let tabs = tabs.collect();
        let strip = self.strips.entry(key.to_owned()).or_default();
        div()
            .flex()
            .text_size(ui::words(12.))
            .child(ui::tabs("part-tabs", strip, chosen, tabs, theme, window, cx))
            .into_any_element()
    }

    fn empty(
        &mut self,
        part: &Value,
        key: &str,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let action = part["action"]
            .is_object()
            .then(|| self.part(&part["action"], &format!("{key}/action"), false, theme, window, cx));
        let icon = some(part, "icon")
            .map(|icon| ui::icon(ui::known_icon(icon), theme).size(px(26.)).text_color(theme.faint).mb(px(6.)));
        div()
            .size_full()
            .min_h(px(120.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(5.))
            .p_6()
            .text_center()
            .children(icon)
            .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.soft).child(text(part, "title").to_owned()))
            .child(
                div()
                    .max_w(px(420.))
                    .text_size(ui::words(12.5))
                    .text_color(theme.faint)
                    .child(text(part, "detail").to_owned()),
            )
            .children(action.map(|action| div().mt(px(10.)).child(action)))
            .into_any_element()
    }

    /// Another block, alive, as a part of this one.
    fn block(
        &mut self,
        part: &Value,
        key: &str,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = text(part, "block").to_owned();
        let size = gpui::size(px(self.width), px(part["height"].as_f64().unwrap_or(260.) as f32));
        let inner = self.held(&id, size, true, theme, window, cx);
        let title = some(part, "title").map(|title| {
            let title = div().truncate().text_size(ui::words(12.)).text_color(theme.muted).child(title.to_owned());
            title.flex_none().px(px(11.)).pt(px(8.)).pb(px(2.))
        });
        let room = div().id(element("block", key)).w_full().flex().flex_col().overflow_hidden();
        let room = room.glass(Glass::Card, 11., theme).children(title);
        let room = room.child(div().flex_1().min_h_0().w_full().child(inner));
        if part["grow"] == true { room.flex_1().min_h_0().h_full() } else { room.h(size.height) }.into_any_element()
    }

    /// What is in another block. The page knows how to draw all kinds of them.
    fn held(
        &mut self,
        id: &str,
        size: gpui::Size<Pixels>,
        is_free: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let by = self.view.clone();
        let drawn = self.page.update(cx, |page, cx| page.render_held(&by, id, size, is_free, theme, window, cx));
        drawn.unwrap_or_else(|_| div().into_any_element())
    }

    /// What the plugin does with this key, of what it says in `keys`.
    fn own_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        let held = event.keystroke.modifiers;
        // Letters are for whoever types.
        if self.is_typing(window, cx) && !held.platform && !held.control {
            return false;
        }
        let tree = self.tree.clone();
        let is_it = |key: &Value| {
            let named = Keystroke::parse_with_os(text(key, "key"), crate::keys::HERE);
            named.is_ok_and(|named| named.key == event.keystroke.key && named.modifiers == held)
        };
        let keys = tree["keys"].as_array().map(Vec::as_slice).unwrap_or_default();
        if let Some(key) = keys.iter().find(|key| is_it(key)) {
            self.act(&key["do"], key["value"].clone(), cx);
            return true;
        }
        // What is shared can be undone, whether or not the plugin thought of it.
        let undoes = held.secondary(cx) && !held.alt && event.keystroke.key == "z" && !self.is_typing(window, cx);
        if undoes {
            cx.emit(PartsEvent::Undo { again: held.shift });
        }
        undoes
    }

    /// What the plugin offers for all of the view, below a button in its head.
    pub fn has_menu(&self) -> bool {
        self.tree["menu"].as_array().is_some_and(|menu| !menu.is_empty())
    }

    pub fn show_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.open_menu(list(&self.tree.clone(), "menu"), at, cx);
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.own_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        let held = event.keystroke.modifiers;
        if held.platform || held.control || held.alt || !self.focus.is_focused(window) {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" if self.menu.is_some() => self.menu = None,
            "up" => self.step(-1, cx),
            "down" => self.step(1, cx),
            "left" | "right" if self.cursor.is_some() => self.turn_row(event.keystroke.key == "right", cx),
            "pageup" => self.step(-20, cx),
            "pagedown" => self.step(20, cx),
            "home" => self.step(isize::MIN / 2, cx),
            "end" => self.step(isize::MAX / 2, cx),
            "enter" => self.press_row(cx),
            "/" => {
                let Some(search) = self.search_field(cx) else { return };
                window.focus(&search, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn render_menu(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let high = (menu.items.len() as f32 * 28. + 8.).min(380.);
        let most = f32::from(window.viewport_size().height) - f32::from(self.origin.get().y) - high - 10.;
        let left = f32::from(menu.at.x).min(self.width - 216.).max(4.);
        let hover = theme.active;
        let items = menu.items.iter().enumerate().map(|(ix, item)| {
            let (action, value, form) = (item["do"].clone(), item["value"].clone(), item["form"] == true);
            let field = item["choose"].as_str().map(str::to_owned);
            let question = some(item, "confirm").filter(|_| menu.asked != Some(ix)).is_some();
            let title = if menu.asked == Some(ix) { text(item, "confirm") } else { text(item, "title") };
            let color = if item["danger"] == true || menu.asked == Some(ix) { theme.removed } else { theme.text };
            let icon = some(item, "icon")
                .map(|icon| ui::icon(ui::known_icon(icon), theme).size(px(14.)).text_color(color.opacity(0.8)));
            div()
                .id(ix)
                .reachable(theme)
                .aria_label(title.to_owned())
                .flex_none()
                .h(ui::row(28.))
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(8.))
                .cursor_pointer()
                .text_color(color)
                .hover(move |s| s.bg(hover))
                .child(div().flex_none().size(px(14.)).children(icon))
                .child(div().min_w_0().truncate().child(title.to_owned()))
                .on_click(cx.listener(move |this, _, _, cx| match &field {
                    _ if question => {
                        this.menu.iter_mut().for_each(|menu| menu.asked = Some(ix));
                        cx.notify();
                    }
                    Some(field) => this.choose(field, form, &action, value.clone(), cx),
                    None => this.act(&action, value.clone(), cx),
                }))
        });
        let made = div()
            .id("part-menu")
            .absolute()
            .left(px(left))
            .top(px(f32::from(menu.at.y).min(most).max(4.)))
            .w(px(212.))
            .max_h(px(380.))
            .overflow_y_scroll()
            .p_1()
            .occlude()
            .glass(Glass::Menu, 12., theme)
            .text_size(ui::words(12.5))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = None;
                cx.notify();
            }))
            .children(items.collect::<Vec<_>>());
        Some(made.with_animation("part-menu", crate::motion::fade(), |d, t| d.opacity(t)).into_any_element())
    }
}

impl Render for Parts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(window.appearance());
        let tree = self.tree.clone();
        let fills = grows(&tree);
        self.shots.forget(window, cx);
        let view = self.view.clone();
        self.page.update(cx, |page, _| page.held.begin(&view)).ok();
        let made = (!tree.is_null()).then(|| self.part(&tree, "", false, &theme, window, cx));
        self.forget_fields(window, cx);
        self.forget_players();
        let scroll = self.scrolls.entry(String::new()).or_default().clone();
        let origin = self.origin.clone();
        let menu = self.render_menu(&theme, window, cx);
        div()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .text_size(ui::words(13.))
            .line_height(ui::words(19.))
            .text_color(theme.text)
            // Where it is, since a menu is told in places of the window.
            .child(canvas(move |bounds, _, _| origin.set(bounds.origin), |_, (), _, _| {}).absolute().size_full())
            .child(
                div()
                    .id("parts")
                    .size_full()
                    .flex()
                    .flex_col()
                    .when(!fills, |d| d.overflow_y_scroll().track_scroll(&scroll))
                    .children(made),
            )
            .children(self.pull(cx))
            .children(menu)
    }
}
