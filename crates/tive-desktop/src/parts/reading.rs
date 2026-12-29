//! Parts to look at: text, code, pictures.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, Div, FontStyle, FontWeight, HighlightStyle, InteractiveText,
    ListHorizontalSizingBehavior, ObjectFit, RenderImage, ScrollStrategy, SharedString, StrikethroughStyle, StyledText,
    Window, div, img, prelude::*, px, uniform_list,
};
use serde_json::Value;
use tive_core::highlight::{self, Token};
use tive_core::markdown::{self, Marker, Rich};
use tive_core::{diff, gate};

use super::{Parts, PartsEvent, element, list, said, some, text, tone};
use crate::glass::{Glass, Material as _};
use crate::theme::{MONO, Theme};
use crate::ui;

/// A line of code.
const HIGH: f32 = 19.;

pub enum Shot {
    Loading,
    There(Arc<RenderImage>),
    Missing,
}

/// Pictures by their address, as many as one could look at.
#[derive(Default)]
pub struct Shots {
    all: HashMap<String, (Shot, u64)>,
    /// Counts what was drawn, to know what was not for the longest time.
    turn: u64,
}

const MOST_SHOTS: usize = 400;

impl Shots {
    pub fn are_loading(&self) -> bool {
        self.all.values().any(|(shot, _)| matches!(shot, Shot::Loading))
    }

    pub fn forget(&mut self, window: &mut Window, cx: &mut App) {
        self.turn += 1;
        if self.all.len() <= MOST_SHOTS {
            return;
        }
        let mut turns: Vec<_> = self.all.values().map(|(_, turn)| *turn).collect();
        turns.sort_unstable();
        // Those in sight stay, however many they are.
        let oldest = turns[self.all.len() - MOST_SHOTS * 3 / 4].min(self.turn - 1);
        for (_, (shot, _)) in self.all.extract_if(|_, (shot, turn)| *turn < oldest && !matches!(shot, Shot::Loading)) {
            if let Shot::There(picture) = shot {
                cx.drop_image(picture, Some(window));
            }
        }
    }
}

/// Lines with colors, made once for each text.
pub struct Written {
    print: u64,
    lines: Rc<Vec<Line>>,
}

struct Line {
    text: SharedString,
    colors: Vec<(Range<usize>, Token)>,
    number: String,
    kind: Option<diff::Kind>,
}

fn print_of(part: &Value) -> u64 {
    let mut print = DefaultHasher::new();
    (text(part, "text"), text(part, "language"), text(part, "path"), part["start"].as_u64()).hash(&mut print);
    print.finish()
}

fn code_lines(part: &Value) -> Vec<Line> {
    let start = part["start"].as_u64().unwrap_or(1);
    let lines = highlight::lines(text(part, "text"), text(part, "language")).into_iter().enumerate();
    lines
        .map(|(ix, (text, colors))| Line {
            text: text.into(),
            colors,
            number: (start + ix as u64).to_string(),
            kind: None,
        })
        .collect()
}

/// What changed, in the colors of its language. Both sides are colored on their own, as
/// what was taken out would otherwise confuse what is there now.
fn changed_lines(part: &Value) -> Vec<Line> {
    let language = text(part, "path").rsplit('.').next().unwrap_or_default();
    let changes = diff::parse(text(part, "text"));
    let side = |without: diff::Kind| {
        let of = changes.iter().map(|line| if line.kind == without { "" } else { line.text.as_str() });
        highlight::lines(&of.collect::<Vec<_>>().join("\n"), language)
    };
    let (old, new) = (side(diff::Kind::Added), side(diff::Kind::Removed));
    let sides = old.into_iter().zip(new);
    let lines = changes.iter().zip(sides).map(|(line, (old, new))| {
        let (text, colors) = if line.kind == diff::Kind::Removed { old } else { new };
        let is_gap = line.kind == diff::Kind::Gap;
        let hidden = if line.number == 1 { "1 line".to_owned() } else { format!("{} lines", line.number) };
        Line {
            text: if is_gap { hidden.into() } else { text.into() },
            colors: if is_gap { Vec::new() } else { colors },
            number: if is_gap { "⋯".into() } else { line.number.to_string() },
            kind: Some(line.kind),
        }
    });
    lines.collect()
}

fn styled(text: SharedString, colors: &[(Range<usize>, Token)], theme: &Theme) -> StyledText {
    let color = |token| HighlightStyle { color: Some(theme.token(token)), ..HighlightStyle::default() };
    let colors: Vec<_> = colors.iter().map(|(range, token)| (range.clone(), color(*token))).collect();
    StyledText::new(text).with_highlights(colors)
}

