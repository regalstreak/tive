//! The layout of every project: its tabs and the blocks in them. It belongs to
//! the bridge, not to an app, so that two windows or two computers show the same
//! and neither can put the other's work away. Every change has a number (`rev`)
//! that goes up with it: an app sends the number it last saw, and a change built
//! on an old one is answered with the current layout instead of being applied.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tive_core::layout::{Layout, Rect, Side, Spot};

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

    /// All blocks that are in a layout, by project.
    pub fn placed(&self) -> BTreeMap<String, BTreeSet<String>> {
        self.all.iter().map(|(folder, kept)| (folder.clone(), kept.layout.blocks().into_iter().collect())).collect()
    }

    /// The projects that someone arranged.
    pub fn folders(&self) -> impl Iterator<Item = &Path> {
        self.all.keys().map(Path::new)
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

    /// A change that an agent asked for, applied in the bridge so that it works
    /// whether or not an app is open. What comes back is what now holds. Listing
    /// changes nothing and does not go up in number.
    pub fn change(&mut self, folder: &str, command: &Value) -> Result<Kept, String> {
        let current = self.get(folder);
        if command["op"].as_str() == Some("list") {
            return Ok(current);
        }
        let mut layout = current.layout;
        apply(&mut layout, command)?;
        Ok(self.set(folder, current.rev, layout))
    }
}

/// Whether a change is one that shows the user something.
pub fn is_to_be_seen(op: &str) -> bool {
    matches!(
        op,
        "open"
            | "move"
            | "split"
            | "beside"
            | "float"
            | "fill"
            | "zoom"
            | "focus"
            | "tab_new"
            | "tab_show"
            | "move_to_tab"
    )
}

/// Those that every project has.
const TOOLS: [&str; 7] = ["changes", "pull", "files", "browser", "terminal", "plugins", "chats"];

impl super::State {
    /// What a layout calls the terminals and views of a project, and their names.
    pub(super) fn block_names(&self, folder: &str) -> Value {
        let all = self.blocks_of(Path::new(folder)).into_iter().filter_map(|block| {
            let kind = block["kind"].as_str().filter(|kind| *kind != "chat")?;
            Some((super::kinds::place(kind, block["id"].as_str()?), block["title"].clone()))
        });
        // What is closed already is still in the layout for a moment, and older apps
        // only say where a web page is, and not what.
        let pages = self.layouts.get(folder).layout.blocks().into_iter().filter(|id| id.contains(':'));
        let pages = pages.map(|id| {
            let name = if id.starts_with("page:") { "Web page" } else { "Closed" };
            (id, name.into())
        });
        Value::Object(pages.chain(all).chain([("chat:0".to_owned(), "Chat".into())]).collect())
    }

    /// A command with the blocks it names, by the start of an id or by a name, as a layout calls them.
    pub(super) fn meant_blocks(&self, folder: &str, command: &Value) -> Result<Value, String> {
        let (names, mut meant) = (self.block_names(folder), command.clone());
        for key in ["block", "anchor", "other"] {
            let Some(word) = command[key].as_str() else { continue };
            if TOOLS.contains(&word) {
                if let Some(one) = stands_for(&self.layouts.get(folder).layout, word) {
                    meant[key] = one.into();
                }
                continue;
            }
            let start = word.split_once(':').map_or(word, |(_, id)| id);
            let known = names.as_object().into_iter().flatten().filter(|(id, name)| {
                let is_named = name.as_str().is_some_and(|name| name.eq_ignore_ascii_case(word));
                is_named || **id == word || (!start.is_empty() && id.split(':').nth(1).unwrap_or("").starts_with(start))
            });
            let known: Vec<_> = known.map(|(id, _)| id.clone()).collect();
            meant[key] = match &known[..] {
                [one] => one.clone().into(),
                [] => {
                    return Err(format!(
                        "there is no block “{word}” here; there is chat, {}, or see: tive list",
                        TOOLS.join(", ")
                    ));
                }
                _ => return Err(format!("several fit “{word}”: {}", known.join(", "))),
            };
        }
        Ok(meant)
    }
}

