//! Closing, and back again. Whatever leaves a layout is remembered with where it
//! was, by whichever device or agent did it, so that `undo` puts back the last of
//! it in its place: a block, several, a tab, or all of a project. What ran goes on
//! meanwhile, for as long as the user has chosen.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{Value, json};
use tive_core::layout::{Layout, Side, Spot};

use super::{State, kinds, layouts, text_of};
use crate::failure::Code;

const MOST: usize = 20;

/// One change of a layout that took something away.
struct Gone {
    at: Instant,
    before: Layout,
    after: Layout,
    /// As the layout calls them.
    blocks: Vec<String>,
    name: String,
    /// Chats that were put away along with a project.
    chats: Vec<String>,
}

#[derive(Default)]
pub(super) struct Undo {
    all: HashMap<String, Vec<Gone>>,
}

impl Undo {
    fn note(&mut self, folder: &str, gone: Gone) {
        let all = self.all.entry(folder.to_owned()).or_default();
        all.retain(|one| one.at.elapsed() < crate::shells::undo_time());
        all.push(gone);
        if all.len() > MOST {
            all.remove(0);
        }
    }

    fn take(&mut self, folder: &str) -> Option<Gone> {
        let all = self.all.get_mut(folder)?;
        all.retain(|one| one.at.elapsed() < crate::shells::undo_time());
        all.pop()
    }

    /// When the last thing went that is still remembered.
    fn last(&self, folder: &str) -> Option<&Gone> {
        self.all.get(folder)?.last().filter(|one| one.at.elapsed() < crate::shells::undo_time())
    }
}

impl State {
    /// A layout is another one now, whoever did it.
    pub(super) fn layout_changed(&mut self, folder: &str, before: Layout, now: &Layout) {
        self.board.placed(&before, now);
        let is_gone = |block: &String| !now.has(block) && block != "chat:0";
        let blocks: Vec<_> = before.blocks().into_iter().filter(is_gone).collect();
        if blocks.is_empty() {
            // Something that came back was brought back by the app that closed it.
            let all = self.undo.all.get_mut(folder);
            all.into_iter().for_each(|all| all.retain(|one| !one.blocks.iter().all(|block| now.has(block))));
            return;
        }
        let names = self.block_names(folder);
        let said = |block: &String| names[block].as_str().map_or_else(|| block.clone(), str::to_owned);
        let name = match &blocks[..] {
            [one] => said(one),
            all => format!("{} blocks", all.len()),
        };
        self.undo
            .note(folder, Gone { at: Instant::now(), before, after: now.clone(), blocks, name, chats: Vec::new() });
    }

    /// `undo`: puts back what was closed last in this project, and says what it was.
    pub(super) fn undone(&mut self, sid: &str, command: &Value) -> Value {
        let id = command["id"].clone();
        let folder = self.layout_folder(sid, command);
        let path = folder.as_ref().map(PathBuf::from);
        // A terminal that was in no layout is only known to the terminals.
        let shell = path.as_ref().and_then(|folder| self.shells.last_closed(folder));
        let is_known = |undo: &Undo, shell: &str| {
            let place = kinds::place("terminal", shell);
            folder.as_ref().and_then(|folder| undo.last(folder)).is_some_and(|gone| gone.blocks.contains(&place))
        };
        if let Some((terminal, name)) = shell.filter(|(shell, _)| !is_known(&self.undo, shell))
            && self.shells.reopen(&terminal)
        {
            self.terminals_changed();
            return json!({"type": "undone", "id": id, "terminal": terminal, "name": name});
        }
        let gone = folder.as_ref().and_then(|folder| self.undo.take(folder));
        if let Some((folder, gone)) = folder.as_ref().zip(gone) {
            return self.put_back(folder, gone, &id);
        }
        let view = path.as_ref().and_then(|folder| self.plugins.last_closed(folder));
        if let Some((view, name)) = view.filter(|(view, _)| self.plugins.reopen(view)) {
            return json!({"type": "undone", "id": id, "view": view, "name": name});
        }
        json!({"type": "error", "cmd": "undo", "id": id, "code": Code::NotFound.word(),
            "message": "nothing was closed here lately", "next": Code::NotFound.next()})
    }

    fn put_back(&mut self, folder: &str, gone: Gone, id: &Value) -> Value {
        let mut before = gone.before;
        for block in &gone.blocks {
            let bare = kinds::bare(block);
            let is_there = match block.split_once(':').map(|(kind, _)| kind) {
                Some("terminal") => self.shells.reopen(bare) || self.shells.project_of(bare).is_some(),
                Some("view") => self.plugins.reopen(bare) || self.plugins.has(bare),
                _ => true,
            };
            if !is_there {
                before.remove(block);
            }
        }
        for chat in &gone.chats {
            self.marks.archived.remove(chat);
        }
        if !gone.chats.is_empty() {
            self.save_marks();
            self.schedule_scan();
        }
        self.terminals_changed();
        let kept = self.layouts.get(folder);
        // Only what is missing, if it was arranged differently since.
        let layout = if kept.layout == gone.after || kept.layout.differs_only_in_sight(&gone.after) {
            before
        } else {
            let mut now = kept.layout.clone();
            for block in gone.blocks.iter().filter(|block| before.has(block) && !kept.layout.has(block)) {
                now.place(block, &Spot::Edge(Side::Right));
            }
            now
        };
        let was = kept.layout;
        let kept = self.layouts.set(folder, kept.rev, layout);
        self.board.placed(&was, &kept.layout);
        let mut frame = layouts::Layouts::frame(folder, &kept);
        frame["looks"] = true.into();
        self.broadcast(&frame);
        let blocks: Vec<_> = gone.blocks.iter().map(|block| kinds::bare(block)).collect();
        let terminal = gone.blocks.iter().find_map(|block| block.strip_prefix("terminal:"));
        json!({"type": "undone", "id": id, "blocks": blocks, "terminal": terminal, "name": gone.name})
    }

