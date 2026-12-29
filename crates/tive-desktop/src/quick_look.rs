//! Paths from anywhere: put one into the message or the terminal that is typed
//! in, and a quick look at a file that floats over everything and goes again.

use gpui::{Context, Window};
use tive_core::layout::{Layout, Rect, Spot};

use crate::blocks::Block;
use crate::palette::Kind;
use crate::panel::Tool;
use crate::prefs::Prefs;
use crate::workspace::Workspace;

const RECENT: usize = 20;

#[derive(Default)]
pub struct Paths {
    /// The terminal that gets the chosen path; the message box without.
    terminal: Option<String>,
    /// How it all was before a quick look.
    before: Option<Layout>,
}

impl Workspace {
    pub fn insert_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.paths.terminal = self.terminal_in_use(window, cx);
        self.found_files.clear();
        self.show_palette(Kind::Paths, window, cx);
    }

    /// The paths that were last put somewhere, newest first, of this project.
    pub fn recent_paths(&self, cx: &gpui::App) -> Vec<String> {
        let folder = self.transcript.read(cx).replica.meta.cwd.clone().unwrap_or_default();
        cx.global::<Prefs>().recent_paths.get(&folder).cloned().unwrap_or_default()
    }

    pub fn path_chosen(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.transcript.read(cx).replica.meta.cwd.clone().unwrap_or_default();
        let used = path.clone();
        Prefs::change(cx, |prefs| {
            let recent = prefs.recent_paths.entry(folder.clone()).or_default();
            recent.retain(|other| *other != used);
            recent.insert(0, used);
            recent.truncate(RECENT);
        });
        match self.paths.terminal.take() {
            Some(terminal) => {
                // A shell may be elsewhere by now, so it gets all of it.
                let whole = std::path::Path::new(&folder).join(&path);
                self.type_path(&terminal, whole, cx);
                self.return_to(terminal);
            }
            None => self.compose(&format!("@{path} "), window, cx),
        }
    }

    /// Shows a file over all else, and puts everything back the next time.
    pub fn quick_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.end_quick_look(window, cx) {
            return;
        }
        let chosen = self.path_at_cursor();
        self.close_palette(window, cx);
        let path = chosen.or_else(|| self.selected_path(window, cx));
        let files = Block::Tool(Tool::Files).id();
        if path.is_none() && (self.files.is_none() || self.blocks.layout.tab().has(&files)) {
            return self.show_toast("Select a path in a terminal, or choose a file with “Insert a path”".into(), cx);
        }
        let before = self.blocks.layout.clone();
        if let Some(path) = path {
            self.open_plain(&path, window, cx);
        } else {
            self.show_tool(Tool::Files, window, cx);
        }
        self.blocks.layout.place(&files, &Spot::Float(Rect::new(0.16, 0.08, 0.68, 0.8)));
        self.paths.before = Some(before);
        self.keep_layout(cx);
        cx.notify();
    }

    /// Whether there was one.
    pub fn end_quick_look(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(before) = self.paths.before.take() else { return false };
        let files = Block::Tool(Tool::Files).id();
        // It was put elsewhere by hand meanwhile, and so is to stay.
        if self.blocks.layout.layer_of(&files).is_none() {
            return false;
        }
        self.blocks.layout = before;
        self.keep_layout(cx);
        self.tools_shown(window, cx);
        self.focus_main(window, cx);
        cx.notify();
        true
    }
}
