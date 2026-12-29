//! Lists, tables and boards. Only the rows in sight are made, so a million is fine.

use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, DragMoveEvent, ExternalDragPayload, ExternalPaths, FileDragPaths,
    FontWeight, ListHorizontalSizingBehavior, MouseButton, MouseDownEvent, ObjectFit, Render, ScrollStrategy,
    SharedString, Stateful, Styled, Window, div, img, prelude::*, px, uniform_list,
};
use serde_json::{Value, json};
use tive_core::gate::Gate;
use tive_core::parts::id_of;

use super::reading::{Shot, badge};
use super::{Parts, PartsEvent, element, find, inside, key_of, list, said, some, text, tone};
use crate::glass::{Glass, Material as _};
use crate::theme::{MONO, SANS, Theme};
use crate::ui;

const ROW: f32 = 28.;
/// With a picture, or a second line.
const TALL: f32 = 46.;
const CELLS: f32 = 26.;
const HEAD: f32 = 28.;
/// Of a letter in a table, as wide as most.
const LETTER: f32 = 7.4;

/// A file on its way out of a list, into a folder, a message, or another app.
#[derive(Clone)]
pub struct DraggedFile {
    pub path: PathBuf,
    name: SharedString,
    /// If it is on another computer, its address, and the copy that is on its way.
    there: Option<(Option<Arc<Gate>>, Copying)>,
}

/// Nothing for files of this computer, and otherwise the way to them, if there is one just now.
pub type Elsewhere = Option<Option<Arc<Gate>>>;
type Copying = Arc<Mutex<Option<Receiver<Option<PathBuf>>>>>;

/// Larger ones are saved with the button, or `tive copy`.
const MOST_DRAGGED: u64 = 200 << 20;
/// How long another app may be kept waiting for one of another computer.
const DRAG_WAITS: Duration = Duration::from_millis(1500);

impl DraggedFile {
    pub fn new(path: PathBuf) -> Self {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        Self { path, name: name.into(), there: None }
    }

    /// One of the computer looked at, see `Workspace::elsewhere`.
    pub fn of(path: PathBuf, elsewhere: Elsewhere) -> Self {
        Self { there: elsewhere.map(|gate| (gate, Copying::default())), ..Self::new(path) }
    }

    /// Someone began to drag it. A copy of one from another computer sets out, should it leave the window.
    pub fn taken(&self) -> Self {
        if let Some((Some(gate), copying)) = &self.there {
            let (address, name) = (gate.address(&self.path.to_string_lossy(), &[]), self.name.to_string());
            let (gate, (done, copy)) = (gate.clone(), channel());
            *copying.lock().unwrap_or_else(PoisonError::into_inner) = Some(copy);
            std::thread::spawn(move || {
                // The way there stays open until that is done.
                let _gate = gate;
                let folder = std::env::temp_dir().join("tive-dragged").join(uuid::Uuid::new_v4().simple().to_string());
                let file = folder.join(name);
                let made = std::fs::create_dir_all(&folder);
                let copied = made.and_then(|()| tive_core::gate::fetch_to(&address, &file, MOST_DRAGGED));
                done.send(copied.is_ok().then_some(file)).ok();
            });
        }
        self.clone()
    }

    /// For other apps.
    pub fn payload(&self) -> Option<ExternalDragPayload> {
        let path = match &self.there {
            None => self.path.clone(),
            Some((_, copying)) => {
                let copy = copying.lock().unwrap_or_else(PoisonError::into_inner).take()?;
                copy.recv_timeout(DRAG_WAITS).ok().flatten()?
            }
        };
        let is_folder = path.metadata().ok()?.is_dir();
        Some(ExternalDragPayload::Files(FileDragPaths::new([(path, is_folder)])))
    }
}

impl Render for DraggedFile {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(window.appearance());
        let chip = div().px(px(10.)).h(ui::row(28.)).flex().items_center().gap(px(7.)).glass(Glass::Menu, 9., &theme);
        chip.font_family(SANS)
            .text_size(ui::words(12.5))
            .text_color(theme.text)
            .child(ui::file_icon(&self.name, &theme).size(px(14.)))
            .child(self.name.clone())
    }
}

