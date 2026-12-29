//! Every block there is, as the bridge keeps them: chats, terminals, web pages,
//! views of plugins, and the tools of a project. An app that follows the board
//! has all of them, in sight or not, and is told what changes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One block, the same on every device.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Card {
    pub id: String,
    /// What a layout calls it: `terminal:ID`, `page:ID`, `files`.
    pub place: String,
    pub kind: String,
    pub title: String,
    /// open, working, waiting, done or failed.
    pub state: String,
    /// The folder of the project it is in.
    pub project: String,
    /// The chat that started it.
    pub by: Option<String>,
    /// Of a chat its agent, of a view its plugin.
    pub agent: Option<String>,
    /// What it does now, and how far it is, of a hundred.
    pub activity: Option<String>,
    pub progress: Option<u64>,
    /// Of a web page.
    pub address: Option<String>,
    /// It is somewhere in the layout of its project. It runs either way.
    pub shown: bool,
    /// How often someone sent a page elsewhere: apps that show it go along.
    pub led: u64,
}

/// All of them, by project and id: the tools have the same id in every project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    cards: BTreeMap<(String, String), Card>,
    /// The bridge keeps one, and has said so.
    pub known: bool,
}

impl Board {
    /// `board` says all there is, `board_changed` what is new and what is gone.
    pub fn hear(&mut self, frame: &Value) {
        if frame["type"] == "board" {
            self.cards.clear();
            self.known = true;
        }
        let key = |card: &Card| (card.project.clone(), card.id.clone());
        for gone in frame["gone"].as_array().into_iter().flatten() {
            if let Ok(card) = Card::deserialize(gone) {
                self.cards.remove(&key(&card));
            }
        }
        let new = frame["blocks"].as_array().into_iter().flatten();
        self.cards.extend(new.filter_map(|card| Card::deserialize(card).ok()).map(|card| (key(&card), card)));
    }

    pub fn of<'a>(&'a self, project: &'a str) -> impl Iterator<Item = &'a Card> {
        self.cards.values().filter(move |card| card.project == project)
    }

    /// By its id. Those of tools are not enough to tell which is meant.
    pub fn by_id(&self, id: &str) -> Option<&Card> {
        self.cards.values().find(|card| card.id == id)
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_changes_is_put_into_what_is_known() {
        let mut board = Board::default();
        let files = |project: &str| json!({"id": "files", "kind": "files", "project": project, "new": "ignored"});
        board.hear(&json!({"type": "board", "blocks": [files("/a"), files("/b"),
            {"id": "t", "kind": "terminal", "project": "/a", "title": "old"}]}));
        assert_eq!((board.len(), board.known), (3, true));
        board.hear(&json!({"type": "board_changed", "blocks": [{"id": "t", "project": "/a", "title": "new"}],
            "gone": [{"id": "files", "project": "/b"}]}));
        assert_eq!(board.of("/a").count(), 2);
        assert_eq!((board.of("/b").count(), &*board.by_id("t").unwrap().title), (0, "new"));
        board.hear(&json!({"type": "board", "blocks": []}));
        assert!(board.is_empty());
    }
}
