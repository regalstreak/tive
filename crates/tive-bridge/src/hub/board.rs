//! The board: every block there is, of every kind, as the bridge keeps them. A
//! block has one id, a kind, a name, a state and a project, and that is the same
//! on every device, whether or not it is in sight anywhere. Chats, terminals,
//! views and the bridge's own pages are kept by whoever runs them, and are only
//! gathered here. What nothing runs for, a web page that an app shows, is
//! written down in `blocks.json`, so that it is there on every device as well.
//!
//! `block_open`, `block_call` and `block_close` are the same for every kind;
//! `kinds.rs` says what each can do.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{State, kinds, layouts, string, text_of};

/// Changes of a moment are told together.
const TICK: std::time::Duration = std::time::Duration::from_millis(250);
/// So long a page is kept that is in no layout: it was closed, or is on its way.
const LINGERS: i64 = 24 * 60 * 60 * 1000;
const MOST_PAGES: usize = 500;

/// A web page that apps show, which nothing runs for here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Page {
    project: String,
    address: String,
    title: String,
    /// Given by the user, instead of the title.
    name: Option<String>,
    by: Option<String>,
    /// When it was last told of, or seen in a layout.
    at: i64,
    /// How often someone sent it elsewhere, for the apps that show it to follow.
    /// Where they went by themselves does not count: each has a page of its own.
    led: u64,
    /// It was taken out of the layout, and may be brought back for a while.
    closed: bool,
}

/// By project and id, as the tools have the same id everywhere.
type Seen = HashMap<(String, String), Value>;

#[derive(Default)]
pub(super) struct Board {
    file: PathBuf,
    pages: BTreeMap<String, Page>,
    /// Who hears of changes, and of which project if not of all.
    follow: HashMap<u64, Option<String>>,
    seen: Seen,
    ticking: bool,
}

impl Board {
    pub(super) fn load(file: PathBuf) -> Self {
        let kept: Value =
            std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { file, pages: serde_json::from_value(kept["pages"].clone()).unwrap_or_default(), ..Self::default() }
    }

    fn save(&self) {
        let body = json!({"pages": self.pages}).to_string();
        if let Err(error) = crate::config::write_private(&self.file, body.as_bytes()) {
            crate::log!("could not save the blocks: {error}");
        }
    }

    pub(super) fn forget(&mut self, conn: u64) {
        self.follow.remove(&conn);
    }

    pub(super) fn has(&self, page: &str) -> bool {
        self.pages.contains_key(page)
    }

    pub(super) fn project_of(&self, page: &str) -> Option<PathBuf> {
        self.pages.get(page).map(|page| PathBuf::from(&page.project))
    }

    pub(super) fn folders(&self) -> impl Iterator<Item = PathBuf> {
        self.pages.values().map(|page| PathBuf::from(&page.project))
    }

    /// Another project has it from now on.
    pub(super) fn move_to(&mut self, page: &str, project: &str) {
        if let Some(page) = self.pages.get_mut(page) {
            project.clone_into(&mut page.project);
            page.closed = false;
            self.save();
        }
    }

    pub(super) fn rename(&mut self, page: &str, name: &str) {
        if let Some(page) = self.pages.get_mut(page) {
            page.name = Some(name.to_owned());
            self.save();
        }
    }

    /// Pages went from a layout, or are in it again.
    pub(super) fn placed(&mut self, before: &tive_core::layout::Layout, now: &tive_core::layout::Layout) {
        let mut has_changed = false;
        for (id, page) in &mut self.pages {
            let place = kinds::place("page", id);
            let closed = match (before.has(&place), now.has(&place)) {
                (true, false) => true,
                (_, true) => false,
                _ => page.closed,
            };
            has_changed |= std::mem::replace(&mut page.closed, closed) != closed;
        }
        if has_changed {
            self.save();
        }
    }