    /// `tab_to {at, to}`: a tab of one project goes to another, with what runs in it.
    pub(super) fn tab_to(&mut self, folder: &str, command: &Value) -> Result<(), String> {
        if !text_of(command, "sid").is_empty() {
            return Err("only the user moves things to another project".into());
        }
        let to = crate::config::real(Path::new(text_of(command, "to"))).map_err(|_| "there is no such folder")?;
        let known = self
            .folders()
            .into_iter()
            .find(|known| *known == to || crate::config::real(known).is_ok_and(|real| real == to));
        let to = known.ok_or("that is no project of Tive yet; start a chat in it first")?;
        let target = to.to_string_lossy().into_owned();
        if target == folder {
            return Err("it is in that project already".into());
        }
        let from = self.layouts.get(folder);
        let mut left = from.layout.clone();
        let at = command["at"].as_u64().unwrap_or(left.active() as u64) as usize;
        let mut tab = left.take_tab(at).ok_or("there is no such tab")?;
        let mut stays = Vec::new();
        for block in tab.blocks() {
            let bare = kinds::bare(&block).to_owned();
            match block.split_once(':').map(|(kind, _)| kind) {
                Some("terminal") => self.shells.move_to(&bare, &to),
                Some("page") => self.board.move_to(&bare, &target),
                // The files and changes of a project are its own, and so is what a plugin showed of it.
                _ => {
                    tab.remove_block(&block);
                    stays.push(block);
                }
            }
        }
        if tab.is_empty() {
            return Err("nothing in this tab can go to another project: only terminals and web pages can".into());
        }
        for block in stays {
            left.place(&block, &Spot::Edge(Side::Right));
        }
        self.terminals_changed();
        let mut there = self.layouts.get(&target);
        // Nothing was ever arranged there, so all it has is the chat.
        if there.layout.is_empty() {
            there.layout.place("chat:0", &Spot::Edge(Side::Left));
        }
        there.layout.add_whole_tab(tab);
        for (folder, rev, layout) in [(folder, from.rev, left), (&*target, there.rev, there.layout)] {
            let kept = self.layouts.set(folder, rev, layout);
            self.broadcast(&layouts::Layouts::frame(folder, &kept));
        }
        Ok(())
    }

    /// `project_close {folder}`: everything of a project goes at once, to be brought back with
    /// `undo`: its terminals and views, what it shows, and its chats, which are put away.
    pub(super) fn close_project(&mut self, sid: &str, command: &Value) -> Result<Value, String> {
        if !sid.is_empty() {
            return Err("only the user closes a project".into());
        }
        let folder = self.layout_folder(sid, command).ok_or("no such project")?;
        let path = PathBuf::from(&folder);
        let here = |state: &Self| {
            let chats = state.sessions.iter().filter(|(_, session)| session.cwd == path);
            chats.map(|(sid, session)| (sid.clone(), session.busy)).collect::<Vec<_>>()
        };
        let chats = here(self);
        if let Some(count) = Some(chats.iter().filter(|(_, busy)| *busy).count()).filter(|count| *count > 0) {
            return Err(format!("{count} of its chats still work; stop them first"));
        }
        let before = self.layouts.get(&folder);
        let mut blocks = before.layout.blocks();
        for one in self.blocks_of(&path) {
            let (kind, id) = (text_of(&one, "kind"), text_of(&one, "id"));
            match kind {
                "terminal" => drop(self.shells.put_away(id)),
                "view" => self.command(0, json!({"type": "view_close", "view": id}), false),
                _ => continue,
            }
            let place = kinds::place(kind, id);
            if !blocks.contains(&place) {
                blocks.push(place);
            }
        }
        blocks.retain(|block| block != "chat:0");
        let chats: Vec<_> =
            chats.into_iter().map(|(sid, _)| sid).filter(|sid| !self.marks.archived.contains(sid)).collect();
        self.marks.archived.extend(chats.iter().cloned());
        self.save_marks();
        let mut now = Layout::default();
        now.place("chat:0", &Spot::Edge(Side::Left));
        let kept = self.layouts.set(&folder, before.rev, now.clone());
        self.board.placed(&before.layout, &kept.layout);
        self.broadcast(&layouts::Layouts::frame(&folder, &kept));
        let count = chats.len();
        let name = path.file_name().map_or_else(|| folder.clone(), |name| name.to_string_lossy().into_owned());
        self.undo.note(
            &folder,
            Gone { at: Instant::now(), before: before.layout, after: now, blocks, name: name.clone(), chats },
        );
        self.terminals_changed();
        self.schedule_scan();
        let hub = self.hub.clone();
        hub.after(crate::shells::undo_time() + std::time::Duration::from_millis(50), super::Msg::ClosedOver);
        Ok(json!({"type": "project_closed", "folder": folder, "name": name, "chats": count}))
    }
}