/// A card on its way to another column.
#[derive(Clone)]
struct DraggedCard {
    id: Value,
    title: SharedString,
    board: String,
}

impl Render for DraggedCard {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(window.appearance());
        let card = div().w(px(200.)).px(px(11.)).py(px(9.)).glass(Glass::Menu, 11., &theme);
        card.font_family(SANS).text_size(ui::words(12.5)).text_color(theme.text).child(self.title.clone())
    }
}

/// Where a row is, and how it stands out.
struct Place<'a> {
    list: &'a str,
    ix: usize,
    is_tall: bool,
    is_chosen: bool,
    /// Where the arrow keys are.
    is_at: bool,
}

/// How many rows a list has, whether all of them were sent or not.
fn count_of(part: &Value) -> usize {
    let sent = part["items"].as_array().or(part["rows"].as_array()).map(Vec::len);
    sent.unwrap_or_else(|| part["count"].as_u64().unwrap_or(0) as usize)
}

fn sent(part: &Value) -> Option<Rc<Vec<Value>>> {
    part["items"].as_array().or(part["rows"].as_array()).map(|rows| Rc::new(rows.clone()))
}

fn cell_of(row: &Value, ix: usize) -> (String, &Value) {
    let cells = if row.is_array() { row } else { &row["cells"] };
    let cell = &cells[ix];
    if cell.is_object() { (said(&cell["text"]), cell) } else { (said(cell), &Value::Null) }
}

fn pill(of: &Value, theme: &Theme) -> Option<Div> {
    match of {
        Value::Null => None,
        Value::Object(_) => Some(badge(&said(&of["text"]), text(of, "tone"), text(of, "icon"), theme)),
        words => Some(badge(&said(words), "", "", theme)),
    }
}

/// Takes so much of the room that is left, against the others.
fn growing<E: Styled>(mut of: E, share: f32) -> E {
    of.style().flex_grow = Some(share);
    of
}

/// What pressing a row does: its own, or that of the list with its id.
fn does(row: &Value, action: &Value, ix: usize) -> (Value, Value) {
    match &row["do"] {
        Value::Null if row["id"].is_null() => (action.clone(), ix.into()),
        Value::Null => (action.clone(), row["id"].clone()),
        own => (own.clone(), Value::Null),
    }
}

impl Parts {
    fn item(&self, sent: Option<&Vec<Value>>, list: &str, ix: usize, cx: &App) -> Option<Value> {
        match sent {
            Some(rows) => rows.get(ix).cloned(),
            None => self.transcript.read(cx).replica.seen.get(&self.view)?.row(list, ix).cloned(),
        }
    }

    fn want(&mut self, list: &str, range: Range<usize>, cx: &mut Context<Self>) {
        let view = self.view.clone();
        self.transcript.update(cx, |transcript, _| transcript.replica.want_rows(&view, list, range));
        cx.emit(PartsEvent::Flush);
    }

