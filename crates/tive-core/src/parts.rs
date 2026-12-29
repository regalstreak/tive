//! What a plugin shows, as an app keeps it: the parts, what changed in them, and rows of
//! long lists, which are asked for when they come into sight.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tive_proto::patch;

use crate::shaped;

/// Rows are asked for in pieces of this size.
const PIECE: usize = 100;
/// More are not kept, so that a walk through a long table does not fill a phone.
const MOST_PIECES: usize = 60;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct PluginView {
    pub name: String,
    pub title: String,
    pub icon: String,
    pub hidden: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct PluginCommand {
    pub method: String,
    pub title: String,
    pub icon: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub by: String,
    pub version: String,
    /// `on`, `off`, `new` until the user allows it, or `broken`.
    pub state: String,
    /// `tive`, `user` or `project`.
    pub place: String,
    pub folder: Option<String>,
    pub project: Option<String>,
    pub problem: Option<String>,
    pub views: Vec<PluginView>,
    pub opens: Vec<String>,
    pub commands: Vec<PluginCommand>,
    /// What it wants to do, by name, which goes back to the bridge with the user's yes.
    pub may: Option<Vec<String>>,
    /// The same in words.
    pub asks: String,
    /// The command it runs in a terminal, if it is a program rather than a view.
    pub terminal: Option<String>,
    /// Why that cannot run here.
    pub lacks: Option<String>,
    /// Where it was got, if that was not from Tive, and whether there is something newer there.
    pub from: Option<String>,
    pub newer: bool,
    /// The one before the last update is still there.
    pub before: bool,
    /// It is in the folder of the user already. Only of those one can get.
    pub there: bool,
}

impl Plugin {
    /// The user's yes, to what they were shown.
    pub fn allowed(&self) -> Value {
        json!({"type": "plugin_set", "plugin": self.id, "allowed": true, "may": self.may})
    }

    /// What it may do, for the user to read. A bridge from before does not say.
    pub fn asks(&self) -> &str {
        if self.asks.is_empty() { "It can do all that you can." } else { &self.asks }
    }
}

/// A view of a plugin that is open, whether someone looks at it or not.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct OpenView {
    pub id: String,
    pub plugin: String,
    pub title: String,
    pub icon: String,
    /// `open`, `working`, `waiting`, `done` or `failed`.
    pub state: String,
    pub note: String,
    pub folder: String,
    pub by: Option<String>,
    /// An agent opened it.
    pub agent: bool,
    pub problem: Option<String>,
}

/// The rows of one list, as far as they were looked at.
#[derive(Default)]
struct Rows {
    version: Value,
    count: usize,
    pieces: BTreeMap<usize, Vec<Value>>,
    asked: HashSet<usize>,
    /// Those of the version before, shown until the new ones are there.
    old: BTreeMap<usize, Vec<Value>>,
}

/// One view that is looked at.
#[derive(Default)]
pub struct Seen {
    pub tree: Value,
    seq: u64,
    lists: HashMap<String, Rows>,
    /// Counts what changed, for whoever draws it.
    pub changes: u64,
    /// What was chosen on this screen only: a tab, what is unfolded. Nobody else hears of it.
    screen: Map<String, Value>,
}

/// In place of an action: it is about this screen, and only then for the plugin.
pub(crate) const SCREEN: &str = "$screen";