/// Terminals and web pages are blocks of their own. By the name of the kind one means the one in
/// sight, or else any; an app puts all there are where none is yet.
fn stands_for(layout: &Layout, tool: &str) -> Option<String> {
    let start = match tool {
        "terminal" => "terminal:",
        "browser" => "page:",
        _ => return None,
    };
    let is_one = |id: &String| id.starts_with(start);
    if layout.has(tool) {
        return None;
    }
    let (placed, _) = layout.places(Rect::new(0., 0., 1000., 1000.));
    let shown = placed.iter().map(|stack| stack.shown().to_owned()).find(is_one);
    shown
        .or_else(|| layout.tab().blocks().into_iter().find(is_one))
        .or_else(|| layout.blocks().into_iter().find(is_one))
}

/// A block, where it is, and what shows.
fn describe(layout: &Layout, room: Rect) -> Value {
    let tab = layout.active();
    let (placed, _) = layout.places(room);
    let all: Vec<_> = placed
        .iter()
        .map(|stack| {
            json!({"blocks": stack.blocks.clone(), "shown": stack.shown(), "layer": stack.layer,
                "bounds": [stack.bounds.x, stack.bounds.y, stack.bounds.w, stack.bounds.h]})
        })
        .collect();
    let tabs: Vec<_> = layout
        .tabs()
        .iter()
        .enumerate()
        .map(|(ix, tab)| json!({"at": ix, "name": tab.name, "blocks": tab.blocks()}))
        .collect();
    json!({"active": tab, "tabs": tabs, "stacks": all, "zoomed": layout.zoomed()})
}

fn side_of(command: &Value) -> Result<Side, String> {
    match command["side"].as_str().unwrap_or("right") {
        "left" => Ok(Side::Left),
        "right" => Ok(Side::Right),
        "top" => Ok(Side::Top),
        "bottom" => Ok(Side::Bottom),
        other => Err(format!("there is no side “{other}”; left, right, top or bottom")),
    }
}

fn bounds_of(command: &Value) -> Rect {
    let at = |ix: usize, usual: f64| {
        command["bounds"].as_array().and_then(|bounds| bounds.get(ix)).and_then(Value::as_f64).unwrap_or(usual)
    };
    Rect::new(at(0, 0.28) as f32, at(1, 0.14) as f32, at(2, 0.46) as f32, at(3, 0.62) as f32)
}

fn spot_of(layout: &Layout, command: &Value) -> Result<Spot, String> {
    let anchor = command["anchor"].as_str().map(str::to_owned);
    match command["at"].as_str().unwrap_or("beside") {
        "edge" => Ok(Spot::Edge(side_of(command)?)),
        "float" => Ok(Spot::Float(bounds_of(command))),
        "with" => anchor.map(Spot::With).ok_or_else(|| "say which block it goes with".into()),
        _ => {
            // In this tab, or as the first one in it.
            let block = command["block"].as_str().unwrap_or_default();
            let anchor = anchor.or_else(|| layout.tab().blocks().into_iter().find(|one| one != block));
            Ok(anchor.map_or(Spot::Edge(side_of(command)?), |anchor| {
                Spot::Beside(anchor, side_of(command).unwrap_or(Side::Right))
            }))
        }
    }
}