    /// The pages of apps, as cards.
    pub(super) fn cards(&self) -> impl Iterator<Item = Value> {
        self.pages.iter().filter(|(_, page)| !page.closed).map(|(id, page)| {
            let host = page.address.split_once("://").map_or(&*page.address, |(_, rest)| rest);
            let host = host.split('/').next().unwrap_or_default();
            let title = page.name.as_deref().into_iter().chain([&*page.title, host, "Web page"]);
            let title = title.map(str::trim).find(|title| !title.is_empty());
            json!({"id": id, "kind": "page", "title": title, "state": "open", "by": page.by,
                "folder": page.project, "address": page.address, "led": page.led})
        })
    }

    /// Forgets pages that have been in no layout for long.
    fn sweep(&mut self, placed: &BTreeSet<String>) {
        let now = crate::now_ms();
        let before = self.pages.len();
        for (id, page) in &mut self.pages {
            if placed.contains(&kinds::place("page", id)) {
                page.at = now;
            }
        }
        self.pages.retain(|_, page| now - page.at < LINGERS);
        while self.pages.len() > MOST_PAGES {
            let oldest = self.pages.iter().min_by_key(|(_, page)| page.at).map(|(id, _)| id.clone());
            oldest.and_then(|id| self.pages.remove(&id));
        }
        if self.pages.len() != before {
            self.save();
        }
    }
}

fn key(card: &Value) -> (String, String) {
    (text_of(card, "project").to_owned(), text_of(card, "id").to_owned())
}

/// What is new or different, and what is gone.
fn changes(before: &Seen, now: &Seen) -> (Vec<Value>, Vec<Value>) {
    let new = now.iter().filter(|(key, card)| before.get(*key) != Some(card)).map(|(_, card)| card.clone());
    let gone = before.keys().filter(|key| !now.contains_key(*key));
    (new.collect(), gone.map(|(project, id)| json!({"project": project, "id": id})).collect())
}

impl State {
    /// Every block of every project, or of one.
    fn cards(&self, project: Option<&str>) -> Vec<Value> {
        let placed = self.layouts.placed();
        let is_wanted = |folder: &str| project.is_none_or(|project| project == folder);
        let folders: BTreeSet<_> = self
            .folders()
            .into_iter()
            .map(|folder| folder.to_string_lossy().into_owned())
            .chain(placed.keys().cloned())
            .collect();
        let nothing = BTreeSet::new();
        let mut all = Vec::new();
        for folder in folders.iter().filter(|folder| is_wanted(folder)) {
            let here = placed.get(folder).unwrap_or(&nothing);
            for tool in kinds::tools() {
                all.push(json!({"id": tool.name, "place": tool.name, "kind": tool.name, "title": match tool.name { "chats" => "List of chats".into(), "pull" => "Pull request".into(), name => capital(name) },
                    "state": "open", "project": folder, "shown": here.contains(tool.name)}));
            }
        }
        for mut card in self.every_block() {
            let folder = text_of(&card, "folder").to_owned();
            if !is_wanted(&folder) {
                continue;
            }
            let place = kinds::place(text_of(&card, "kind"), text_of(&card, "id"));
            // A layout has a chat, and which one that is depends on who looks.
            let is_open = self.sessions.get(text_of(&card, "id")).is_some_and(|session| !session.viewers.is_empty());
            let shown = is_open || placed.get(&folder).is_some_and(|here| here.contains(&place));
            (card["project"], card["place"], card["shown"]) = (folder.into(), place.into(), shown.into());
            all.push(card);
        }
        all
    }

    /// Something happened, after which blocks may be different.
    pub(super) fn board_later(&mut self) {
        if !self.board.follow.is_empty() && !std::mem::replace(&mut self.board.ticking, true) {
            self.hub.after(TICK, super::Msg::BoardTick);
        }
    }