pub fn words(part: &Value, theme: &Theme) -> AnyElement {
    let (points, line, weight) = match text(part, "size") {
        "small" => (12., 17., FontWeight::NORMAL),
        "heading" => (15., 21., FontWeight::SEMIBOLD),
        "title" => (20., 27., FontWeight::SEMIBOLD),
        "large" => (30., 38., FontWeight::SEMIBOLD),
        _ => (13., 19., FontWeight::NORMAL),
    };
    let align = text(part, "align");
    div()
        .min_w_0()
        .text_size(px(points))
        .line_height(px(line))
        .font_weight(if part["strong"] == true { FontWeight::SEMIBOLD } else { weight })
        .text_color(tone(text(part, "tone"), theme).unwrap_or(theme.text))
        .when(part["mono"] == true, |d| d.font_family(MONO).text_size(px(points - 0.5)))
        .when(align == "center", |d| d.text_center())
        .when(align == "end", |d| d.text_right())
        .map(|d| match part["lines"].as_u64() {
            Some(1) => d.truncate(),
            Some(lines) => d.line_clamp(lines as usize),
            None => d,
        })
        .child(said(&part["text"]))
        .into_any_element()
}

pub fn badge(words: &str, tint: &str, icon: &str, theme: &Theme) -> Div {
    let color = tone(tint, theme);
    let icon = Some(icon).filter(|icon| !icon.is_empty());
    let icon =
        icon.map(|icon| ui::icon(ui::known_icon(icon), theme).size(px(11.)).text_color(color.unwrap_or(theme.muted)));
    div()
        .flex_none()
        .h(px(19.))
        .px(px(7.))
        .flex()
        .items_center()
        .gap(px(4.))
        .rounded(px(6.))
        .bg(color.map_or(theme.active, |color| color.opacity(0.16)))
        .text_size(ui::words(11.))
        .line_height(ui::words(15.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color.unwrap_or(theme.soft))
        .children(icon)
        .child(div().max_w(px(220.)).truncate().child(words.to_owned()))
}

pub fn progress(part: &Value, theme: &Theme) -> AnyElement {
    let label = some(part, "label")
        .map(|label| div().text_size(ui::words(12.)).text_color(theme.muted).child(label.to_owned()));
    let color = tone(text(part, "tone"), theme).unwrap_or(theme.accent);
    let Some(share) = part["value"].as_f64() else {
        let row = div().w_full().py(px(18.)).flex().flex_col().items_center().gap(px(9.));
        return row.child(ui::working("part-progress", theme)).children(label).into_any_element();
    };
    let bar = div().h_full().w(gpui::relative(share.clamp(0., 1.) as f32)).rounded_full().bg(color);
    let well = div().w_full().h(px(5.)).rounded_full().bg(theme.active).child(bar);
    div().w_full().flex().flex_col().gap(px(6.)).children(label).child(well).into_any_element()
}

fn rich(rich: &Rich, key: &str, theme: &Theme) -> AnyElement {
    let styles = rich.spans.iter().map(|span| {
        let style = HighlightStyle {
            font_weight: span.style.bold.then_some(FontWeight::SEMIBOLD),
            font_style: span.style.italic.then_some(FontStyle::Italic),
            strikethrough: span.style.strike.then(|| StrikethroughStyle { thickness: px(1.), color: None }),
            background_color: span.style.code.then_some(theme.active),
            color: span.link.is_some().then_some(theme.accent),
            ..HighlightStyle::default()
        };
        (span.range.clone(), style)
    });
    let styled = StyledText::new(rich.text.clone()).with_highlights(styles.collect::<Vec<_>>());
    // Only the web: a plugin has other ways to open what is on the computer.
    let links = rich.spans.iter().filter_map(|span| Some((span.range.clone(), span.link.clone()?)));
    let links: Vec<_> = links.filter(|(_, link)| tive_core::links::is_web(link)).collect();
    let shown: Vec<_> = links.iter().map(|(range, _)| rich.text[range.clone()].to_owned()).collect();
    let ranges = links.iter().map(|(range, _)| range.clone()).collect();
    InteractiveText::new(element("rich", key), styled)
        .on_click(ranges, move |ix, window, cx| crate::follow::follow(&shown[ix], &links[ix].1, window, cx))
        .into_any_element()
}

pub fn markdown(part: &Value, key: &str, theme: &Theme) -> AnyElement {
    let blocks = markdown::parse_page(text(part, "text"));
    let blocks = blocks.iter().enumerate().map(|(ix, block)| {
        let key = format!("{key}/{ix}");
        match block {
            markdown::Block::Paragraph(text) => rich(text, &key, theme),
            markdown::Block::Heading { level, text } => {
                let points = [19., 16., 14., 13.][usize::from(*level).clamp(1, 4) - 1];
                let line = div().pt(px(5.)).text_size(px(points)).line_height(px(points * 1.35));
                line.font_weight(FontWeight::SEMIBOLD).child(rich(text, &key, theme)).into_any_element()
            }
            markdown::Block::Item { depth, marker, text } => {
                let mark = match marker {
                    Marker::Bullet => "•".to_owned(),
                    Marker::Number(number) => format!("{number}."),
                    Marker::Task(done) => if *done { "☑" } else { "☐" }.to_owned(),
                    Marker::None => String::new(),
                };
                div()
                    .pl(px(16. * f32::from(*depth)))
                    .flex()
                    .gap(px(7.))
                    .child(div().flex_none().min_w(px(12.)).text_color(theme.muted).child(mark))
                    .child(div().flex_1().min_w_0().child(rich(text, &key, theme)))
                    .into_any_element()
            }
            markdown::Block::Quote(text) => {
                let quote = div().pl(px(11.)).border_l_2().border_color(theme.active).text_color(theme.soft);
                quote.child(rich(text, &key, theme)).into_any_element()
            }
            markdown::Block::Code { text, tokens, .. } => div()
                .id(element("fence", &key))
                .p(px(11.))
                .glass(Glass::Card, 11., theme)
                .overflow_x_scroll()
                .font_family(MONO)
                .text_size(ui::words(12.))
                .line_height(ui::words(18.))
                .text_color(theme.soft)
                .child(styled(text.clone().into(), tokens, theme))
                .into_any_element(),
            markdown::Block::Table { rows } => {
                let rows = rows.iter().enumerate().map(|(row, cells)| {
                    let cells = cells.iter().enumerate().map(|(ix, cell)| {
                        let cell = rich(cell, &format!("{key}/{row}/{ix}"), theme);
                        let room = div().flex_1().min_w_0().px(px(9.)).py(px(6.));
                        room.when(row == 0, |d| d.font_weight(FontWeight::SEMIBOLD)).child(cell)
                    });
                    div()
                        .flex()
                        .when(row > 0, |d| d.border_t_1().border_color(theme.hairline))
                        .children(cells.collect::<Vec<_>>())
                });
                div().glass(Glass::Card, 11., theme).children(rows.collect::<Vec<_>>()).into_any_element()
            }
            markdown::Block::Picture { about, .. } | markdown::Block::Sound { about, .. } => {
                div().text_color(theme.faint).child(about.clone()).into_any_element()
            }
            markdown::Block::Rule => div().my(px(4.)).h(px(1.)).bg(theme.hairline).into_any_element(),
        }
    });
    let blocks: Vec<_> = blocks.collect();
    div().w_full().flex().flex_col().gap(px(8.)).line_height(ui::words(20.)).children(blocks).into_any_element()
}

impl Parts {
    /// Code, or what changed in it. Only the lines in sight are made.
    pub(super) fn written(&mut self, part: &Value, key: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let print = print_of(part);
        let scroll = self.lists.entry(key.to_owned()).or_default().clone();
        if self.written.get(key).is_none_or(|written| written.print != print) {
            let lines = if text(part, "type") == "diff" { changed_lines(part) } else { code_lines(part) };
            if part["follow"] == true && !lines.is_empty() {
                scroll.scroll_to_item(lines.len() - 1, ScrollStrategy::Bottom);
            }
            self.written.insert(key.to_owned(), Written { print, lines: Rc::new(lines) });
        }
        let lines = self.written[key].lines.clone();
        let longest = lines.iter().enumerate().max_by_key(|(_, line)| line.text.len()).map(|(ix, _)| ix);
        let digits = lines.iter().map(|line| line.number.chars().count()).max().unwrap_or(1).max(2) as f32;
        let (theme, count) = (*theme, lines.len());
        let line = move |ix: usize| {
            let line = &lines[ix];
            let is_gap = line.kind == Some(diff::Kind::Gap);
            let tint = match line.kind {
                Some(diff::Kind::Added) => theme.added.opacity(0.12),
                Some(diff::Kind::Removed) => theme.removed.opacity(0.11),
                Some(diff::Kind::Gap) => theme.hover,
                _ => gpui::transparent_black(),
            };
            let number = div().flex_none().w(px(16. + 7.2 * digits)).pr(px(10.)).text_right().text_color(theme.faint);
            // An empty text would have no height.
            let words: SharedString = if line.text.is_empty() { " ".into() } else { line.text.clone() };
            let words = styled(words, &line.colors, &theme);
            div().h(px(HIGH)).min_w_full().flex().bg(tint).child(number.child(line.number.clone())).child(
                div().flex_none().pr_4().whitespace_nowrap().when(is_gap, |d| d.text_color(theme.faint)).child(words),
            )
        };
        let rows = uniform_list(
            element("code", key),
            count,
            cx.processor(move |_, range: Range<usize>, _, _| range.map(&line).collect::<Vec<_>>()),
        )
        .size_full()
        .with_width_from_item(longest)
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .track_scroll(&scroll)
        .font_family(MONO)
        .text_size(ui::words(12.))
        .line_height(px(HIGH))
        .text_color(theme.soft);
        let room = div().w_full().py(px(6.)).glass(Glass::Card, 11., &theme).overflow_hidden().child(rows);
        match part["grow"] == true {
            true => room.flex_1().min_h_0().h_full().into_any_element(),
            false => room.h(px((count as f32 * HIGH + 13.).min(420.))).into_any_element(),
        }
    }

    pub(super) fn picture(&mut self, part: &Value, key: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (path, entry) = (text(part, "path").to_owned(), some(part, "entry").map(str::to_owned));
        let (action, fills) = (part["do"].clone(), part["grow"] == true);
        let side = part["side"].as_u64().unwrap_or(if fills { 2000 } else { 900 });
        let high = part["height"].as_f64().map(|height| height as f32);
        let round = if part["round"] == true { 999. } else { 10. };
        let inner = match self.shot(&path, entry.as_deref(), side, cx) {
            Shot::There(picture) => {
                let fit = if high.is_some() { ObjectFit::Cover } else { ObjectFit::ScaleDown };
                let picture = img(picture.clone()).max_w_full().object_fit(fit).rounded(px(round));
                match high {
                    Some(high) => picture.h(px(high)).into_any_element(),
                    None if fills => picture.size_full().into_any_element(),
                    None => picture.max_h(px(360.)).into_any_element(),
                }
            }
            Shot::Loading => {
                div().h(px(high.unwrap_or(120.))).w_full().rounded(px(10.)).bg(theme.raised).into_any_element()
            }
            Shot::Missing => {
                let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
                let about = some(part, "alt").unwrap_or(name).to_owned();
                let row = div().py(px(8.)).flex().items_center().gap(px(7.)).text_color(theme.faint);
                row.child(ui::file_icon(&path, theme)).child(about).into_any_element()
            }
        };
        div()
            .id(element("picture", key))
            .when(fills, |d| d.size_full().min_h_0())
            .flex()
            .justify_center()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| match action.is_null() {
                true => cx.emit(PartsEvent::Look { path: path.clone(), entry: entry.clone(), is_picture: true }),
                false => this.act(&action, Value::Null, cx),
            }))
            .child(inner)
            .into_any_element()
    }

    /// A picture of a file, asked for when it is first drawn.
    pub(super) fn shot(&mut self, path: &str, entry: Option<&str>, side: u64, cx: &mut Context<Self>) -> &Shot {
        let key = format!("{path}\n{}\n{side}", entry.unwrap_or_default());
        let turn = self.shots.turn;
        if !self.shots.all.contains_key(&key) {
            let thumb = side.to_string();
            let more: Vec<_> = [("thumb", Some(&*thumb)), ("entry", entry)]
                .into_iter()
                .filter_map(|(key, value)| Some((key, value?)))
                .collect();
            let address = self.gate.as_ref().map(|gate| gate.address(path, &more));
            self.shots.all.insert(key.clone(), (if address.is_some() { Shot::Loading } else { Shot::Missing }, turn));
            if let Some(address) = address {
                let (id, most) = (key.clone(), side as f32);
                let load = async move { crate::transcript::picture_of(&gate::fetch(&address).ok()?, (most, most)) };
                let load = cx.background_executor().spawn(load);
                cx.spawn(async move |this, cx| {
                    let picture = load.await;
                    this.update(cx, |this, cx| {
                        this.shots.all.insert(id, (picture.map_or(Shot::Missing, Shot::There), turn));
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
        }
        let (shot, seen) = self.shots.all.entry(key).or_insert((Shot::Missing, turn));
        *seen = turn;
        shot
    }

    pub(super) fn facts(&mut self, part: &Value, key: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let rows = list(part, "items").into_iter().enumerate().map(|(ix, item)| {
            let action = item["do"].clone();
            let usual = if action.is_null() { theme.text } else { theme.accent };
            let value = div().flex_1().min_w_0().text_color(tone(text(&item, "tone"), theme).unwrap_or(usual));
            div()
                .id(element("fact", &format!("{key}/{ix}")))
                .flex()
                .gap(px(12.))
                .child(div().flex_none().w(px(112.)).truncate().text_color(theme.muted).child(said(&item["label"])))
                .child(
                    value
                        .when(item["mono"] == true, |d| d.font_family(MONO).text_size(ui::words(12.)))
                        .child(said(&item["value"])),
                )
                .when(!action.is_null(), |d| {
                    d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.act(&action, Value::Null, cx)))
                })
        });
        let rows: Vec<_> = rows.collect();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_size(ui::words(12.5))
            .line_height(ui::words(18.))
            .children(rows)
            .into_any_element()
    }
}
