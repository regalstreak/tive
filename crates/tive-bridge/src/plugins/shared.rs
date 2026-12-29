//! What the views of a plugin have in common in one project: values by name, kept by the
//! bridge. All views, agents and devices see the same, changes can be undone, and what is
//! only `live` is gone after a restart.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tive_proto::patch;

/// Of all values of one project together.
const LARGEST: usize = 4 << 20;
const MOST_NAMES: usize = 500;
const MOST_STEPS: usize = 100;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Change {
    name: String,
    /// Whether it was there before, and is after.
    was: bool,
    is: bool,
    back: Vec<Value>,
    forth: Vec<Value>,
    /// Of the values on both sides: undoing on top of something else would garble it.
    before: u64,
    after: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Step {
    /// Those with the same name, one right after the other, are undone as one.
    step: Option<String>,
    changes: Vec<Change>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Shelf {
    pub project: String,
    values: BTreeMap<String, Value>,
    past: Vec<Step>,
    future: Vec<Step>,
    #[serde(skip)]
    live: BTreeSet<String>,
    #[serde(skip)]
    sizes: BTreeMap<String, usize>,
    #[serde(skip)]
    pub is_saving: bool,
}

/// How something is to be changed.
#[derive(Default)]
pub struct How {
    pub live: bool,
    pub undo: bool,
    pub step: Option<String>,
}

/// Always the same for the same bytes, also in the next version (FNV-1a).
fn print_of(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |print, byte| (print ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
}

fn print(value: Option<&Value>) -> u64 {
    value.map_or(0, |value| print_of(value.to_string().as_bytes()))
}

pub fn place(data: &Path, project: &str) -> PathBuf {
    data.join("shared").join(format!("{:016x}.json", print_of(project.as_bytes())))
}

impl Shelf {
    pub fn load(data: &Path, project: &str) -> Self {
        let read = std::fs::read(place(data, project)).ok();
        let mut shelf: Self = read.and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        shelf.project = project.to_owned();
        shelf.sizes = shelf.values.iter().map(|(name, value)| (name.clone(), value.to_string().len())).collect();
        shelf
    }

    /// What is written down: all but what is only live.
    pub fn body(&self) -> Vec<u8> {
        let values: BTreeMap<_, _> = self.values.iter().filter(|(name, _)| !self.live.contains(*name)).collect();
        let body =
            serde_json::json!({"project": self.project, "values": values, "past": self.past, "future": self.future});
        body.to_string().into_bytes()
    }

    pub fn all(&self) -> Map<String, Value> {
        self.values.iter().map(|(name, value)| (name.clone(), value.clone())).collect()
    }

    #[cfg(test)]
    fn get(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }

    /// Takes new values, where null is none. Says which are others now; nothing changes if one does not fit.
    pub fn set(&mut self, new: &Map<String, Value>, how: &How) -> Result<Map<String, Value>, String> {
        let differs = |(name, value): &(&String, &Value)| match self.values.get(*name) {
            Some(old) => old != *value,
            None => !value.is_null(),
        };
        let new: Vec<_> = new.iter().filter(differs).collect();
        let mut sizes = self.sizes.clone();
        for (name, value) in &new {
            if name.is_empty() || name.len() > 200 {
                return Err("the name of something shared has 1 to 200 letters".into());
            }
            sizes.insert((*name).clone(), if value.is_null() { 0 } else { value.to_string().len() });
        }
        if sizes.values().sum::<usize>() > LARGEST {
            return Err("that is too much to share: 4 MB for each project, so keep files as files".into());
        }
        if sizes.len() > MOST_NAMES {
            return Err(format!("no more than {MOST_NAMES} names can be shared"));
        }
        let mut changes = Vec::new();
        let mut told = Map::new();
        for (name, value) in new {
            let old = self.values.get(name).cloned();
            if how.live {
                self.live.insert(name.clone());
            } else {
                self.live.remove(name);
                let (was, is) = (old.clone().unwrap_or_default(), value);
                changes.push(Change {
                    name: name.clone(),
                    was: old.is_some(),
                    is: !is.is_null(),
                    back: patch::diff(is, &was),
                    forth: patch::diff(&was, is),
                    before: print(old.as_ref()),
                    after: print(Some(is).filter(|is| !is.is_null())),
                });
            }
            self.put(name, value.clone());
            told.insert(name.clone(), value.clone());
        }
        if how.undo && !changes.is_empty() {
            self.future.clear();
            match self.past.last_mut().filter(|last| last.step.is_some() && last.step == how.step) {
                Some(last) => last.join(changes),
                None => self.past.push(Step { step: how.step.clone(), changes }),
            }
            let over = self.past.len().saturating_sub(MOST_STEPS);
            self.past.drain(..over);
        }
        Ok(told)
    }

    fn put(&mut self, name: &str, value: Value) {
        if value.is_null() {
            (self.values.remove(name), self.sizes.remove(name));
            self.live.remove(name);
            return;
        }
        self.sizes.insert(name.to_owned(), value.to_string().len());
        self.values.insert(name.to_owned(), value);
    }

    /// Takes the last step back, or does it again. Says what is different now.
    pub fn undo(&mut self, again: bool) -> Result<Map<String, Value>, String> {
        let from = if again { &mut self.future } else { &mut self.past };
        let step = from.pop().ok_or(if again { "nothing was undone" } else { "there is nothing to undo" })?;
        let mut told = Map::new();
        for change in step.changes.iter() {
            let (expects, patches, is) = match again {
                true => (change.before, &change.forth, change.is),
                false => (change.after, &change.back, change.was),
            };
            let now = self.values.get(&change.name);
            let mut value = now.cloned().unwrap_or_default();
            if print(now) != expects || !patch::apply(&mut value, patches) {
                return Err(format!("“{}” has changed since in a way that cannot be undone", change.name));
            }
            told.insert(change.name.clone(), if is { value } else { Value::Null });
        }
        told.iter().for_each(|(name, value)| self.put(name, value.clone()));
        if again { &mut self.past } else { &mut self.future }.push(step);
        Ok(told)
    }

    /// How many steps there are to undo, and to do again.
    pub fn steps(&self) -> (usize, usize) {
        (self.past.len(), self.future.len())
    }
}

impl Step {
    fn join(&mut self, new: Vec<Change>) {
        for change in new {
            match self.changes.iter_mut().find(|one| one.name == change.name) {
                Some(one) if one.after == change.before => {
                    one.forth.extend(change.forth);
                    one.back = change.back.into_iter().chain(std::mem::take(&mut one.back)).collect();
                    (one.is, one.after) = (change.is, change.after);
                }
                // Something that is not to be undone came between.
                Some(one) => *one = change,
                None => self.changes.push(change),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn map(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    fn undoable() -> How {
        How { undo: true, ..How::default() }
    }

    #[test]
    fn steps_are_undone_and_done_again() {
        let mut shelf = Shelf::default();
        shelf.set(&map(json!({"shapes": [{"id": 1, "x": 0}], "title": "A"})), &undoable()).unwrap();
        let how = |step: &str| How { undo: true, step: Some(step.into()), live: false };
        for x in [5, 9, 12] {
            shelf.set(&map(json!({"shapes": [{"id": 1, "x": x}]})), &how("drag 1")).unwrap();
        }
        assert_eq!(shelf.steps(), (2, 0), "a drag is one step");
        assert_eq!(shelf.undo(false).unwrap()["shapes"][0]["x"], 0);
        assert_eq!(shelf.undo(false).unwrap(), map(json!({"shapes": null, "title": null})));
        assert!(shelf.all().is_empty() && shelf.undo(false).is_err());
        shelf.undo(true).unwrap();
        shelf.undo(true).unwrap();
        assert_eq!(shelf.get("shapes").unwrap()[0]["x"], 12);

        // What nobody meant to undo is not garbled by undoing what was before it.
        shelf.set(&map(json!({"shapes": []})), &How::default()).unwrap();
        assert!(shelf.undo(false).unwrap_err().contains("changed since"));
        assert_eq!(shelf.get("shapes"), Some(&json!([])));
    }

    #[test]
    fn what_is_live_is_not_written_down_and_too_much_is_refused() {
        let mut shelf = Shelf::default();
        shelf.set(&map(json!({"pointer": [1, 2]})), &How { live: true, undo: true, step: None }).unwrap();
        shelf.set(&map(json!({"kept": 1})), &undoable()).unwrap();
        let body: Value = serde_json::from_slice(&shelf.body()).unwrap();
        assert_eq!((&body["values"], shelf.steps()), (&json!({"kept": 1}), (1, 0)));
        assert!(shelf.set(&map(json!({"a": 1, "big": "x".repeat(LARGEST)})), &undoable()).is_err());
        assert_eq!(shelf.get("a"), None, "all of it, or nothing");
        assert!(shelf.set(&map(json!({"kept": 1})), &undoable()).unwrap().is_empty());
    }
}