    /// Tells those who follow what is different by now.
    pub(super) fn board_poll(&mut self) {
        self.board.ticking = false;
        if self.board.follow.is_empty() {
            return self.board.seen.clear();
        }
        let now: Seen = self.cards(None).into_iter().map(|card| (key(&card), card)).collect();
        let (new, gone) = changes(&self.board.seen, &now);
        self.board.seen = now;
        if new.is_empty() && gone.is_empty() {
            return;
        }
        for (conn, project) in &self.board.follow {
            let ours = |card: &&Value| project.as_ref().is_none_or(|project| card["project"] == **project);
            let (new, gone): (Vec<_>, Vec<_>) = (new.iter().filter(ours).collect(), gone.iter().filter(ours).collect());
            if !new.is_empty() || !gone.is_empty() {
                self.send(*conn, &json!({"type": "board_changed", "blocks": new, "gone": gone}));
            }
        }
    }

    pub(super) fn board_sweep(&mut self) {
        let placed = self.layouts.placed().into_values().flatten().collect();
        self.board.sweep(&placed);
    }

    /// Whether whoever asks may do something with a block: an agent only with what
    /// is in its project, or what it started.
    fn is_reachable(&mut self, sid: &str, command: &Value, id: &str) -> bool {
        if sid.is_empty() || kinds::tools().any(|tool| tool.name == id) {
            return true;
        }
        let is_child = self.marks.children.get(id).is_some_and(|child| child.by == sid);
        let folder = self.project_of(sid, command);
        is_child
            || (self.folder_of(id).is_some() && self.folder_of(id) == folder)
            || self.every_block().iter().any(|one| text_of(one, "id") == id && one["by"] == *sid)
    }

    /// `board`, `board_follow`, `kinds`, `page_keep`, `block_open` and `block_call`.
    pub(super) fn board_command(&mut self, conn: u64, command: &Value) -> bool {
        let kind = text_of(command, "type").to_owned();
        if !matches!(
            &*kind,
            "board" | "board_follow" | "kinds" | "page_keep" | "block_open" | "block_call" | "project_close"
        ) {
            return false;
        }
        let sid = text_of(command, "sid").to_owned();
        match self.board_answer(conn, &sid, &kind, command) {
            Ok(Some(mut answer)) => {
                answer["id"] = command["id"].clone();
                self.send(conn, &answer);
            }
            // Whoever does it answers.
            Ok(None) => {}
            Err(why) => {
                let error = json!({"type": "error", "cmd": kind, "id": command["id"], "sid": command["sid"],
                    "message": why});
                self.send(conn, &error);
            }
        }
        true
    }

    fn board_answer(&mut self, conn: u64, sid: &str, kind: &str, command: &Value) -> Result<Option<Value>, String> {
        match kind {
            "kinds" => Ok(Some(json!({"type": "kinds", "kinds": kinds::wire()}))),
            "board" | "board_follow" => {
                // An agent sees its own project, whatever it asks for.
                let is_all = sid.is_empty() && string(command, "folder").is_none() && string(command, "cwd").is_none();
                let project =
                    if is_all { None } else { Some(self.layout_folder(sid, command).ok_or("no such project")?) };
                if kind == "board_follow" {
                    if command["on"] == false {
                        self.board.forget(conn);
                        return Ok(Some(json!({"type": "board_left"})));
                    }
                    // So that what it is told next goes on from here.
                    self.board_poll();
                    self.board.follow.insert(conn, project.clone());
                    if self.board.seen.is_empty() {
                        self.board.seen = self.cards(None).into_iter().map(|card| (key(&card), card)).collect();
                    }
                }
                Ok(Some(json!({"type": "board", "project": project, "blocks": self.cards(project.as_deref())})))
            }
            "project_close" => self.close_project(sid, command).map(Some),
            "page_keep" => self.keep_page(sid, command).map(Some),
            "block_open" => self.open_block(conn, sid, command),
            _ => {
                let block = text_of(command, "block").to_owned();
                let method = string(command, "method").ok_or("say which method")?;
                if !self.is_reachable(sid, command, &block) {
                    return Err("there is no such block in this project".into());
                }
                let mut frame = self.called(&block, method, &command["params"])?;
                for key in ["sid", "cwd", "folder", "id"] {
                    if !command[key].is_null() {
                        frame[key] = command[key].clone();
                    }
                }
                // As if it had been asked for by its own name, with the same questions.
                self.command(conn, frame, false);
                Ok(None)
            }
        }
    }

