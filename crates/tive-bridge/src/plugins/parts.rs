//! The parts that a view can be made of, and what is wrong with one: whoever writes a
//! plugin reads that in its log, rather than wonder why something does not show.

use std::collections::BTreeSet;

use serde_json::Value;

/// More than this is a mistake, and slow on every phone.
pub const LARGEST: usize = 4 << 20;
const DEEPEST: usize = 40;

/// Each part and what can be said about it. All can have `id`, `grow` and `type`.
pub const PARTS: &[(&str, &str)] = &[
    ("column", "children gap pad"),
    ("row", "children gap align wrap pad"),
    ("card", "children title do pad"),
    ("section", "children title detail action folded"),
    ("split", "list detail back ratio"),
    ("panes", "items column"),
    ("tabs", "options value do screen"),
    ("divider", ""),
    ("space", ""),
    ("text", "text size tone strong mono lines select align"),
    ("markdown", "text"),
    ("code", "text language start follow"),
    ("diff", "text path"),
    ("picture", "path entry side alt do round height"),
    ("media", "path entry title height loop ended"),
    ("icon", "name tone size"),
    ("badge", "text tone icon"),
    ("progress", "value label tone"),
    ("chart", "kind series labels height unit stacked low high marks plain do"),
    ("facts", "items"),
    ("empty", "title detail icon action"),
    ("button", "label icon primary tone do confirm disabled screen value"),
    ("input", "label value hint lines secret do change disabled focus"),
    ("search", "value hint do focus"),
    ("toggle", "label detail value do disabled screen"),
    ("choice", "label options value do screen"),
    ("form", "children submit do"),
    ("list", "items count do chosen empty drop version folds large"),
    ("tree", "items open do chosen empty drop large"),
    ("table", "columns rows count do sort chosen version empty wrap"),
    ("board", "columns do move add"),
    ("block", "block title height"),
    ("drawing", "items height view moves grid tool made do move size drop chosen menu name"),
];

/// What can lie in a drawing. All can have `id`, `name`, `do`, `menu`, `drag` and `fade`.
pub const SHAPES: &[(&str, &str)] = &[
    ("rect", "x y w h round fill soft line thick text size tone strong mono align resize"),
    ("circle", "x y w h fill soft line thick text size tone strong mono align resize"),
    ("line", "x y points smooth closed fill soft line thick dash arrow"),
    ("text", "x y w h text size tone strong mono align resize"),
    ("picture", "x y w h path entry round resize"),
    ("icon", "x y size icon tone"),
    ("block", "x y w h block title resize"),
];
const OF_ALL_SHAPES: [&str; 7] = ["shape", "id", "name", "do", "menu", "drag", "fade"];
/// More than this is not drawn sixty times a second on a phone.
const MOST_SHAPES: usize = 5000;

const CHARTS: [&str; 5] = ["line", "area", "bar", "dots", "pie"];

pub const TONES: [&str; 14] = [
    "muted", "accent", "good", "bad", "busy", "blue", "sky", "green", "yellow", "orange", "red", "pink", "purple",
    "grey",
];

/// The names of parts and fields that nobody draws.
pub fn problems(tree: &Value) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    look(tree, 0, &mut found);
    found
}

fn look(part: &Value, depth: usize, found: &mut BTreeSet<String>) {
    if depth > DEEPEST {
        found.insert("the parts are nested too deeply".into());
        return;
    }
    // A plain text is one, and nothing is left out.
    if part.is_null() || part.is_string() {
        return;
    }
    let Some(part) = part.as_object() else {
        found.insert(format!("a part has to be an object, not {}", brief(part)));
        return;
    };
    let Some(kind) = part.get("type").and_then(Value::as_str) else {
        found.insert(format!("a part without a type: {}", brief(&Value::Object(part.clone()))));
        return;
    };
    let Some((_, fields)) = PARTS.iter().find(|(name, _)| *name == kind) else {
        let near = PARTS.iter().map(|(name, _)| *name).min_by_key(|name| distance(name, kind));
        found.insert(format!("there is no part “{kind}”; did you mean “{}”?", near.unwrap_or_default()));
        return;
    };
    for name in part.keys().filter(|name| !matches!(name.as_str(), "type" | "id" | "grow" | "when" | "keys" | "menu")) {
        if !fields.split(' ').any(|field| field == name) {
            found.insert(format!("“{kind}” has no “{name}”; it knows: {fields}"));
        }
    }
    if kind == "drawing" {
        shapes(part.get("items"), found);
    }
    let inner = ["children"].iter().filter_map(|name| part.get(*name)?.as_array()).flatten();
    let single = ["list", "detail", "action"].iter().filter(|_| matches!(kind, "split" | "section" | "empty"));
    let single = single.filter_map(|name| part.get(*name)).filter(|value| value.is_object());
    let panes = part.get("items").filter(|_| kind == "panes").and_then(Value::as_array).into_iter().flatten();
    for pane in panes {
        match pane.get("part") {
            Some(part) => look(part, depth + 1, found),
            None => {
                found.insert("each of the “items” of “panes” needs a “part”".into());
            }
        }
    }
    if kind == "chart" {
        charted(part, found);
    }
    inner.chain(single).for_each(|part| look(part, depth + 1, found));
    for list in ["items", "rows", "options", "columns", "series"] {
        if part.get(list).is_some_and(|value| !value.is_array()) {
            found.insert(format!("“{list}” of “{kind}” has to be a list"));
        }
    }
}

