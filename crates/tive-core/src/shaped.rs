//! Parts that are made of others: a tree is a list whose rows unfold, and parts beside each other
//! are tabs where there is no room. What is unfolded and chosen is a matter of each screen, so
//! that it is instant, and an app has to draw nothing new.

use serde_json::{Map, Value, json};

use crate::parts::{SCREEN, id_of};

/// Whether there is something of the kind in it.
pub fn has(part: &Value) -> bool {
    match part {
        Value::Object(map) => {
            matches!(map.get("type").and_then(Value::as_str), Some("tree" | "panes")) || map.values().any(has)
        }
        Value::Array(all) => all.iter().any(has),
        _ => false,
    }
}

/// The same parts, with those made into what every app draws. Panes stay as they are if there is room.
pub fn made(part: &Value, screen: &Map<String, Value>, is_wide: bool) -> Value {
    let map = match part {
        Value::Object(map) => map,
        Value::Array(all) => return all.iter().map(|part| made(part, screen, is_wide)).collect(),
        other => return other.clone(),
    };
    match map.get("type").and_then(Value::as_str) {
        Some("tree") => tree(part, screen),
        Some("panes") if !is_wide => made(&tabs(part), screen, is_wide),
        _ => map.iter().map(|(key, value)| (key.clone(), made(value, screen, is_wide))).collect::<Map<_, _>>().into(),
    }
}

fn tree(part: &Value, screen: &Map<String, Value>) -> Value {
    let id = id_of(part).unwrap_or_else(|| "tree".into());
    // How many levels are open at first; `true` for all.
    let open = part["open"].as_u64().unwrap_or(if part["open"] == true { u64::MAX } else { 0 });
    let mut rows = Vec::new();
    let asks = part.get("do").is_some_and(|action| !action.is_null());
    let walk = Walk { id: &id, screen, open, asks };
    walk.over(&part["items"], 0, &mut rows);
    let mut out = part.as_object().cloned().unwrap_or_default();
    out.remove("open");
    out.insert("type".into(), "list".into());
    out.insert("items".into(), rows.into());
    out.into()
}

struct Walk<'a> {
    id: &'a str,
    screen: &'a Map<String, Value>,
    open: u64,
    /// Pressing a row does something else than unfold it.
    asks: bool,
}

impl Walk<'_> {
    fn over(&self, items: &Value, depth: u64, rows: &mut Vec<Value>) {
        for item in items.as_array().into_iter().flatten() {
            let Some(own) = item.as_object() else { continue };
            let mut row = own.clone();
            let (children, more) = (row.remove("children").unwrap_or_default(), row.remove("more").unwrap_or_default());
            row.insert("depth".into(), depth.into());
            let some = children.as_array().is_some_and(|all| !all.is_empty());
            if !some && more.is_null() {
                row.remove("open");
                rows.push(row.into());
                continue;
            }
            let key = id_of(item).unwrap_or_else(|| item["title"].as_str().unwrap_or_default().to_owned());
            let name = format!("{}/{key}", self.id);
            let usual = item["open"].as_bool().unwrap_or(some && depth < self.open);
            let is_open = self.screen.get(&name).and_then(Value::as_bool).unwrap_or(usual);
            // What is in it may only be looked for once somebody wants to know.
            let ask = if !is_open && !some { more } else { Value::Null };
            let turn = json!({SCREEN: name, "value": !is_open, "do": ask});
            row.insert("open".into(), is_open.into());
            if !self.asks && row.get("do").is_none_or(Value::is_null) {
                row.insert("do".into(), turn.clone());
            }
            row.insert("turn".into(), turn);
            rows.push(row.into());
            if is_open {
                self.over(&children, depth + 1, rows);
            }
        }
    }
}

