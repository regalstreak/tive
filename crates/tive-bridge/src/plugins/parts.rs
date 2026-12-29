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
    ("tabs", "options value do screen"),
    ("divider", ""),
    ("space", ""),
    ("text", "text size tone strong mono lines select align"),
    ("markdown", "text"),
    ("code", "text language start follow"),
    ("diff", "text path"),
    ("picture", "path entry side alt do round height"),
    ("media", "path entry"),
    ("icon", "name tone size"),
    ("badge", "text tone icon"),
    ("progress", "value label tone"),
    ("chart", "kind series labels height unit"),
    ("facts", "items"),
    ("empty", "title detail icon action"),
    ("button", "label icon primary tone do confirm disabled screen value"),
    ("input", "label value hint lines secret do change disabled focus"),
    ("search", "value hint do focus"),
    ("toggle", "label detail value do disabled screen"),
    ("choice", "label options value do screen"),
    ("form", "children submit do"),
    ("list", "items count do chosen empty drop version folds large"),
    ("table", "columns rows count do sort chosen version empty wrap"),
    ("board", "columns do move add"),
    ("block", "block title height"),
    ("drawing", "items height view moves grid tool made do move size chosen menu name"),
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
    inner.chain(single).for_each(|part| look(part, depth + 1, found));
    for list in ["items", "rows", "options", "columns", "series"] {
        if part.get(list).is_some_and(|value| !value.is_array()) {
            found.insert(format!("“{list}” of “{kind}” has to be a list"));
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
    if is_inside && matches!(kind, "list" | "table" | "code" | "diff" | "picture" | "drawing" | "block") {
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
}

/// What is on a view, in words: for agents, who then know what they made without a picture of it.
pub fn outline(tree: &Value) -> String {
    let mut out = String::new();
    draw(tree, 0, &mut out);
    out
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
        "picture" | "media" => line(format!("[{kind}] {}", text("path"))),
        "drawing" => {
            let all = part["items"].as_array().map(Vec::as_slice).unwrap_or_default();
            line(format!("[drawing, {}] {}", all.len(), text("name")));
            for one in all.iter().filter(|one| !one["id"].is_null() || one["text"].is_string()).take(80) {
                let of = |key: &str| one[key].as_str().unwrap_or_default();
                let name = [of("name"), of("text"), of("title")].into_iter().find(|name| !name.is_empty());
                let number = |key: &str| one[key].as_f64().unwrap_or(0.).round();
                let id = if one["id"].is_null() { String::new() } else { format!(" {}", cell_text(&one["id"])) };
                let (shape, name) = (of("shape"), name.unwrap_or_default());
                line(format!("- {shape}{id} at {},{}  {name}", number("x"), number("y")));
            }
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
    }
    if kind == "board" {
        for column in part["columns"].as_array().into_iter().flatten() {
            line(format!("{}:", column["title"].as_str().unwrap_or_default()));
            for item in column["items"].as_array().into_iter().flatten().take(MOST) {
                line(format!("  - {}", item["title"].as_str().unwrap_or_default()));
            }
        }
    }
    for part in part["children"].as_array().into_iter().flatten() {
        draw(part, depth + usize::from(!matches!(&*kind, "column" | "row")), out);
    }
    if kind == "split" {
        [&part["list"], &part["detail"]].into_iter().for_each(|part| draw(part, depth + 1, out));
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
