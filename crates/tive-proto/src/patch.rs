//! What changed in what a plugin shows, instead of all of it again.
//!
//! A change is an object with the way to a place in `at`, and one of: `set`, a new
//! value there; `drop`, the name of something that is gone; or `cut` and `put`, how many
//! of a list go from there on and what comes in their place.

use serde_json::{Map, Value, json};

/// Below this, all of it is as good.
const SMALL: usize = 200;

/// What makes `old` into `new`, in this order.
pub fn diff(old: &Value, new: &Value) -> Vec<Value> {
    let mut changes = Vec::new();
    walk(old, new, &mut Vec::new(), &mut changes);
    let all = json!({"at": [], "set": new});
    let is_smaller = || {
        let size = |value: &Value| value.to_string().len();
        changes.iter().map(size).sum::<usize>() < size(&all).max(SMALL)
    };
    if changes.is_empty() || is_smaller() { changes } else { vec![all] }
}

/// Whether two of a list are the same thing, though it may have changed.
fn is_same(a: &Value, b: &Value) -> bool {
    match (a.get("id"), b.get("id")) {
        (Some(a), Some(b)) => a == b,
        (None, None) => a.get("type") == b.get("type") && std::mem::discriminant(a) == std::mem::discriminant(b),
        _ => false,
    }
}

fn walk(old: &Value, new: &Value, at: &mut Vec<Value>, changes: &mut Vec<Value>) {
    if old == new {
        return;
    }
    match (old, new) {
        // Another kind of part starts afresh.
        (Value::Object(old), Value::Object(new)) if old.get("type") == new.get("type") => {
            for name in old.keys().filter(|name| !new.contains_key(*name)) {
                changes.push(json!({"at": at, "drop": name}));
            }
            for (name, value) in new {
                at.push(name.as_str().into());
                match old.get(name) {
                    Some(old) => walk(old, value, at, changes),
                    None => changes.push(json!({"at": at, "set": value})),
                }
                at.pop();
            }
        }
        (Value::Array(old), Value::Array(new)) => {
            let front = old.iter().zip(new).take_while(|(old, new)| is_same(old, new)).count();
            let left = old.len().min(new.len()) - front;
            let back = old.iter().rev().zip(new.iter().rev()).take(left).take_while(|(old, new)| is_same(old, new));
            let back = back.count();
            for ix in 0..front {
                at.push(ix.into());
                walk(&old[ix], &new[ix], at, changes);
                at.pop();
            }
            let (cut, put) = (old.len() - front - back, &new[front..new.len() - back]);
            if cut > 0 || !put.is_empty() {
                at.push(front.into());
                changes.push(json!({"at": at, "cut": cut, "put": put}));
                at.pop();
            }
            for ix in new.len() - back..new.len() {
                at.push(ix.into());
                walk(&old[old.len() + ix - new.len()], &new[ix], at, changes);
                at.pop();
            }
        }
        _ => changes.push(json!({"at": at, "set": new})),
    }
}

/// False if they do not fit, after which all of it has to be asked for.
pub fn apply(tree: &mut Value, changes: &[Value]) -> bool {
    changes.iter().all(|change| one(tree, change).is_some())
}

fn one(tree: &mut Value, change: &Value) -> Option<()> {
    let way = change["at"].as_array()?;
    let step = |at: &'_ Value| at.as_u64().map(|ix| ix as usize);
    let (last, front) = match change.get("drop") {
        Some(name) => (Some(name), &way[..]),
        None => way.split_last().map_or((None, &way[..]), |(last, front)| (Some(last), front)),
    };
    let mut place = tree;
    for next in front {
        place = match (place, next) {
            (Value::Object(map), Value::String(name)) => map.get_mut(name)?,
            (Value::Array(list), next) => list.get_mut(step(next)?)?,
            _ => return None,
        };
    }
    let Some(last) = last else {
        *place = change.get("set")?.clone();
        return Some(());
    };
    match place {
        Value::Object(map) => object(map, last.as_str()?, change),
        Value::Array(list) => {
            let at = step(last)?;
            if let Some(value) = change.get("set") {
                *list.get_mut(at)? = value.clone();
                return Some(());
            }
            let end = at.checked_add(change["cut"].as_u64()? as usize).filter(|end| *end <= list.len())?;
            list.splice(at..end, change["put"].as_array()?.iter().cloned());
            Some(())
        }
        _ => None,
    }
}

fn object(map: &mut Map<String, Value>, name: &str, change: &Value) -> Option<()> {
    match change.get("set") {
        Some(value) => drop(map.insert(name.to_owned(), value.clone())),
        None => drop(map.remove(name)),
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goes(old: Value, new: Value) -> Vec<Value> {
        let changes = diff(&old, &new);
        let mut tree = old;
        assert!(apply(&mut tree, &changes), "{changes:?}");
        assert_eq!(tree, new, "{changes:?}");
        changes
    }

    fn rows(ids: &[u32]) -> Value {
        let items: Vec<_> =
            ids.iter().map(|id| json!({"id": id, "title": format!("Something to do, number {id}")})).collect();
        json!({"type": "list", "items": items})
    }

    #[test]
    fn only_what_changed_is_said() {
        assert!(goes(rows(&[1, 2]), rows(&[1, 2])).is_empty());
        let many: Vec<u32> = (0..100).collect();
        let without: Vec<u32> = many.iter().copied().filter(|id| *id != 40).collect();
        assert_eq!(goes(rows(&many), rows(&without)), [json!({"at": ["items", 40], "cut": 1, "put": []})]);
        assert_eq!(goes(rows(&without), rows(&many)).len(), 1);
        let mut one = rows(&many);
        one["items"][7]["title"] = "Done".into();
        assert_eq!(goes(rows(&many), one), [json!({"at": ["items", 7, "title"], "set": "Done"})]);
    }

    #[test]
    fn whatever_changes_comes_out_the_same() {
        goes(json!({"type": "a", "x": 1}), json!({"type": "b", "x": 1}));
        goes(json!({"type": "a", "x": 1, "y": [1, 2, 3]}), json!({"type": "a", "y": [2]}));
        goes(json!(null), json!({"type": "a"}));
        goes(rows(&[1, 2, 3, 4]), rows(&[4, 3, 2, 1]));
        goes(rows(&[1, 2, 3]), rows(&[9, 1, 8, 3, 7]));
        // Many of them, by chance.
        let mut seed = 7_u32;
        let mut next = |most: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % most
        };
        for _ in 0..400 {
            let mut some = || {
                let count = next(9);
                (0..count).map(|_| next(12)).collect::<Vec<_>>()
            };
            let (a, b) = (some(), some());
            let mut other = rows(&b);
            for item in other["items"].as_array_mut().unwrap() {
                if next(3) == 0 {
                    item["title"] = next(100).into();
                }
            }
            goes(json!({"children": [rows(&a), {"type": "text"}]}), json!({"children": [other]}));
        }
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        for change in [json!({"at": ["a", "b"], "set": 1}), json!({"at": ["list", 5], "cut": 1, "put": []}), json!({})]
        {
            assert!(!apply(&mut json!({"list": [1]}), &[change]));
        }
    }
}