/// What of the drawings on a view cannot be seen in the dark or in the light.
pub fn vanishing(tree: &Value) -> BTreeSet<String> {
    if tree["type"] == "drawing" {
        return tive_core::drawing::vanishing(tree).into_iter().collect();
    }
    match tree {
        Value::Array(all) => all.iter().flat_map(vanishing).collect(),
        Value::Object(all) => all.values().flat_map(vanishing).collect(),
        _ => BTreeSet::new(),
    }
}

/// What a chart cannot show is easily overlooked, as something is drawn nevertheless.
fn charted(part: &serde_json::Map<String, Value>, found: &mut BTreeSet<String>) {
    let kind = part.get("kind").and_then(Value::as_str).unwrap_or("line");
    if !CHARTS.contains(&kind) {
        found.insert(format!("there is no chart “{kind}”; there are: {}", CHARTS.join(" ")));
    }
    let values = part.get("series").and_then(Value::as_array).into_iter().flatten();
    for value in values.filter_map(|one| one["values"].as_array()).flatten() {
        let fits = match kind {
            "dots" => value.as_array().is_some_and(|pair| pair.len() == 2 && pair.iter().all(Value::is_number)),
            _ => value.is_number() || value.is_null(),
        };
        if !fits {
            let wanted = if kind == "dots" { "pairs of numbers" } else { "numbers" };
            found.insert(format!("the values of a “{kind}” chart have to be {wanted}, not {}", brief(value)));
            return;
        }
    }
}

fn nearest<'a>(names: impl Iterator<Item = &'a str>, wrong: &str) -> &'a str {
    names.min_by_key(|name| distance(name, wrong)).unwrap_or_default()
}

/// What is wrong with what lies in a drawing.
fn shapes(items: Option<&Value>, found: &mut BTreeSet<String>) {
    let items = items.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    if items.len() > MOST_SHAPES {
        found.insert(format!("a drawing with {} shapes is slow; {MOST_SHAPES} at most", items.len()));
    }
    for item in items.iter().filter(|item| !item.is_null()) {
        let Some(shape) = item["shape"].as_str() else {
            found.insert(format!("something in a drawing without a `shape`: {}", brief(item)));
            continue;
        };
        let Some((_, fields)) = SHAPES.iter().find(|(name, _)| *name == shape) else {
            let near = nearest(SHAPES.iter().map(|(name, _)| *name), shape);
            found.insert(format!("there is no shape “{shape}”; did you mean “{near}”?"));
            continue;
        };
        for name in item.as_object().into_iter().flatten().map(|(name, _)| name) {
            if !OF_ALL_SHAPES.contains(&&**name) && !fields.split(' ').any(|field| field == name) {
                found.insert(format!("“{shape}” in a drawing has no “{name}”; it knows: {fields}"));
            }
        }
        for key in ["fill", "line", "tone"] {
            let Some(name) = item[key].as_str().filter(|name| !name.is_empty()) else { continue };
            if !TONES.contains(&name) && !["none", "text", "line", "raised", "page", "white", "black"].contains(&name) {
                found.insert(format!("there is no colour “{name}”; there are: {}", TONES.join(" ")));
            }
        }
        let is_named = ["name", "text", "title"].iter().any(|key| item[*key].as_str().is_some_and(|it| !it.is_empty()));
        if !item["do"].is_null() && item["do"] != false && !is_named {
            found.insert(format!("a {shape} that does something needs a `name`, for whoever cannot see it"));
        }
        let words = item["text"].as_str().is_some_and(|text| !text.is_empty());
        if words && item["size"].as_f64().is_some_and(|size| size < 9.) {
            found.insert("words in a drawing smaller than 9 cannot be read on a phone".into());
        }
        let same = item["fill"].as_str().is_some_and(|fill| item["tone"] == fill && item["soft"] != true);
        if words && same && shape != "text" {
            found.insert(format!("words of a {shape} have the same colour as what they lie on; leave out `tone`"));
        }
        if item["drag"] == true && item["id"].is_null() {
            found.insert(format!("a {shape} that can be dragged needs an `id`"));
        }
    }
}

