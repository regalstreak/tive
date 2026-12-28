//! The layout of every project: its tabs and the blocks in them. It belongs to
//! the bridge, not to an app, so that two windows or two computers show the same
//! and neither can put the other's work away. Every change has a number (`rev`)
//! that goes up with it: an app sends the number it last saw, and a change built
//! on an old one is answered with the current layout instead of being applied.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tive_core::layout::Layout;

/// The layout of a project, and how often it changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub rev: u64,
    #[serde(default)]
    pub layout: Layout,
}

/// What is kept, by project folder.
pub struct Layouts {
    file: PathBuf,
    all: BTreeMap<String, Kept>,
}

impl Layouts {
    pub fn load(state: &Path) -> Self {
        let file = state.join("layouts.json");
        let all = std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { file, all }
    }

    /// Every project's layout, for an app that has just connected or started.
    pub fn wire(&self) -> Value {
        let layouts: Vec<_> = self
            .all
            .iter()
            .map(|(folder, kept)| json!({"folder": folder, "rev": kept.rev, "layout": kept.layout}))
            .collect();
        json!({"type": "layouts", "layouts": layouts})
    }

    pub fn get(&self, folder: &str) -> Kept {
        self.all.get(folder).cloned().unwrap_or_default()
    }

    pub fn frame(folder: &str, kept: &Kept) -> Value {
        json!({"type": "layout", "folder": folder, "rev": kept.rev, "layout": kept.layout})
    }

    /// A change built on `rev`. What comes back is what now holds: the new one,
    /// or, if the app was behind, the current one for it to build on again.
    pub fn set(&mut self, folder: &str, rev: u64, layout: Layout) -> Kept {
        let current = self.get(folder);
        if rev != current.rev {
            return current;
        }
        let kept = Kept { rev: current.rev.wrapping_add(1), layout };
        self.all.insert(folder.to_owned(), kept.clone());
        self.save();
        kept
    }

    /// A bridge that starts anew has nothing to keep; the app keeps its own.
    fn save(&self) {
        let body = serde_json::to_vec(&self.all).unwrap_or_default();
        if let Err(error) = crate::config::write_private(&self.file, &body) {
            crate::log!("could not save the layouts: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tive_core::layout::{Side, Spot};

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("tive-layouts-{}", uuid::Uuid::new_v4().simple()));
        crate::config::private_folder(&folder).unwrap();
        folder
    }

    #[test]
    fn a_change_goes_up_in_number_and_is_written_down_at_once() {
        let state = folder();
        let mut layouts = Layouts::load(&state);
        assert_eq!(layouts.get("/w").rev, 0);
        let mut layout = Layout::default();
        layout.place("chat:0", &Spot::Edge(Side::Left));
        let kept = layouts.set("/w", 0, layout.clone());
        assert_eq!(kept.rev, 1);
        assert_eq!(kept.layout, layout);
        // What a new bridge reads is the same.
        let back = Layouts::load(&state).get("/w");
        assert_eq!(back, kept);
    }

    #[test]
    fn a_change_on_an_old_number_is_answered_with_the_current_one() {
        let state = folder();
        let mut layouts = Layouts::load(&state);
        let mut first = Layout::default();
        first.place("a", &Spot::Edge(Side::Left));
        layouts.set("/w", 0, first);
        let mut stale = Layout::default();
        stale.place("b", &Spot::Edge(Side::Right));
        let kept = layouts.set("/w", 0, stale);
        assert_eq!(kept.rev, 1);
        assert!(kept.layout.has("a") && !kept.layout.has("b"), "the newer change stands");
    }
}