impl Seen {
    /// The tree as it is on this screen.
    pub fn shown(&self, is_wide: bool) -> Cow<'_, Value> {
        let tree = match shaped::has(&self.tree) {
            true => Cow::Owned(shaped::made(&self.tree, &self.screen, is_wide)),
            false => Cow::Borrowed(&self.tree),
        };
        let mut usual = Map::new();
        if !defaults(&tree, &mut usual) {
            return tree;
        }
        usual.extend(self.screen.clone());
        Cow::Owned(on_screen(&tree, &usual))
    }

    /// Takes what someone did, if it is about this screen. Then says what is left for the plugin.
    pub fn act(&mut self, action: &Value, value: Value) -> Option<(Value, Value)> {
        let Some(name) = action.get(SCREEN).and_then(Value::as_str) else { return Some((action.clone(), value)) };
        // A button has nothing to say but what it is for.
        let value = action.get("value").filter(|_| value.is_null()).cloned().unwrap_or(value);
        self.screen.insert(name.to_owned(), value.clone());
        self.changes += 1;
        action.get("do").filter(|own| !own.is_null()).map(|own| (own.clone(), value))
    }

    /// Takes `view_shown` or `view_changed`. False if something was missed, and all of it
    /// has to be asked for again.
    pub fn hear(&mut self, frame: &Value) -> bool {
        let seq = frame["seq"].as_u64().unwrap_or_default();
        if frame["type"] == "view_shown" {
            self.tree = frame["tree"].clone();
        } else {
            let changes = frame["changes"].as_array().map(Vec::as_slice).unwrap_or_default();
            if seq != self.seq + 1 || !patch::apply(&mut self.tree, changes) {
                return false;
            }
        }
        self.seq = seq;
        self.changes += 1;
        let mut found = HashMap::new();
        lists(&self.tree, &mut found);
        self.lists.retain(|id, _| found.contains_key(id));
        for (id, (version, count)) in found {
            let rows = self.lists.entry(id).or_default();
            if rows.version != version || rows.count != count {
                let old = std::mem::take(&mut rows.pieces);
                *rows = Rows {
                    version,
                    count,
                    old: if old.is_empty() { std::mem::take(&mut rows.old) } else { old },
                    ..Rows::default()
                };
            }
        }
        true
    }

    /// Takes `view_rows`. False if they are of a version before.
    pub fn rows(&mut self, mut frame: Value) -> bool {
        let list = frame["list"].as_str().map_or_else(|| frame["list"].to_string(), str::to_owned);
        let Some(rows) = self.lists.get_mut(&list) else { return false };
        if frame["version"] != rows.version {
            return false;
        }
        let from = frame["from"].as_u64().unwrap_or_default() as usize / PIECE;
        let Value::Array(some) = frame["rows"].take() else { return false };
        rows.pieces.insert(from, some);
        if rows.pieces.len() > MOST_PIECES {
            // Furthest from where one is now.
            let far = rows.pieces.keys().copied().max_by_key(|piece| piece.abs_diff(from));
            if let Some(far) = far {
                rows.pieces.remove(&far);
                rows.asked.remove(&far);
            }
        }
        self.changes += 1;
        true
    }

    /// Rows were asked for that are not there yet.
    pub fn is_waiting(&self) -> bool {
        self.lists.values().any(|rows| rows.asked.iter().any(|piece| !rows.pieces.contains_key(piece)))
    }

    pub fn row(&self, list: &str, ix: usize) -> Option<&Value> {
        let rows = self.lists.get(list)?;
        let of = |pieces: &'_ BTreeMap<usize, Vec<Value>>| {
            pieces.get(&(ix / PIECE)).map(|piece| piece.get(ix % PIECE).is_some())
        };
        let from = if of(&rows.pieces).is_some() { &rows.pieces } else { &rows.old };
        from.get(&(ix / PIECE))?.get(ix % PIECE)
    }

    /// What has to be asked for so that these can be shown. Each is only said once.
    pub fn wants(&mut self, view: &str, list: &str, range: Range<usize>) -> Vec<Value> {
        let Some(rows) = self.lists.get_mut(list) else { return Vec::new() };
        let last = rows.count.min(range.end + PIECE / 4);
        let first = range.start.saturating_sub(PIECE / 4).min(last);
        let pieces = first / PIECE..last.div_ceil(PIECE);
        let new = pieces.filter(|piece| rows.asked.insert(*piece)).collect::<Vec<_>>();
        let ask = |piece: usize| json!({"type": "view_rows", "view": view, "list": list, "from": piece * PIECE, "count": PIECE, "version": rows.version});
        new.into_iter().map(ask).collect()
    }
}

/// Lists that have more rows than they say, with their version and how many.
fn lists(part: &Value, found: &mut HashMap<String, (Value, usize)>) {
    match part {
        Value::Object(map) => {
            let is_long =
                map.get("count").is_some_and(Value::is_u64) && !map.contains_key("items") && !map.contains_key("rows");
            if let Some(count) = map.get("count").and_then(Value::as_u64).filter(|_| is_long) {
                let id = map
                    .get("id")
                    .map(|id| id.as_str().map_or_else(|| id.to_string(), str::to_owned))
                    .unwrap_or_default();
                found.insert(id, (map.get("version").cloned().unwrap_or_default(), count as usize));
            }
            map.values().filter(|value| value.is_object() || value.is_array()).for_each(|value| lists(value, found));
        }
        Value::Array(all) => all.iter().for_each(|value| lists(value, found)),
        _ => {}
    }
}

/// What parts that are about one screen say at first, by name. False if there is nothing of the kind.
fn defaults(part: &Value, found: &mut Map<String, Value>) -> bool {
    match part {
        Value::Object(map) => {
            let mut uses = map.contains_key("when") && map.contains_key("type");
            if let Some(name) = map.get("screen").and_then(Value::as_str) {
                uses = true;
                let first = || part["options"].get(0).map(|one| one.get("id").unwrap_or(one).clone());
                let is_button = part["type"] == "button";
                let value = part.get("value").cloned().filter(|_| !is_button).or_else(first).unwrap_or_default();
                if !is_button || !found.contains_key(name) {
                    found.insert(name.to_owned(), value);
                }
            }
            map.values()
                .filter(|value| value.is_object() || value.is_array())
                .fold(uses, |uses, value| defaults(value, found) || uses)
        }
        Value::Array(all) => all.iter().fold(false, |uses, value| defaults(value, found) || uses),
        _ => false,
    }
}