fn brief(value: &Value) -> String {
    let text = value.to_string();
    if text.chars().count() > 60 { text.chars().take(59).chain(['…']).collect() } else { text }
}

/// How many letters differ.
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.bytes().enumerate() {
        let mut before = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.bytes().enumerate() {
            let cost = before + usize::from(x != y);
            before = row[j + 1];
            row[j + 1] = cost.min(row[j] + 1).min(before + 1);
        }
    }
    row[b.len()]
}

/// What lies in a card, a section or a form is as high as it is. Nothing in there can take the
/// height that is left on the page, though a plugin may well ask for that.
pub fn settle(part: &mut Value, is_inside: bool) {
    let kind = part["type"].as_str().unwrap_or_default();
    let inside = is_inside || matches!(kind, "card" | "section" | "form");
    if is_inside && matches!(kind, "list" | "tree" | "table" | "code" | "diff" | "picture" | "drawing" | "block") {
        part.as_object_mut().map(|part| part.remove("grow"));
    }
    for child in part.get_mut("children").and_then(Value::as_array_mut).into_iter().flatten() {
        settle(child, inside);
    }
    for name in ["list", "detail"] {
        if let Some(child) = part.get_mut(name).filter(|child| child.is_object()) {
            settle(child, inside);
        }
    }
    if part["type"] == "panes" {
        let panes = part.get_mut("items").and_then(Value::as_array_mut).into_iter().flatten();
        panes.filter_map(|pane| pane.get_mut("part")).for_each(|part| settle(part, inside));
    }
}

/// What is on a view, in words: for agents, who then know what they made without a picture of it.
pub fn outline(tree: &Value) -> String {
    let mut out = String::new();
    draw(tree, 0, &mut out);
    out
}

/// Enough for the squares and the pieces of a large board.
const MOST_TOLD: usize = 400;

/// Whoever reads it must not take a part for all of it.
fn left_out(all: usize, most: usize) -> String {
    if all > most { format!("… and {} more", all - most) } else { String::new() }
}

