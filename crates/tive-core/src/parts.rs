//! What a plugin shows, as an app keeps it: the parts, what changed in them, and rows of
//! long lists, which are asked for when they come into sight.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tive_proto::patch;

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
    /// It is in the folder of the user already. Only of those one can get.
    pub there: bool,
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
}

impl Seen {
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