    /// The frame for a method of a block.
    fn called(&self, block: &str, method: &str, params: &Value) -> Result<Value, String> {
        if let Some(tool) = kinds::tools().find(|tool| tool.name == block) {
            return kinds::frame(tool, block, method, params);
        }
        let card = self.every_block().into_iter().find(|one| text_of(one, "id") == block);
        // One that was closed a moment ago can still be brought back.
        let name = match &card {
            Some(card) => text_of(card, "kind").to_owned(),
            None if method == "reopen" && block.starts_with("v-") => "view".into(),
            None if method == "reopen" => "terminal".into(),
            None => return Err("there is no such block".into()),
        };
        let kind = kinds::kind(&name).ok_or("there is no such kind of block")?;
        let known = kinds::frame(kind, block, method, params);
        match card.filter(|_| known.is_err() && name == "view") {
            Some(card) => Ok(json!({"type": "plugin_call", "plugin": card["agent"], "view": block, "method": method,
                "params": params})),
            // The bridge's own pages are led by the browser that has them.
            None if name == "page" && method == "go" && self.pages.has(block) => {
                Ok(json!({"type": "page_go", "page": block, "address": params["address"]}))
            }
            None => known,
        }
    }

    /// An app says where a page is, or someone sends it elsewhere. Those who show it follow the board.
    fn keep_page(&mut self, sid: &str, command: &Value) -> Result<Value, String> {
        let id = kinds::bare(text_of(command, "page")).to_owned();
        if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("that is not the id of a page".into());
        }
        if !sid.is_empty() && self.marks.no_browsing {
            return Err("the settings of Tive do not let agents use the browser".into());
        }
        if command["gone"] == true {
            self.board.pages.remove(&id);
            self.board.save();
            return Ok(json!({"type": "page_kept", "page": id}));
        }
        let address = match string(command, "address") {
            Some(typed) if typed.is_empty() => Some(String::new()),
            Some(typed) => Some(tive_proto::address::of(typed).ok_or("only http and https addresses can be opened")?),
            None => None,
        };
        let known = self.board.pages.get(&id).cloned();
        // Only an app knows of a page that nobody opened here.
        if known.is_none() && command["lead"] == true {
            return Err("there is no such page".into());
        }
        let mut page = match known.clone() {
            Some(page) => page,
            None => {
                let project = self.layout_folder(sid, command).ok_or("no such project")?;
                Page { project, by: Some(sid.to_owned()).filter(|sid| !sid.is_empty()), ..Page::default() }
            }
        };
        if let Some(address) = address.filter(|address| *address != page.address) {
            // What the one before was called says nothing about this one.
            (page.address, page.title) = (address, String::new());
            page.led += u64::from(command["lead"] == true);
        }
        if let Some(title) = string(command, "title") {
            page.title = title.chars().take(200).collect();
        }
        let is_new = known.as_ref() != Some(&page);
        page.at = crate::now_ms();
        self.board.pages.insert(id.clone(), page);
        if is_new {
            self.board.save();
        }
        Ok(json!({"type": "page_kept", "page": id}))
    }

    /// A page of the apps goes, and from the layout as well.
    pub(super) fn close_page(&mut self, id: &str) {
        let Some(page) = self.board.pages.remove(id) else { return };
        self.board.save();
        let close = json!({"op": "close", "block": kinds::place("page", id)});
        let before = self.layouts.get(&page.project).layout;
        // It stays known for as long as that can be undone.
        self.board.pages.insert(id.to_owned(), page.clone());
        self.board.pages.entry(id.to_owned()).and_modify(|page| page.closed = true);
        if let Ok(kept) = self.layouts.change(&page.project, &close) {
            self.layout_changed(&page.project, before, &kept.layout);
            self.broadcast(&layouts::Layouts::frame(&page.project, &kept));
        }
    }

    /// A new block of any kind, and where it goes: beside what is there, or as the
    /// words of `tive block open` say, or nowhere with `hidden`.
    fn open_block(&mut self, conn: u64, sid: &str, command: &Value) -> Result<Option<Value>, String> {
        let name = string(command, "kind").ok_or("say which kind of block")?;
        let folder = self.layout_folder(sid, command).ok_or("no such project")?;
        let id = match name {
            "terminal" => {
                let started = self.shells.start(Path::new(&folder), command, sid);
                let id = started.map_err(|why| format!("could not start a terminal: {why}"))?;
                self.terminals_changed();
                id
            }
            "page" => {
                let id = uuid::Uuid::new_v4().simple().to_string();
                let mut page = command.clone();
                page["page"] = id.clone().into();
                if let Some(name) = string(command, "name") {
                    page["title"] = name.into();
                }
                self.keep_page(sid, &page)?;
                id
            }
            "chat" if sid.is_empty() => {
                return Err("start a chat with `new`, or from a chat to have one beside it".into());
            }
            "chat" => {
                let id = self.start_beside(conn, sid, command)?;
                // It shows in the chat that started it.
                return Ok(Some(json!({"type": "block_opened", "block": id, "kind": name,
                    "place": kinds::place(name, &id)})));
            }
            "view" => {
                let mut frame = command.clone();
                (frame["type"], frame["show"]) = ("view_open".into(), (command["hidden"] != true).into());
                frame["name"] = command["view"].clone();
                self.command(conn, frame, false);
                return Ok(None);
            }
            tool if kinds::kind(tool).is_some_and(|kind| kind.is_tool) => tool.to_owned(),
            other => {
                let known: Vec<_> = kinds::names().collect();
                return Err(format!("there is no kind “{other}”; there is {}", known.join(", ")));
            }
        };
        let place = kinds::place(name, &id);
        if command["hidden"] != true {
            let mut op = json!({"op": "open", "block": place});
            for key in ["at", "side", "anchor", "bounds"] {
                op[key] = command[key].clone();
            }
            let op = self.meant_blocks(&folder, &op)?;
            let kept = self.layouts.change(&folder, &op)?;
            self.broadcast(&layouts::Layouts::frame(&folder, &kept));
        }
        Ok(Some(json!({"type": "block_opened", "block": id, "kind": name, "place": place})))
    }
}