/// The same parts, without those that are for when something else is chosen here.
fn on_screen(part: &Value, screen: &Map<String, Value>) -> Value {
    match part {
        Value::Array(all) => all.iter().map(|part| on_screen(part, screen)).collect(),
        Value::Object(map) => {
            let fits = |(name, wanted): (&String, &Value)| {
                let now = screen.get(name).unwrap_or(&Value::Null);
                wanted == now
                    || wanted.as_array().is_some_and(|all| all.contains(now))
                    || (*wanted == false && now.is_null())
            };
            let is_part = map.contains_key("type");
            if is_part && map.get("when").and_then(Value::as_object).is_some_and(|when| !when.iter().all(fits)) {
                return Value::Null;
            }
            let mut out: Map<_, _> = map.iter().map(|(key, value)| (key.clone(), on_screen(value, screen))).collect();
            if let Some(name) = map.get("screen").and_then(Value::as_str).filter(|_| is_part) {
                let mut action = json!({SCREEN: name, "do": map.get("do")});
                if map["type"] == "button" {
                    action["value"] = map.get("value").cloned().unwrap_or(true.into());
                } else if let Some(now) = screen.get(name) {
                    out.insert("value".into(), now.clone());
                }
                out.insert("do".into(), action);
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// `id` of a part, however it was written.
pub fn id_of(part: &Value) -> Option<String> {
    match &part["id"] {
        Value::String(id) => Some(id.clone()),
        Value::Null => None,
        id => Some(id.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_chosen_here_is_nobody_elses_business() {
        let mut seen = Seen::default();
        let tree = json!({"type": "column", "children": [
            {"type": "tabs", "screen": "tab", "options": [{"id": "a"}, {"id": "b"}], "do": "tell"},
            {"type": "text", "text": "A", "when": {"tab": "a"}},
            {"type": "text", "text": "B or C", "when": {"tab": ["b", "c"]}},
            {"type": "button", "label": "Back", "screen": "tab", "value": "a"}]});
        assert!(seen.hear(&json!({"type": "view_shown", "seq": 1, "tree": tree})));
        let shown = seen.shown(true).into_owned();
        assert_eq!((&shown["children"][0]["value"], &shown["children"][1]["text"]), (&json!("a"), &json!("A")));
        assert!(shown["children"][2].is_null());
        assert_eq!(seen.act(&shown["children"][0]["do"], json!("b")), Some((json!("tell"), json!("b"))));
        let shown = seen.shown(true).into_owned();
        assert!(shown["children"][1].is_null() && shown["children"][2]["text"] == "B or C");
        assert_eq!(seen.act(&shown["children"][3]["do"], Value::Null), None, "the plugin has no use for it");
        assert_eq!(seen.shown(true)["children"][1]["text"], "A");
        assert_eq!(seen.act(&json!("own"), json!(1)), Some((json!("own"), json!(1))));
        let plain = Seen { tree: json!({"type": "text", "text": "when"}), ..Seen::default() };
        assert!(matches!(plain.shown(true), Cow::Borrowed(_)));
    }

    #[test]
    fn rows_are_asked_for_once_and_old_ones_stay_until_there_are_new_ones() {
        let mut seen = Seen::default();
        let tree = |version: u64| json!({"type": "column", "children": [{"type": "table", "id": "t", "count": 1000, "version": version}]});
        assert!(seen.hear(&json!({"type": "view_shown", "seq": 4, "tree": tree(1)})));
        let froms = |asks: Vec<Value>| asks.iter().map(|ask| ask["from"].as_u64().unwrap()).collect::<Vec<_>>();
        assert_eq!(froms(seen.wants("v", "t", 0..30)), [0]);
        assert_eq!(froms(seen.wants("v", "t", 60..95)), [100]);
        assert!(seen.wants("v", "t", 0..90).is_empty() && seen.wants("v", "x", 0..9).is_empty());
        let rows =
            |version: u64, word: &str| json!({"list": "t", "version": version, "from": 0, "rows": vec![word; 100]});
        assert!(seen.is_waiting());
        assert!(seen.rows(rows(1, "one")));
        assert_eq!((seen.row("t", 99), seen.row("t", 100)), (Some(&json!("one")), None));

        let change =
            json!({"type": "view_changed", "seq": 5, "changes": [{"at": ["children", 0, "version"], "set": 2}]});
        assert!(seen.hear(&change));
        assert_eq!(seen.row("t", 5), Some(&json!("one")), "nothing flickers");
        assert!(!seen.rows(rows(1, "late")) && froms(seen.wants("v", "t", 0..30)) == [0]);
        assert!(seen.rows(rows(2, "two")));
        assert_eq!(seen.row("t", 5), Some(&json!("two")));
        assert!(!seen.hear(&json!({"type": "view_changed", "seq": 9, "changes": []})), "something was missed");
    }
}