    fn menu_on<E: InteractiveElement>(&self, row: E, menu: Vec<Value>, cx: &mut Context<Self>) -> E {
        if menu.is_empty() {
            return row;
        }
        let open = cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.open_menu(menu.clone(), event.position, cx);
        });
        row.on_mouse_down(MouseButton::Right, open)
    }

    /// Opens the same menu for whoever does not think of the other mouse button.
    fn more(&self, key: &str, menu: &[Value], theme: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let items = menu.to_vec();
        let click = cx.listener(move |this, event: &ClickEvent, _, cx| {
            cx.stop_propagation();
            this.open_menu(items.clone(), event.position(), cx);
        });
        let button = ui::icon_button(element("more", key), "more", theme).size(px(22.)).on_click(click);
        let hidden = div().flex_none().invisible().group_hover("part-row", |s| s.visible());
        (!menu.is_empty()).then(|| hidden.child(button))
    }

    /// Takes files that are dropped on it: from other apps, or from a list beside it.
    fn drops(&self, room: Stateful<Div>, action: Value, theme: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        if action.is_null() {
            return room;
        }
        let (other, tint) = (action.clone(), theme.accent.opacity(0.1));
        room.rounded(px(10.))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(tint))
            .drag_over::<DraggedFile>(move |s, _, _, _| s.bg(tint))
            .on_drop(cx.listener(move |_, paths: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                cx.emit(PartsEvent::Dropped { action: action.clone(), paths: paths.paths().to_vec(), at: None });
            }))
            .on_drop(cx.listener(move |this, file: &DraggedFile, _, cx| {
                cx.stop_propagation();
                this.act(&other, json!([file.path]), cx);
            }))
    }

    pub(super) fn list(&mut self, part: &Value, key: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (count, items, drop, grows) = (count_of(part), sent(part), part["drop"].clone(), part["grow"] == true);
        if count == 0 {
            let words = some(part, "empty").unwrap_or("Nothing here").to_owned();
            let empty = div().id(element("list", key)).w_full().py(px(26.)).flex().justify_center().text_center();
            let empty = empty.text_size(ui::words(12.5)).text_color(theme.faint).child(words);
            return self.drops(empty.when(grows, |d| d.flex_1().h_full()), drop, theme, cx).into_any_element();
        }
        let has_pictures = items.as_ref().is_some_and(|items| items.iter().any(|item| item["picture"].is_string()));
        let is_tall = part["large"] == true || has_pictures;
        let row = if is_tall { TALL } else { ROW };
        let scroll = self.lists.entry(key.to_owned()).or_default().clone();
        let (theme, id, name) = (*theme, key.to_owned(), id_of(part).unwrap_or_default());
        let (action, chosen) = (part["do"].clone(), part["chosen"].clone());
        let make = move |this: &mut Self, range: Range<usize>, _: &mut Window, cx: &mut Context<Self>| {
            if items.is_none() {
                this.want(&name, range.clone(), cx);
            }
            let at = this.cursor.as_ref().filter(|(list, _)| *list == id).map(|(_, ix)| *ix);
            let one = |ix: usize| {
                let Some(item) = this.item(items.as_deref(), &name, ix, cx) else {
                    // On its way.
                    let line = div().h(px(8.)).w(px(90. + 31. * (ix % 5) as f32)).rounded_full().bg(theme.hover);
                    return div().h(px(row)).px(px(10.)).flex().items_center().child(line).into_any_element();
                };
                let is_chosen = !chosen.is_null() && item["id"] == chosen;
                let place = Place { list: &id, ix, is_tall, is_chosen, is_at: at == Some(ix) };
                this.render_item(&item, &place, &action, &theme, cx)
            };
            range.map(one).collect::<Vec<_>>()
        };
        let rows = uniform_list(element("rows", key), count, cx.processor(make)).size_full().track_scroll(&scroll);
        let room = div().id(element("list", key)).w_full().text_size(ui::words(12.5)).child(rows);
        let room = match grows {
            true => room.flex_1().min_h_0().h_full(),
            false => room.h(px((count as f32 * row).min(520.))),
        };
        self.drops(room, drop, &theme, cx).into_any_element()
    }

    /// What stands in front of an item.
    fn sign(&mut self, item: &Value, is_tall: bool, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(path) = some(item, "picture") {
            let picture = match self.shot(path, None, 120, cx) {
                Shot::There(picture) => {
                    img(picture.clone()).size_full().object_fit(ObjectFit::Cover).rounded(px(7.)).into_any_element()
                }
                Shot::Loading => div().size_full().rounded(px(7.)).bg(theme.raised).into_any_element(),
                Shot::Missing => ui::file_icon(path, theme).into_any_element(),
            };
            let room =
                div().flex_none().size(px(if is_tall { 36. } else { 20. })).flex().items_center().justify_center();
            return Some(room.child(picture).into_any_element());
        }
        if let Some(file) = some(item, "file") {
            return Some(ui::file_icon(file, theme).into_any_element());
        }
        let color = tone(text(item, "tone"), theme).unwrap_or(theme.muted);
        some(item, "icon").map(|icon| ui::icon(ui::known_icon(icon), theme).text_color(color).into_any_element())
    }

    fn render_item(
        &mut self,
        item: &Value,
        place: &Place,
        action: &Value,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = *theme;
        let key = format!("{}/{}", place.list, id_of(item).unwrap_or_else(|| place.ix.to_string()));
        let (is_done, menu) = (item["done"] == true, list(item, "menu"));
        let sign = self.sign(item, place.is_tall, &theme, cx);
        let mark = match text(item, "state") {
            "working" => Some(ui::working("part-working", &theme).into_any_element()),
            "waiting" => Some(ui::dot(theme.working).into_any_element()),
            "failed" => Some(ui::dot(theme.removed).into_any_element()),
            "done" => Some(ui::dot(theme.added).into_any_element()),
            _ => None,
        };
        let tick = item["done"].as_bool().map(|done| {
            let ticks = item["onDone"].clone();
            let click = cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.act(&ticks, (!done).into(), cx);
            });
            let icon = ui::icon(if done { "check-circle" } else { "circle" }, &theme);
            let icon = icon.text_color(if done { theme.accent } else { theme.faint });
            let room = div().id(element("tick", &key)).flex_none().size(px(20.)).flex().items_center().justify_center();
            room.cursor_pointer().on_click(click).child(icon)
        });
        let ink = match () {
            () if item["dim"] == true || is_done => theme.faint,
            () if place.is_chosen => theme.text,
            () => theme.soft,
        };
        let title =
            div().truncate().when(is_done, |d| d.line_through()).text_color(ink).child(text(item, "title").to_owned());
        let detail = some(item, "detail")
            .map(|detail| div().min_w_0().truncate().text_color(theme.faint).child(detail.to_owned()));
        let words = div().flex_1().min_w_0();
        let words = match place.is_tall {
            true => words
                .child(title)
                .children(detail.map(|detail| detail.text_size(ui::words(11.5)).line_height(ui::words(16.)))),
            false => {
                words.flex().items_center().gap(px(8.)).child(title).children(detail.map(|detail| detail.flex_1()))
            }
        };
        let note = some(item, "note")
            .map(|note| div().flex_none().text_size(ui::words(11.5)).text_color(theme.faint).child(note.to_owned()));
        // Rows of a tree line up, whether they unfold or not.
        let turn = match item["open"].as_bool() {
            Some(open) => {
                let arrow = ui::turning_arrow(element("turn", &key), open, &theme);
                let turn = item["turn"].clone();
                Some(match turn.is_null() {
                    true => arrow,
                    // It unfolds by itself, whatever pressing the row does.
                    false => div()
                        .id(element("fold", &key))
                        .flex_none()
                        .mx(px(-4.))
                        .px(px(4.))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.act(&turn, Value::Null, cx);
                        }))
                        .child(arrow)
                        .into_any_element(),
                })
            }
            None => item["depth"].is_number().then(|| div().flex_none().w(px(11.)).into_any_element()),
        };
        let (does, value) = does(item, action, place.ix);
        let (own, ix) = (place.list.to_owned(), place.ix);
        let line = div()
            .id(element("item", &key))
            .group("part-row")
            .h_full()
            .pl(px(8. + 14. * item["depth"].as_f64().unwrap_or(0.) as f32))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .when(place.is_chosen, |d| d.glass(Glass::Row, 8., &theme))
            .when(place.is_at && !place.is_chosen, |d| d.bg(theme.active))
            .when(!does.is_null(), |d| {
                let click = cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.cursor = Some((own.clone(), ix));
                    window.focus(&this.focus, cx);
                    this.act(&does, value.clone(), cx);
                });
                d.cursor_pointer()
                    .hover(move |s| s.bg(theme.hover))
                    .active(move |s| s.bg(theme.pressed))
                    .on_click(click)
            })
            .children(tick)
            .children(turn)
            .children(sign)
            .child(words)
            .children(mark)
            .children(pill(&item["badge"], &theme))
            .children(note)
            .children(self.more(&key, &menu, &theme, cx));
        let line = self.menu_on(line, menu, cx);
        let line = match some(item, "drag") {
            Some(path) => line
                .on_drag(
                    DraggedFile::of(path.into(), self.is_elsewhere.then(|| self.gate.clone())),
                    |file, _, _, cx| cx.new(|_| file.taken()),
                )
                .external_drag_payload(|file: &DraggedFile, _, _| file.payload()),
            None => line,
        };
        div().h(px(if place.is_tall { TALL } else { ROW })).w_full().py(px(1.)).child(line).into_any_element()
    }

    pub(super) fn table(&mut self, part: &Value, key: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (count, rows, columns) = (count_of(part), sent(part), list(part, "columns"));
        let title = |column: &Value| column.as_str().unwrap_or_else(|| text(column, "title")).to_owned();
        // As wide as what is in them, and at least as they say.
        let name = id_of(part).unwrap_or_default();
        let sample: Vec<_> = (0..60).filter_map(|ix| self.item(rows.as_deref(), &name, ix, cx)).collect();
        let fits = self.widths.entry(key.to_owned()).or_default();
        let titles: Vec<_> = columns.iter().map(title).collect();
        if fits.0 != titles {
            let least = |column: &Value| column["width"].as_u64().unwrap_or(4) as usize;
            // With room for the arrow of the one it is sorted by.
            let arrow = if part["sort"].is_null() { 1 } else { 3 };
            let letters =
                columns.iter().zip(&titles).map(|(column, title)| least(column).max(title.chars().count() + arrow));
            *fits = (titles.clone(), letters.collect());
        }
        for (ix, letters) in fits.1.iter_mut().enumerate() {
            // They only become wider, as others are scrolled to.
            let longest = sample.iter().map(|row| cell_of(row, ix).0.chars().count()).max().unwrap_or(0);
            *letters = longest.min(44).max(*letters);
        }
        let widths: Vec<f32> = fits.1.iter().map(|letters| *letters as f32 * LETTER + 22.).collect();
        let whole: f32 = widths.iter().sum();
        let scroll = self.lists.entry(key.to_owned()).or_default().clone();
        let aside = scroll.0.borrow().base_handle.offset().x;
        // What is left over goes to those with words in them, as much as each has: numbers stay together.
        let has_words = |column: &Value| text(column, "align") != "end" && column["mono"] != true;
        let none = !columns.iter().any(has_words);
        let shares = columns.iter().zip(&widths).enumerate().map(|(ix, (column, width))| {
            let takes = has_words(column) || (none && ix + 1 == columns.len());
            if takes { *width } else { 0. }
        });
        let shares: Rc<Vec<f32>> = Rc::new(shares.collect());
        let heads = columns.iter().enumerate().map(|(ix, column)| {
            let by = if column["id"].is_null() { title(column).into() } else { column["id"].clone() };
            let (sort, sorted) = (part["sort"].clone(), text(column, "sorted"));
            let arrow = if sorted == "down" { "arrow-down" } else { "arrow-up" };
            div()
                .id(element("head", &format!("{key}/{ix}")))
                .flex_none()
                .w(px(widths[ix]))
                .map(|d| growing(d, shares[ix]))
                .h_full()
                .px(px(11.))
                .flex()
                .items_center()
                .gap(px(4.))
                .when(text(column, "align") == "end", |d| d.justify_end())
                .text_color(if sorted.is_empty() { theme.muted } else { theme.text })
                .child(div().truncate().child(title(column)))
                .when(!sorted.is_empty(), |d| d.child(ui::icon(arrow, theme).size(px(11.))))
                .when(!sort.is_null(), |d| {
                    d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.act(&sort, by.clone(), cx)))
                })
        });
        let heads: Vec<_> = heads.collect();
        let head = div().relative().left(aside).h_full().w(px(whole)).min_w_full().flex().text_size(ui::words(11.5));
        let head = head.font_weight(FontWeight::MEDIUM).children(heads);
        let head = div()
            .flex_none()
            .h(px(HEAD))
            .w_full()
            .overflow_hidden()
            .border_b_1()
            .border_color(theme.hairline)
            .child(head);
        let (theme, id) = (*theme, key.to_owned());
        let (action, chosen) = (part["do"].clone(), part["chosen"].clone());
        let make = move |this: &mut Self, range: Range<usize>, _: &mut Window, cx: &mut Context<Self>| {
            if rows.is_none() {
                this.want(&name, range.clone(), cx);
            }
            let at = this.cursor.as_ref().filter(|(list, _)| *list == id).map(|(_, ix)| *ix);
            let one = |ix: usize| {
                let row = this.item(rows.as_deref(), &name, ix, cx).unwrap_or_default();
                let (does, value) = does(&row, &action, ix);
                let is_chosen = !chosen.is_null() && (row["id"] == chosen || value == chosen);
                let own = id.clone();
                let cells = widths.iter().zip(&columns).enumerate().map(|(nth, (width, column))| {
                    let (words, cell) = cell_of(&row, nth);
                    let color = tone(text(cell, "tone"), &theme).unwrap_or(theme.soft);
                    let icon = some(cell, "icon")
                        .map(|icon| ui::icon(ui::known_icon(icon), &theme).size(px(13.)).text_color(color));
                    div()
                        .flex_none()
                        .w(px(*width))
                        .map(|d| growing(d, shares[nth]))
                        .px(px(11.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .when(text(column, "align") == "end", |d| d.justify_end())
                        .when(column["mono"] == true, |d| d.font_family(MONO).text_size(ui::words(12.)))
                        .when(cell["strong"] == true, |d| d.font_weight(FontWeight::MEDIUM))
                        .text_color(color)
                        .children(icon)
                        .child(div().truncate().child(words.replace('\n', " ")))
                });
                let line = div()
                    .id(ix)
                    .h(px(CELLS))
                    .w(px(whole))
                    .min_w_full()
                    .flex()
                    .items_center()
                    .when(ix % 2 == 1, |d| d.bg(theme.hover.opacity(0.45)))
                    .when(at == Some(ix), |d| d.bg(theme.active))
                    .when(is_chosen, |d| d.bg(theme.selection))
                    .when(!does.is_null(), |d| {
                        let click = cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.cursor = Some((own.clone(), ix));
                            window.focus(&this.focus, cx);
                            this.act(&does, value.clone(), cx);
                        });
                        d.cursor_pointer().hover(move |s| s.bg(theme.hover)).on_click(click)
                    })
                    .children(cells);
                this.menu_on(line, list(&row, "menu"), cx).into_any_element()
            };
            range.map(one).collect::<Vec<_>>()
        };
        let body = uniform_list(element("rows", key), count, cx.processor(make))
            .size_full()
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .track_scroll(&scroll);
        let empty = (count == 0).then(|| {
            let words = some(part, "empty").unwrap_or("No rows").to_owned();
            div()
                .absolute()
                .inset_0()
                .pt(px(HEAD))
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.faint)
                .child(words)
        });
        let room = div().relative().w_full().flex().flex_col().glass(Glass::Card, 11., &theme).overflow_hidden();
        let room =
            room.text_size(ui::words(12.5)).child(head).child(div().flex_1().min_h_0().child(body)).children(empty);
        match part["grow"] == true {
            true => room.flex_1().min_h_0().h_full().into_any_element(),
            false => room.h(px((count.max(2) as f32 * CELLS + HEAD + 2.).min(460.))).into_any_element(),
        }
    }

    pub(super) fn board(&mut self, part: &Value, key: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let columns = list(part, "columns");
        let wide = ((self.width - 24.) / columns.len().max(1) as f32 - 8.).clamp(196., 320.);
        let made: Vec<_> = columns.iter().map(|column| self.board_column(part, column, key, wide, theme, cx)).collect();
        let room = div().id(element("board", key)).size_full().min_h(px(260.)).overflow_x_scroll();
        room.flex().gap(px(8.)).text_size(ui::words(12.5)).children(made).into_any_element()
    }

    fn board_column(
        &mut self,
        part: &Value,
        column: &Value,
        key: &str,
        wide: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, items) = (said(&column["id"]), list(column, "items"));
        let own = format!("{key}/{id}");
        let is_over = self.over.as_ref().is_some_and(|(board, over)| board == key && *over == id);
        let cards =
            items.iter().enumerate().map(|(at, item)| self.board_card(part, item, &column["id"], at, key, theme, cx));
        let cards: Vec<_> = cards.collect();
        let scroll = self.scrolls.entry(own.clone()).or_default().clone();
        let adds = part["add"].clone();
        let to = column["id"].clone();
        let add = (!adds.is_null()).then(|| {
            let button = ui::icon_button(element("add", &own), "plus", theme).size(px(22.));
            button.on_click(cx.listener(move |this, _, _, cx| this.act(&adds, to.clone(), cx)))
        });
        let head = div()
            .flex_none()
            .h(ui::row(34.))
            .pl(px(12.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(7.))
            .text_size(ui::words(12.))
            .child(ui::dot(tone(text(column, "tone"), theme).unwrap_or(theme.muted)))
            .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.soft).child(text(column, "title").to_owned()))
            .child(div().flex_1().text_color(theme.faint).child(items.len().to_string()))
            .children(add);
        let here = (key.to_owned(), id);
        let held = cx.listener(move |this, moved: &DragMoveEvent<DraggedCard>, _, cx| {
            let is_here = moved.bounds.contains(&moved.event.position);
            let was_here = this.over.as_ref() == Some(&here);
            if is_here != was_here {
                this.over = is_here.then(|| here.clone());
                cx.notify();
            }
        });
        let body = div().id(element("column", &own)).flex_1().min_h_0().overflow_y_scroll().track_scroll(&scroll);
        div()
            .flex_none()
            .w(px(wide))
            .h_full()
            .flex()
            .flex_col()
            .rounded(px(13.))
            .bg(if is_over { theme.accent.opacity(0.07) } else { theme.hover.opacity(0.5) })
            .on_drag_move(held)
            .on_drop(self.takes_card(part, &column["id"], items.len(), key, cx))
            .child(head)
            .child(body.px(px(7.)).pb(px(8.)).flex().flex_col().gap(px(6.)).children(cards))
            .into_any_element()
    }

    fn takes_card(
        &self,
        part: &Value,
        to: &Value,
        at: usize,
        board: &str,
        cx: &mut Context<Self>,
    ) -> impl Fn(&DraggedCard, &mut Window, &mut App) + 'static {
        let (moves, to, board) = (part["move"].clone(), to.clone(), board.to_owned());
        cx.listener(move |this, card: &DraggedCard, _, cx| {
            cx.stop_propagation();
            this.over = None;
            cx.notify();
            if card.board == board {
                this.act(&moves, json!({"id": card.id, "to": to, "at": at}), cx);
            }
        })
    }

    #[expect(clippy::too_many_arguments, reason = "where a card is takes that many words")]
    fn board_card(
        &mut self,
        part: &Value,
        item: &Value,
        column: &Value,
        at: usize,
        key: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let own = format!("{key}/{}", said(&item["id"]));
        let title: SharedString = text(item, "title").to_owned().into();
        let (does, value) = does(item, &part["do"], at);
        // For whoever does not drag.
        let others = part["columns"].as_array().into_iter().flatten().filter(|to| to["id"] != *column);
        let ways = others.filter(|_| !part["move"].is_null()).map(|to| {
            let moved = json!({"id": item["id"], "to": to["id"], "at": 0});
            json!({"title": format!("Move to {}", text(to, "title")), "icon": "right", "do": part["move"], "value": moved})
        });
        let menu: Vec<_> = ways.chain(list(item, "menu")).collect();
        let dragged = DraggedCard { id: item["id"].clone(), title: title.clone(), board: key.to_owned() };
        let (hover, line) = (theme.hover, theme.accent);
        let detail = some(item, "detail").map(|detail| {
            let detail = div().line_clamp(3).child(detail.to_owned());
            detail.text_size(ui::words(11.5)).line_height(ui::words(16.)).text_color(theme.muted)
        });
        let (badge, note) = (pill(&item["badge"], theme), some(item, "note").map(str::to_owned));
        let foot = (badge.is_some() || note.is_some()).then(|| {
            let foot = div().flex().items_center().gap(px(6.)).text_size(ui::words(11.5)).text_color(theme.faint);
            foot.children(badge).children(note)
        });
        let card = div()
            .id(element("board-card", &own))
            .group("part-row")
            .relative()
            .flex_none()
            .w_full()
            .px(px(11.))
            .py(px(9.))
            .flex()
            .flex_col()
            .gap(px(5.))
            .glass(Glass::Card, 11., theme)
            .hover(move |s| s.bg(hover))
            .when(!does.is_null(), |d| {
                d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.act(&does, value.clone(), cx)))
            })
            .when(!part["move"].is_null(), |d| {
                d.on_drag(dragged, |card, _, _, cx| cx.new(|_| card.clone()))
                    .drag_over::<DraggedCard>(move |s, _, _, _| s.border_t_2().border_color(line))
                    .on_drop(self.takes_card(part, column, at, key, cx))
            })
            .child(div().pr(px(18.)).text_color(theme.text).child(title))
            .children(detail)
            .children(foot)
            .children(self.more(&own, &menu, theme, cx).map(|more| more.absolute().top(px(5.)).right(px(5.))));
        self.menu_on(card, menu, cx).into_any_element()
    }

    /// Moves along the list that was used last, or the first there is.
    pub(super) fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        fn lists(part: &Value, at: &str, found: &mut Vec<(String, usize)>) {
            let key = key_of(part, at);
            if matches!(text(part, "type"), "list" | "table") && count_of(part) > 0 {
                found.push((key.clone(), count_of(part)));
            }
            inside(part, &key).into_iter().for_each(|(child, at)| lists(child, &at, found));
        }
        let mut found = Vec::new();
        lists(&self.tree.clone(), "", &mut found);
        let now = self.cursor.take();
        let used = now.as_ref().and_then(|(list, _)| found.iter().find(|(key, _)| key == list)).or(found.first());
        let Some((key, count)) = used.cloned() else { return };
        let now = now.filter(|(list, _)| *list == key).map(|(_, ix)| ix);
        let next = now.map_or(0, |ix| ix.saturating_add_signed(by)).min(count - 1);
        if let Some(scroll) = self.lists.get(&key) {
            scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        }
        self.cursor = Some((key, next));
        cx.notify();
    }

    /// Unfolds the row where the arrow keys are, or folds it: then, if it is not open, the one it lies in.
    pub(super) fn turn_row(&mut self, open: bool, cx: &mut Context<Self>) {
        let (tree, Some((key, ix))) = (self.tree.clone(), self.cursor.clone()) else { return };
        let Some(items) = find(&tree, "", &key).and_then(sent) else { return };
        let Some(row) = items.get(ix) else { return };
        if row["open"] == !open && row["turn"].is_object() {
            return self.act(&row["turn"].clone(), Value::Null, cx);
        }
        let depth = |row: &Value| row["depth"].as_u64().unwrap_or(0);
        let above = items[..ix].iter().rposition(|above| depth(above) < depth(row));
        if let Some(above) = above.filter(|_| !open) {
            self.step(above as isize - ix as isize, cx);
        }
    }

    /// Return, on the row where the arrow keys are.
    pub(super) fn press_row(&mut self, cx: &mut Context<Self>) {
        let (tree, Some((key, ix))) = (self.tree.clone(), self.cursor.clone()) else { return };
        let Some(part) = find(&tree, "", &key) else { return };
        let name = id_of(part).unwrap_or_default();
        let Some(row) = self.item(sent(part).as_deref(), &name, ix, cx) else { return };
        let (does, value) = does(&row, &part["do"], ix);
        self.act(&does, value, cx);
    }
}