fn draw(part: &Value, depth: usize, out: &mut String) {
    let text = |key: &str| part[key].as_str().unwrap_or_default().to_owned();
    let mut line = |text: String| {
        if !text.trim().is_empty() {
            out.extend(std::iter::repeat_n("  ", depth));
            out.push_str(text.trim_end());
            out.push('\n');
        }
    };
    if let Some(text) = part.as_str() {
        return line(text.to_owned());
    }
    let kind = text("type");
    let title = [text("title"), text("label"), text("text"), text("name"), text("alt")]
        .into_iter()
        .find(|text| !text.is_empty());
    let title = title.unwrap_or_default();
    match &*kind {
        "" => return,
        "text" | "markdown" => line(title),
        "column" | "row" => {}
        "list" | "table" | "board" => {
            let count = part["count"]
                .as_u64()
                .or(part["items"].as_array().or(part["rows"].as_array()).map(|all| all.len() as u64));
            line(format!("[{kind}{}]", count.map(|count| format!(", {count}")).unwrap_or_default()));
        }
        "input" | "search" | "toggle" | "choice" | "tabs" => line(format!("[{kind}] {title} = {}", part["value"])),
        "code" | "diff" => line(format!("[{kind}] {} lines", title.lines().count())),
        "block" => line(format!("[{kind}] {} {title}", text("block"))),
        "chart" => line(format!("[chart] {}", tive_core::chart::spoken(part))),
        "tree" => {
            line("[tree]".into());
            let mut left = 200;
            branches(&part["items"], depth, &mut left, out);
            if left == 0 {
                out.push_str(&format!("{}… there may be more\n", "  ".repeat(depth)));
            }
            return;
        }
        "panes" => {
            for pane in part["items"].as_array().into_iter().flatten() {
                out.push_str(&format!("{}[pane] {}\n", "  ".repeat(depth), pane["title"].as_str().unwrap_or_default()));
                draw(&pane["part"], depth + 1, out);
            }
            return;
        }
        "picture" | "media" => line(format!("[{kind}] {}", text("path"))),
        "drawing" => {
            let all = part["items"].as_array().map(Vec::as_slice).unwrap_or_default();
            line(format!("[drawing, {}] {}", all.len(), text("name")));
            let told = || all.iter().filter(|one| !one["id"].is_null() || one["text"].is_string());
            for one in told().take(MOST_TOLD) {
                let of = |key: &str| one[key].as_str().unwrap_or_default();
                let name = [of("name"), of("text"), of("title")].into_iter().find(|name| !name.is_empty());
                let number = |key: &str| one[key].as_f64().unwrap_or(0.).round();
                let id = if one["id"].is_null() { String::new() } else { format!(" {}", cell_text(&one["id"])) };
                let (shape, name) = (of("shape"), name.unwrap_or_default());
                line(format!("- {shape}{id} at {},{}  {name}", number("x"), number("y")));
            }
            let unnamed = all.len() - told().count();
            if unnamed > 0 {
                line(format!("({unnamed} without an id or a text are not listed)"));
            }
            line(left_out(told().count(), MOST_TOLD));
            return;
        }
        _ => line(format!("[{kind}] {title}")),
    }
    const MOST: usize = 30;
    for item in part["items"].as_array().into_iter().flatten().take(MOST) {
        let of = |key: &str| item[key].as_str().unwrap_or_default().to_owned();
        let mark = if !part["chosen"].is_null() && part["chosen"] == item["id"] { "* " } else { "- " };
        let more: Vec<_> =
            [of("detail"), of("note"), of("badge"), of("value")].into_iter().filter(|text| !text.is_empty()).collect();
        let name = [of("title"), of("label"), of("name")].into_iter().find(|text| !text.is_empty()).unwrap_or_default();
        line(format!("{mark}{name}{}{}", if more.is_empty() { "" } else { "  ·  " }, more.join("  ·  ")));
    }
    line(left_out(part["items"].as_array().map_or(0, Vec::len), MOST));
    if kind == "table" {
        let cells = |row: &Value| row.as_array().into_iter().flatten().map(cell).collect::<Vec<_>>().join(" | ");
        let names = part["columns"].as_array().into_iter().flatten();
        line(
            names
                .map(|column| column["title"].as_str().or(column.as_str()).unwrap_or_default())
                .collect::<Vec<_>>()
                .join(" | "),
        );
        for row in part["rows"].as_array().into_iter().flatten().take(MOST) {
            line(cells(if row.is_array() { row } else { &row["cells"] }));
        }
        line(left_out(part["rows"].as_array().map_or(0, Vec::len), MOST));
    }
    if kind == "board" {
        for column in part["columns"].as_array().into_iter().flatten() {
            line(format!("{}:", column["title"].as_str().unwrap_or_default()));
            for item in column["items"].as_array().into_iter().flatten().take(MOST) {
                line(format!("  - {}", item["title"].as_str().unwrap_or_default()));
            }
            let left = left_out(column["items"].as_array().map_or(0, Vec::len), MOST);
            line(if left.is_empty() { left } else { format!("  {left}") });
        }
    }
    for part in part["children"].as_array().into_iter().flatten() {
        draw(part, depth + usize::from(!matches!(&*kind, "column" | "row")), out);
    }
    if kind == "split" {
        [&part["list"], &part["detail"]].into_iter().for_each(|part| draw(part, depth + 1, out));
    }
}

/// All of a tree, folded or not: whoever asks cannot unfold it.
fn branches(items: &Value, depth: usize, left: &mut usize, out: &mut String) {
    for item in items.as_array().into_iter().flatten() {
        if *left == 0 {
            return;
        }
        *left -= 1;
        let of = |key: &str| item[key].as_str().filter(|text| !text.is_empty());
        let more = [of("detail"), of("note"), of("badge")].into_iter().flatten().map(|text| format!("  ·  {text}"));
        let more = more.collect::<String>();
        out.push_str(&format!("{}- {}{more}\n", "  ".repeat(depth), of("title").unwrap_or_default()));
        branches(&item["children"], depth + 1, left, out);
    }
}

fn cell(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Object(cell) => cell.get("text").map(cell_text).unwrap_or_default(),
        other => other.to_string(),
    }
}

