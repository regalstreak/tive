//! What is done to several tabs, or by key, and how a window follows a layout
//! that another device changed.

use super::{Layout, Node, Rect, Side, Spot, Tab};

impl Layout {
    /// The layout as another device has it now, while this one goes on looking at
    /// the tab it looked at: that with most of the same blocks.
    pub fn followed_from(mut self, before: &Self) -> Self {
        let mine = before.tab();
        let blocks = mine.blocks();
        let shared = |tab: &Tab| blocks.iter().filter(|block| tab.has(block)).count();
        let most = (0..self.tabs.len()).max_by_key(|at| (shared(&self.tabs[*at]), usize::from(*at == before.active)));
        if let Some(at) = most.filter(|at| shared(&self.tabs[*at]) > 0) {
            self.active = at;
        } else if before.active < self.tabs.len() && self.tabs[before.active].is_empty() == mine.is_empty() {
            self.active = before.active;
        }
        self
    }

    /// Whether only the tab that is looked at is another one.
    pub fn differs_only_in_sight(&self, other: &Self) -> bool {
        self.active != other.active && self.tabs == other.tabs
    }

    /// Several tabs go at once. One stays, empty if need be.
    pub fn close_tabs(&mut self, which: &[usize]) {
        let looked_at = self.active;
        let mut kept = Vec::new();
        let mut active = 0;
        for (at, tab) in std::mem::take(&mut self.tabs).into_iter().enumerate() {
            if which.contains(&at) {
                continue;
            }
            if at <= looked_at {
                active = kept.len();
            }
            kept.push(tab);
        }
        if kept.is_empty() {
            kept.push(Tab::default());
        }
        (self.tabs, self.active) = (kept, active);
    }

    /// Several tabs become one, side by side, where the first of them was.
    pub fn join_tabs(&mut self, which: &[usize]) {
        let mut which: Vec<_> = which.iter().copied().filter(|at| *at < self.tabs.len()).collect();
        which.sort_unstable();
        which.dedup();
        let Some((first, others)) = which.split_first().filter(|(_, others)| !others.is_empty()) else { return };
        let mut joined = std::mem::take(&mut self.tabs[*first]);
        for at in others {
            let tab = std::mem::take(&mut self.tabs[*at]);
            joined.tiled = match (joined.tiled.take(), tab.tiled) {
                (Some(one), Some(other)) => {
                    Some(Node::Split { across: true, ratio: 0.5, first: Box::new(one), second: Box::new(other) })
                }
                (one, other) => one.or(other),
            };
            for mut layer in tab.layers {
                joined.made += 1;
                layer.id = joined.made;
                joined.layers.push(layer);
            }
        }
        joined.zoomed = None;
        self.tabs[*first] = joined;
        self.active = *first;
        self.close_tabs(others);
        self.active = *first;
        self.even();
    }

    /// Takes out a tab as it is, to be put into another layout.
    pub fn take_tab(&mut self, at: usize) -> Option<Tab> {
        let tab = self.tabs.get(at)?.clone();
        self.close_tabs(&[at]);
        Some(tab)
    }

    /// All that floats gets small, or comes back if all of it is.
    pub fn all_small(&mut self) {
        let small = self.layers().iter().any(|layer| !layer.small);
        self.tab_mut().layers.iter_mut().for_each(|layer| layer.small = small);
    }

    /// Moves a block beyond the one next to it, or to that side of all others if
    /// there is none. False if it is alone.
    pub fn move_towards(&mut self, block: &str, side: Side, room: Rect) -> bool {
        if self.tab().blocks().len() < 2 {
            return false;
        }
        let spot = match self.next_to(block, side, room) {
            Some(next) => Spot::Beside(next, side),
            None => Spot::Edge(side),
        };
        self.place(block, &spot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs(all: &[&[&str]]) -> Layout {
        let mut layout = Layout::default();
        for (at, blocks) in all.iter().enumerate() {
            if at > 0 {
                layout.add_tab("");
            }
            for block in *blocks {
                layout.place(block, &Spot::Edge(Side::Right));
            }
        }
        layout
    }

    #[test]
    fn a_window_stays_at_its_tab_when_another_changes_the_layout() {
        let mut here = tabs(&[&["a", "b"], &["c"], &["d"]]);
        here.show_tab(1);
        let mut there = here.clone();
        there.show_tab(2);
        assert!(there.differs_only_in_sight(&here));
        assert_eq!(there.clone().followed_from(&here).active(), 1);
        // Also when its tab is somewhere else now, or has more in it.
        there.move_tab(1, 0);
        there.place("e", &Spot::Beside("c".into(), Side::Right));
        assert!(!there.differs_only_in_sight(&here));
        let now = there.followed_from(&here);
        assert_eq!(now.tab().blocks(), ["c", "e"]);
        // Its tab was closed there: it looks at what they look at.
        let mut there = here.clone();
        there.close_tab(1);
        there.show_tab(1);
        assert_eq!(there.followed_from(&here).tab().blocks(), ["d"]);
    }

    #[test]
    fn several_tabs_are_closed_or_become_one() {
        let mut layout = tabs(&[&["a"], &["b"], &["c"], &["d"]]);
        layout.show_tab(2);
        let mut closed = layout.clone();
        closed.close_tabs(&[0, 3]);
        assert_eq!((closed.blocks(), closed.active()), (vec!["b".to_owned(), "c".to_owned()], 1));
        closed.close_tabs(&[0, 1]);
        assert!(closed.is_empty() && closed.tabs().len() == 1);
        layout.join_tabs(&[3, 1]);
        assert_eq!((layout.tabs().len(), layout.active()), (3, 1));
        assert_eq!(layout.tab().blocks(), ["b", "d"]);
        let tab = layout.take_tab(1).unwrap();
        assert_eq!((tab.blocks().len(), layout.blocks().len()), (2, 2));
    }

    #[test]
    fn a_block_is_moved_by_key() {
        let room = Rect::new(0., 0., 1200., 800.);
        let mut layout = tabs(&[&["a", "b", "c"]]);
        assert!(layout.move_towards("a", Side::Right, room));
        assert_eq!(layout.blocks(), ["b", "a", "c"]);
        assert!(layout.move_towards("a", Side::Top, room));
        assert_eq!(layout.blocks(), ["a", "b", "c"]);
        assert!(!tabs(&[&["a"]]).move_towards("a", Side::Left, room));
    }

    #[test]
    fn all_that_floats_gets_small_and_comes_back() {
        let mut layout = tabs(&[&["a", "b", "c"]]);
        for block in ["b", "c"] {
            layout.place(block, &Spot::Float(Rect::new(0.1, 0.1, 0.4, 0.4)));
        }
        layout.set_small(1, true);
        layout.all_small();
        assert!(layout.layers().iter().all(|layer| layer.small));
        layout.all_small();
        assert!(layout.layers().iter().all(|layer| !layer.small));
    }
}