fn capital(word: &str) -> String {
    let mut all = word.chars();
    all.next().map(|first| first.to_uppercase().chain(all).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_different_is_told() {
        let card = |id: &str, title: &str| json!({"id": id, "project": "/a", "title": title});
        let seen = |cards: &[Value]| cards.iter().map(|card| (key(card), card.clone())).collect::<Seen>();
        let before = seen(&[card("a", "A"), card("b", "B"), card("c", "C")]);
        let now = seen(&[card("a", "A"), card("b", "new"), card("d", "D")]);
        let (mut new, gone) = changes(&before, &now);
        new.sort_by_key(|card| text_of(card, "id").to_owned());
        assert_eq!(new, [card("b", "new"), card("d", "D")]);
        assert_eq!(gone, [json!({"project": "/a", "id": "c"})]);
    }

    #[test]
    fn a_page_is_kept_while_it_is_in_a_layout() {
        let mut board = Board::default();
        let old = Page { at: crate::now_ms() - LINGERS - 1, ..Page::default() };
        board.pages = [("in".to_owned(), old.clone()), ("out".to_owned(), old)].into();
        board.file = std::env::temp_dir().join(format!("tive-board-{}.json", uuid::Uuid::new_v4().simple()));
        board.sweep(&["page:in".to_owned()].into());
        assert!(board.has("in") && !board.has("out"));
        assert_eq!(Board::load(board.file.clone()).pages.len(), 1);
    }
}