/// What one `layout_op` does to a project's layout.
fn apply(layout: &mut Layout, command: &Value) -> Result<(), String> {
    let op = command["op"].as_str().unwrap_or_default();
    let block = command["block"].as_str().unwrap_or_default().to_owned();
    let asked = || (!block.is_empty()).then_some(block.clone()).ok_or_else(|| "say which block".to_owned());
    match op {
        "list" => {}
        "open" | "move" => {
            let id = asked()?;
            let spot = spot_of(layout, command)?;
            if !layout.place(&id, &spot) {
                return Err("what it is to go beside is nowhere in the layout; see: tive block list".into());
            }
        }
        "split" | "beside" => {
            let id = asked()?;
            let side = side_of(command)?;
            let anchor = command["anchor"].as_str().map(str::to_owned);
            let anchor = anchor.or_else(|| layout.blocks().into_iter().find(|one| *one != id));
            let anchor = anchor.ok_or_else(|| "there is nothing to split".to_owned())?;
            if !layout.place(&id, &Spot::Beside(anchor, side)) {
                return Err("what is to be split is nowhere in the layout; see: tive block list".into());
            }
        }
        "float" => {
            let id = asked()?;
            let _ = layout.place(&id, &Spot::Float(bounds_of(command)));
        }
        "fill" | "zoom" => {
            let id = asked()?;
            if !layout.has(&id) {
                return Err("nothing here is that block".into());
            }
            layout.toggle_zoom(&id);
        }
        "focus" => {
            let id = asked()?;
            if !layout.has(&id) {
                return Err("nothing here is that block".into());
            }
            layout.choose(&id);
        }
        "swap" => {
            let id = asked()?;
            let other = command["other"].as_str().unwrap_or_default();
            if !layout.swap(&id, other) {
                return Err("those two are not in the same tab".into());
            }
        }
        "resize" => {
            let id = asked()?;
            let part = command["part"].as_f64().unwrap_or(0.5) as f32;
            layout.give(&id, part);
        }
        "close" => {
            let id = asked()?;
            if !layout.has(&id) {
                return Err("nothing here is that block".into());
            }
            layout.remove(&id);
            layout.leave_empty();
        }
        "front" => layout.choose(&asked()?),
        "back" => layout.lower(&asked()?),
        "small" => {
            let id = asked()?;
            let layer = layout.layer_of(&id).ok_or("only what floats in the tab in front can be made small")?;
            let is_small = layout.layers().iter().any(|one| one.id == layer && one.small);
            layout.set_small(layer, !is_small);
        }
        "all_small" => layout.all_small(),
        "even" => layout.even(),
        "only" => layout.only(&asked()?),
        "tab_new" => {
            layout.add_tab(command["name"].as_str().unwrap_or_default());
        }
        "tab_close" => {
            layout.close_tab(command["at"].as_u64().unwrap_or(0) as usize);
        }
        "tab_show" => layout.show_tab(command["at"].as_u64().unwrap_or(0) as usize),
        "tab_name" => {
            layout.name_tab(command["at"].as_u64().unwrap_or(0) as usize, command["name"].as_str().unwrap_or_default());
        }
        "tab_move" => {
            let at = command["at"].as_u64().unwrap_or(0) as usize;
            layout.move_tab(command["from"].as_u64().unwrap_or(0) as usize, at);
        }
        "move_to_tab" => {
            let id = asked()?;
            if !layout.move_block_to_tab(&id, command["at"].as_u64().unwrap_or(0) as usize) {
                return Err("there is no such tab or block".into());
            }
        }
        other => return Err(format!("no idea what “{other}” means")),
    }
    Ok(())
}

/// What an app shows of a project's layout, for `tive block list`.
pub fn summary(layout: &Layout, room: Rect) -> Value {
    describe(layout, room)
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
    fn a_kind_means_the_one_in_sight() {
        let mut layout = Layout::default();
        assert_eq!(stands_for(&layout, "terminal"), None, "an app puts them there");
        layout.place("terminal:a", &Spot::Edge(Side::Left));
        layout.place("terminal:b", &Spot::With("terminal:a".into()));
        assert_eq!(stands_for(&layout, "terminal").as_deref(), Some("terminal:b"));
        assert_eq!((stands_for(&layout, "files"), stands_for(&layout, "browser")), (None, None));
        layout.place("terminal", &Spot::Edge(Side::Right));
        assert_eq!(stands_for(&layout, "terminal"), None, "it is itself there");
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