fn cell_text(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn the_outline_says_what_it_leaves_out() {
        let shapes: Vec<_> =
            (0..450).map(|ix| json!({"shape": "rect", "id": ix})).chain([json!({"shape": "line"})]).collect();
        let said = super::outline(&json!({"type": "drawing", "items": shapes}));
        assert!(said.contains("- rect 399 ") && !said.contains("- rect 400 "), "{said}");
        assert!(
            said.contains("… and 50 more") && said.contains("(1 without an id or a text are not listed)"),
            "{said}"
        );
        let items: Vec<_> = (0..31).map(|ix| json!({"title": format!("row {ix}")})).collect();
        assert!(super::outline(&json!({"type": "list", "items": items})).ends_with("… and 1 more\n"));
        assert!(!super::outline(&json!({"type": "list", "items": items[..30]})).contains('…'));
        let rows: Vec<_> = (0..40).map(|ix| json!([ix])).collect();
        assert!(super::outline(&json!({"type": "table", "columns": ["n"], "rows": rows})).ends_with("… and 10 more\n"));
        let board = json!({"type": "board", "columns": [{"title": "Now", "items": items}]});
        assert!(super::outline(&board).ends_with("  … and 1 more\n"));
        let tree: Vec<_> = (0..300).map(|ix| json!({"title": ix.to_string()})).collect();
        assert!(super::outline(&json!({"type": "tree", "items": tree})).contains("there may be more"));
    }

    use super::*;

    #[test]
    fn mistakes_are_explained() {
        assert!(
            problems(&json!({"type": "column", "children": ["Hi", null, {"type": "text", "text": "a"}]})).is_empty()
        );
        let found =
            problems(&json!({"type": "column", "children": [{"type": "lst"}, {"type": "list", "rows": []}, 5]}));
        let found: Vec<_> = found.into_iter().collect();
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found.iter().any(|why| why.contains("did you mean “list”")));
    }

    #[test]
    fn drawings_are_looked_through() {
        let good = json!({"type": "drawing", "items": [{"shape": "rect", "id": 1, "x": 1, "name": "A", "do": "a", "fill": "blue"},
            {"shape": "text", "text": "Hi"}]});
        assert!(problems(&good).is_empty(), "{:?}", problems(&good));
        assert_eq!(outline(&good), "[drawing, 2]\n- rect 1 at 1,0  A\n- text at 0,0  Hi\n");
        let bad = json!({"type": "drawing", "items": [{"shape": "rct"}, {"shape": "circle", "radius": 4, "do": "x", "fill": "#fff"}, {"x": 1}]});
        let found = problems(&bad).into_iter().collect::<Vec<_>>().join("\n");
        for why in ["did you mean “rect”", "no “radius”", "needs a `name`", "no colour “#fff”", "without a `shape`"]
        {
            assert!(found.contains(why), "{why}: {found}");
        }
    }

    #[test]
    fn charts_trees_and_panes_are_looked_through_and_read() {
        let chart = |kind: &str, values: Value| json!({"type": "chart", "kind": kind, "series": [{"values": values}]});
        assert!(problems(&chart("line", json!([1, null, 2.5]))).is_empty());
        assert!(problems(&chart("dots", json!([[1, 2]]))).is_empty());
        assert!(problems(&chart("bar", json!(["3"]))).first().unwrap().contains("numbers"));
        assert!(problems(&chart("donut", json!([1]))).first().unwrap().contains("pie"));
        let tree = json!({"type": "tree", "items": [{"title": "src", "children": [{"title": "a.rs", "note": "new"}]}]});
        let panes = json!({"type": "panes", "items": [{"title": "Files", "part": tree}, {"title": "Load", "part": chart("line", json!([1, 4]))}]});
        assert!(problems(&panes).is_empty());
        assert_eq!(
            outline(&panes),
            "[pane] Files\n  [tree]\n  - src\n    - a.rs  ·  new\n[pane] Load\n  [chart] 4, from 1 to 4\n"
        );
        assert!(problems(&json!({"type": "panes", "items": [{"title": "x"}]})).first().unwrap().contains("part"));
    }

    #[test]
    fn nothing_in_a_card_takes_what_is_left() {
        let table = || json!({"type": "table", "grow": true});
        let mut tree = json!({"type": "column", "children": [table(), {"type": "card", "children": [
            {"type": "row", "children": [{"type": "column", "grow": true, "children": [table()]}]}]}]});
        settle(&mut tree, false);
        assert_eq!(tree["children"][0]["grow"], true);
        let column = &tree["children"][1]["children"][0]["children"][0];
        assert_eq!((&column["grow"], column["children"][0].get("grow")), (&json!(true), None));
    }

    #[test]
    fn a_view_can_be_read() {
        let tree = json!({"type": "column", "children": [
            {"type": "text", "text": "Bugs"},
            {"type": "list", "chosen": 2, "items": [{"id": 1, "title": "One"}, {"id": 2, "title": "Two", "detail": "now"}]},
            {"type": "table", "columns": ["a", {"title": "b"}], "rows": [[1, "x"], {"cells": [{"text": "y"}, null]}]}]});
        assert_eq!(outline(&tree), "Bugs\n[list, 2]\n- One\n* Two  ·  now\n[table, 2]\na | b\n1 | x\ny |\n");
    }
}
