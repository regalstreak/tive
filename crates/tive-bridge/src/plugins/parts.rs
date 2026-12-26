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
    ("tabs", "options value do"),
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
    ("button", "label icon primary tone do confirm disabled"),
    ("input", "label value hint lines secret do change disabled focus"),
    ("search", "value hint do focus"),
    ("toggle", "label detail value do disabled"),
    ("choice", "label options value do"),
    ("form", "children submit do"),
    ("list", "items count do chosen empty drop version folds large"),
    ("table", "columns rows count do sort chosen version empty wrap"),
    ("board", "columns do move add"),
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
    for name in part.keys().filter(|name| !matches!(name.as_str(), "type" | "id" | "grow")) {
        if !fields.split(' ').any(|field| field == name) {
            found.insert(format!("“{kind}” has no “{name}”; it knows: {fields}"));
        }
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
    if is_inside && matches!(kind, "list" | "table" | "code" | "diff" | "picture") {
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
        "picture" | "media" => line(format!("[{kind}] {}", text("path"))),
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