/// Of parts beside each other, the one that is chosen, below tabs with their names.
fn tabs(part: &Value) -> Value {
    let name = format!("panes/{}", id_of(part).unwrap_or_default());
    let items: Vec<_> = part["items"].as_array().into_iter().flatten().filter(|item| item.is_object()).collect();
    let options = items.iter().enumerate().map(|(ix, item)| {
        let title = item["title"].as_str().map_or_else(|| format!("{}", ix + 1), str::to_owned);
        json!({"id": ix, "title": title, "icon": item["icon"]})
    });
    let tabs = json!({"type": "tabs", "screen": name, "options": options.collect::<Vec<_>>()});
    let shown = items.iter().enumerate().map(
        |(ix, item)| json!({"type": "column", "grow": true, "when": {(&name): ix}, "children": [item["part"].clone()]}),
    );
    let children: Vec<_> = std::iter::once(tabs).chain(shown).collect();
    json!({"type": "column", "grow": true, "id": part["id"], "children": children})
}

#[cfg(test)]
mod tests {
    use crate::parts::Seen;

    use super::*;

    fn seen(tree: Value) -> Seen {
        let mut seen = Seen::default();
        assert!(seen.hear(&json!({"type": "view_shown", "seq": 1, "tree": tree})));
        seen
    }

    #[test]
    fn a_tree_unfolds_on_this_screen() {
        let mut seen = seen(json!({"type": "tree", "id": "t", "open": 1, "items": [
            {"id": "src", "title": "src", "children": [
                {"id": "a", "title": "a.rs"},
                {"id": "deep", "title": "deep", "children": [{"id": "b", "title": "b.rs"}]}]},
            {"id": "far", "title": "far", "more": "load"}]}));
        let rows = |seen: &Seen| {
            let shown = seen.shown(true).into_owned();
            assert_eq!(shown["type"], "list");
            let rows = shown["items"].as_array().unwrap().clone();
            (rows.iter().map(|row| format!("{}{}", row["depth"], row["id"])).collect::<Vec<_>>().join(" "), rows)
        };
        let (names, all) = rows(&seen);
        assert_eq!(names, r#"0"src" 1"a" 1"deep" 0"far""#);
        assert!(all[1].get("open").is_none() && all[2]["open"] == false);
        assert_eq!(seen.act(&all[2]["do"], Value::Null), None, "the plugin hears nothing of it");
        assert_eq!(rows(&seen).0, r#"0"src" 1"a" 1"deep" 2"b" 0"far""#);
        assert_eq!(seen.act(&all[0]["turn"], Value::Null), None);
        assert_eq!(rows(&seen).0, r#"0"src" 0"far""#);
        let (action, _) = seen.act(&all[3]["do"], Value::Null).expect("what is in it is asked for");
        assert_eq!(action, "load");
        assert!(rows(&seen).1[1]["turn"]["do"].is_null(), "folding it asks for nothing");
    }

    #[test]
    fn a_row_that_does_something_unfolds_by_its_arrow_only() {
        let seen = seen(json!({"type": "tree", "do": "choose", "items": [
            {"id": 1, "title": "One", "children": [{"id": 2, "title": "Two"}]}]}));
        let shown = seen.shown(true).into_owned();
        assert!(shown["items"][0]["do"].is_null() && shown["items"][0]["turn"].is_object());
        assert_eq!(shown["do"], "choose");
    }

    #[test]
    fn panes_are_tabs_where_there_is_no_room() {
        let mut seen = seen(json!({"type": "panes", "items": [
            {"title": "Log", "part": {"type": "text", "text": "a log"}},
            {"title": "Tree", "part": {"type": "tree", "items": [{"id": 1, "title": "One"}]}}]}));
        assert_eq!(seen.shown(true)["items"][1]["part"]["type"], "list", "what is in them is made as well");
        let narrow = seen.shown(false).into_owned();
        assert_eq!(narrow["children"][1]["children"][0]["text"], "a log");
        assert!(narrow["children"][2].is_null());
        seen.act(&narrow["children"][0]["do"], json!(1));
        assert_eq!(seen.shown(false)["children"][2]["children"][0]["type"], "list");
    }
}
