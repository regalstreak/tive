//! The files of the project: a tree, and one file to read, quote or change.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    AnimationExt as _, AnyElement, ClickEvent, Context, ElementId, Entity, FontWeight, HighlightStyle, Image,
    ImageFormat, ObjectFit, RenderImage, ScrollHandle, SharedString, StyledText, Subscription, UniformListScrollHandle,
    Window, div, img, prelude::*, px, uniform_list,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tive_core::highlight::{self, Token};
use tive_core::kind;

use crate::glass::{Glass, Material as _};
use crate::input::{InputEvent, TextInput};
use crate::lang::tr;
use crate::motion::{self, FADE, SHIFT};
use crate::panel::{EDGE, Tool};
use crate::panes::{Editor, Viewer};
use crate::parts::{DraggedFile, Elsewhere};
use crate::prefs::Prefs;
use crate::theme::{MONO, Theme};
use crate::transcript::{Transcript, decode_picture, picture_of};
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::workspace::Workspace;

/// From here on, the tree stays beside the file.
const WIDE: f32 = 720.;
const TREE: f32 = 240.;
const ROW: f32 = 26.;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Entry {
    name: String,
    is_dir: bool,
    ignored: bool,
}

#[derive(Clone)]
struct Row {
    path: String,
    name: String,
    depth: usize,
    is_dir: bool,
    open: bool,
    ignored: bool,
}

/// A line and its colors.
type Colored = (SharedString, Vec<(Range<usize>, Token)>);

enum Content {
    Loading,
    Text(Rc<Vec<Colored>>),
    Picture(Option<Arc<RenderImage>>),
    /// Why there is nothing to see.
    Nothing(String),
    /// Films, sounds and PDFs, in a view of the system if it has one for them. Elsewhere, what
    /// it looks like, and a way to open it.
    Media(Option<Rc<Viewer>>, Option<Arc<RenderImage>>),
    /// Not text: how many bytes.
    Other(u64),
}

struct Shown {
    path: String,
    /// As the bridge gave it when it was read, for saving.
    modified: u64,
    text: String,
    content: Content,
    /// The same as a page or a picture, for files that are written to become one.
    page: Option<Page>,
    /// Looks at the source of that instead.
    as_source: bool,
    /// First and last chosen line, in the order they were clicked.
    selected: Option<(usize, usize)>,
    /// Its text is in the editor.
    editing: bool,
    /// Someone else changed it since it is being written here.
    is_behind: bool,
    /// The line that it was opened for, until it is there.
    wants_line: Option<usize>,
    scroll: UniformListScrollHandle,
}

impl Shown {
    fn new(path: &str) -> Self {
        Self {
            path: path.to_owned(),
            modified: 0,
            text: String::new(),
            content: Content::Loading,
            page: None,
            as_source: false,
            selected: None,
            editing: false,
            is_behind: false,
            wants_line: None,
            scroll: UniformListScrollHandle::new(),
        }
    }
}

enum Page {
    Text(Entity<Transcript>),
    Drawing(Arc<Image>),
}

pub struct Files {
    folder: Option<String>,
    entries: HashMap<String, Vec<Entry>>,
    open: HashSet<String>,
    rows: Rc<Vec<Row>>,
    /// Rows that just came, and those that just went with where they were.
    entered: HashMap<String, Instant>,
    left: Vec<(Row, f32, Instant)>,
    scroll: ScrollHandle,
    search: Entity<TextInput>,
    /// What was searched, and what fits.
    found: (String, Vec<String>),
    shown: Option<Shown>,
    editor: Option<Rc<Editor>>,
    /// Leaving the editor was asked for once, with something not saved.
    discarding: bool,
    _typed: Subscription,
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.into() } else { format!("{folder}/{name}") }
}

/// What is looked at: a file, or one in an archive.
fn path_of<'a>(path: &'a str, entry: Option<(&str, &'a str)>) -> &'a str {
    entry.map_or(path, |(_, entry)| entry)
}

/// Where a download goes: the usual folder, without replacing anything.
pub fn place_for(name: &str) -> std::path::PathBuf {
    let folder = std::env::home_dir().unwrap_or_default().join("Downloads");
    let name = Path::new(name).file_name().map_or("download".into(), |name| name.to_string_lossy());
    let (stem, end) = name.split_once('.').filter(|(stem, _)| !stem.is_empty()).unwrap_or((&name, ""));
    let end = if end.is_empty() { String::new() } else { format!(".{end}") };
    let names = std::iter::once(name.to_string()).chain((2..).map(|n| format!("{stem} {n}{end}")));
    names.map(|name| folder.join(name)).find(|path| !path.exists()).unwrap_or(folder)
}

/// "3.4 MB", or in smaller units.
pub fn weight(bytes: u64) -> String {
    match bytes as f64 {
        size if size >= 1e9 => format!("{:.1} GB", size / 1e9),
        size if size >= 1e6 => format!("{:.1} MB", size / 1e6),
        size if size >= 1e3 => format!("{:.0} KB", size / 1e3),
        size => format!("{size} bytes"),
    }
}

impl Files {
    /// The file that is looked at, whole.
    pub fn shown_path(&self) -> Option<String> {
        let path = &self.shown.as_ref()?.path;
        let is_whole = path.starts_with(['/', '~']) || path.get(1..2) == Some(":");
        Some(match &self.folder {
            Some(folder) if !is_whole => join(folder, path),
            _ => path.clone(),
        })
    }

    fn rebuild(&mut self) {
        fn add(files: &Files, folder: &str, depth: usize, rows: &mut Vec<Row>) {
            for entry in files.entries.get(folder).into_iter().flatten() {
                let path = join(folder, &entry.name);
                let open = files.open.contains(&path);
                rows.push(Row {
                    name: entry.name.clone(),
                    depth,
                    is_dir: entry.is_dir,
                    open,
                    ignored: entry.ignored,
                    path: path.clone(),
                });
                if open {
                    add(files, &path, depth + 1, rows);
                }
            }
        }
        let mut rows = Vec::new();
        if self.found.0.is_empty() {
            add(self, "", 0, &mut rows);
        } else {
            rows.extend(self.found.1.iter().map(|path| Row {
                path: path.clone(),
                name: path.clone(),
                depth: 0,
                is_dir: false,
                open: false,
                ignored: false,
            }));
        }
        self.rows = Rc::new(rows);
    }

    /// After a folder was opened or closed: what changed is seen to do so.
    fn unfold(&mut self) {
        let before = self.rows.clone();
        self.rebuild();
        self.entered.retain(|_, at| at.elapsed() < FADE);
        self.left.retain(|(.., at)| at.elapsed() < FADE);
        let paths = |rows: &[Row]| rows.iter().map(|row| row.path.clone()).collect::<HashSet<_>>();
        let (old, new) = (paths(&before), paths(&self.rows));
        self.entered.extend(new.difference(&old).map(|path| (path.clone(), Instant::now())));
        let gone = before.iter().enumerate().filter(|(_, row)| !new.contains(&row.path));
        self.left.extend(gone.map(|(ix, row)| (row.clone(), ix as f32 * ROW, Instant::now())));
        self.left.retain(|(row, ..)| !new.contains(&row.path));
    }

    pub fn is_typing(&self, window: &Window, cx: &gpui::App) -> bool {
        gpui::Focusable::focus_handle(self.search.read(cx), cx).is_focused(window)
            || self.editor().is_some_and(Editor::has_keyboard)
    }

    pub fn show_editor(&self, visible: bool) {
        if let Some(editor) = &self.editor {
            editor.set_visible(visible && self.shown.as_ref().is_some_and(|shown| shown.editing));
        }
        if let Some(viewer) = self.viewer() {
            viewer.set_visible(visible);
        }
    }

    /// What plays a film or shows a PDF.
    pub fn viewer(&self) -> Option<&Viewer> {
        match &self.shown.as_ref()?.content {
            Content::Media(viewer, _) => viewer.as_deref(),
            _ => None,
        }
    }

    pub fn editor(&self) -> Option<&Editor> {
        self.editor.as_deref().filter(|_| self.shown.as_ref().is_some_and(|shown| shown.editing))
    }
}

impl Workspace {
    pub fn show_files_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.files.is_none() {
            let search = cx.new(|cx| TextInput::new("Find a file", "", cx));
            let typed = cx.subscribe_in(&search, window, |this, search, event, window, cx| match event {
                InputEvent::Changed => {
                    let query = search.read(cx).text().trim().to_owned();
                    let Some(files) = &mut this.files else { return };
                    if query.is_empty() {
                        files.found = Default::default();
                        files.rebuild();
                        cx.notify();
                    } else {
                        this.command("files", json!({"query": query}), cx);
                    }
                }
                InputEvent::Submit => {
                    let first = this.files.as_ref().and_then(|files| files.found.1.first().cloned());
                    if let Some(path) = first {
                        this.read_file(&path, cx);
                    }
                }
                InputEvent::Cancel => this.focus_main(window, cx),
                _ => {}
            });
            self.files = Some(Files {
                folder: None,
                entries: HashMap::new(),
                open: HashSet::new(),
                rows: Rc::default(),
                entered: HashMap::new(),
                left: Vec::new(),
                scroll: ScrollHandle::new(),
                search,
                found: Default::default(),
                shown: None,
                editor: None,
                discarding: false,
                _typed: typed,
            });
        }
        // It says which files are not committed.
        if self.changes.is_none() {
            self.show_changes(window, cx);
        }
        self.refresh_files(cx);
    }

    /// Asks again for all that is on show, as agents change files all the time.
    pub fn refresh_files(&mut self, cx: &mut Context<Self>) {
        let replica = &self.transcript.read(cx).replica;
        let folder = replica.meta.cwd.clone().filter(|_| replica.open.is_some());
        let Some(files) = self.files.as_mut().filter(|_| folder.is_some()) else { return };
        if files.folder != folder {
            files.folder = folder;
            files.entries.clear();
            files.open.clear();
            files.found = Default::default();
            files.shown = None;
            files.rebuild();
        }
        let mut asks: Vec<_> = files.open.iter().map(|path| ("list_files", path.clone())).collect();
        asks.push(("list_files", String::new()));
        asks.extend(files.shown.iter().map(|shown| ("read_file", shown.path.clone())));
        for (kind, path) in asks {
            self.command(kind, json!({"path": path, "byAddress": true}), cx);
        }
    }

    pub fn files_found(&mut self, query: &str, found: &[String], cx: &mut Context<Self>) {
        if let Some(files) = &mut self.files
            && files.search.read(cx).text().trim() == query
            && !query.is_empty()
        {
            files.found = (query.to_owned(), found.to_vec());
            files.rebuild();
            cx.notify();
        }
    }

    pub fn file_answered(&mut self, frame: &Value, window: &mut Window, cx: &mut Context<Self>) {
        if self.held_file_answered(frame, cx) {
            return;
        }
        self.tool_file_answered(frame, window, cx);
    }

    /// Only for the files as a tool, not for blocks of single ones.
    pub fn tool_file_answered(&mut self, frame: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(files) = &mut self.files else { return };
        let path = frame["path"].as_str().unwrap_or_default();
        let problem = frame["problem"].as_str();
        if frame["type"] == "folder" {
            match problem {
                Some(_) => {
                    files.entries.remove(path);
                    files.open.remove(path);
                }
                None => {
                    let entries = Vec::<Entry>::deserialize(&frame["entries"]).unwrap_or_default();
                    // What was asked for again is only drawn again if it changed.
                    let is_first = files.entries.insert(path.to_owned(), entries).is_none();
                    if is_first && !path.is_empty() {
                        files.unfold();
                        return cx.notify();
                    }
                }
            }
            files.rebuild();
            return cx.notify();
        }
        let Some(shown) = files.shown.as_mut().filter(|shown| shown.path == path) else { return };
        let modified = frame["modified"].as_u64().unwrap_or(0);
        if frame["type"] == "file_saved" {
            match problem {
                Some(why) => {
                    shown.is_behind = frame["changed"] == true;
                    self.show_toast(format!("Not saved: {why}"), cx)
                }
                None => {
                    (shown.modified, shown.is_behind) = (modified, false);
                    self.show_toast("Saved".into(), cx);
                }
            }
            return cx.notify();
        }
        // It is being written; what is on disk is only told of.
        if shown.editing {
            let is_behind = problem.is_none() && modified != shown.modified;
            if std::mem::replace(&mut shown.is_behind, is_behind) != is_behind {
                cx.notify();
            }
            return;
        }
        if shown.modified == modified && problem.is_none() {
            return;
        }
        shown.modified = modified;
        shown.selected = None;
        shown.text.clear();
        let kind = frame["kind"].as_str().unwrap_or_default();
        let is_media = ["video/", "audio/", "application/pdf"].iter().any(|start| kind.starts_with(start));
        let is_picture = kind.starts_with("image/") && kind != "image/svg+xml";
        if let Some(at) = frame["at"].as_str().filter(|_| problem.is_none() && (is_media || is_picture)) {
            let at = at.to_owned();
            return self.load_media(&at, None, is_picture, window, cx);
        }
        let page = shown.page.take();
        shown.content = match () {
            () if problem.is_some() => Content::Nothing(format!("Cannot show it: {}", problem.unwrap_or_default())),
            () if frame["text"].is_string() => {
                shown.text = frame["text"].as_str().unwrap_or_default().to_owned();
                let lines = highlight::lines(&shown.text, &kind::language(path));
                shown.page = match page {
                    Some(Page::Text(page)) if kind::is_page(path) => {
                        page.update(cx, |page, cx| page.set_page(shown.text.clone(), cx));
                        Some(Page::Text(page))
                    }
                    _ if kind::is_page(path) => Some(Page::Text(cx.new(|cx| Transcript::page(shown.text.clone(), cx)))),
                    _ if kind::language(path) == "svg" => Some(Page::Drawing(Arc::new(Image::from_bytes(
                        ImageFormat::Svg,
                        shown.text.clone().into_bytes(),
                    )))),
                    _ => None,
                };
                if let Some(line) = shown.wants_line.take().filter(|line| *line < lines.len()) {
                    (shown.as_source, shown.selected) = (true, Some((line, line)));
                    shown.scroll.scroll_to_item(line, gpui::ScrollStrategy::Center);
                }
                Content::Text(Rc::new(lines.into_iter().map(|(line, colors)| (line.into(), colors)).collect()))
            }
            () if frame["data"].is_string() => {
                Content::Picture(frame["data"].as_str().and_then(|data| decode_picture(data, (1200., 900.))))
            }
            () => Content::Other(frame["size"].as_u64().unwrap_or(0)),
        };
        cx.notify();
    }

    /// Opens a file in the panel, from wherever it was clicked.
    pub fn show_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_file_at(path, None, window, cx);
    }

    /// At a line, counted from 1.
    pub fn show_file_at(&mut self, path: &str, line: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.show_tool(Tool::Files, window, cx);
        // Those of the project are called as they are in the tree.
        let folder = self.files.as_ref().and_then(|files| files.folder.clone()).unwrap_or_default();
        let inside = path.strip_prefix(&folder).filter(|_| !folder.is_empty());
        let inside = inside.and_then(|path| path.strip_prefix(['/', '\\'])).unwrap_or(path).to_owned();
        self.read_file(&inside, cx);
        if let Some(shown) = self.files.as_mut().and_then(|files| files.shown.as_mut()) {
            shown.wants_line = line.and_then(|line| line.checked_sub(1)).filter(|_| shown.path == inside);
        }
    }

    /// For agents that ask what is looked at.
    fn tell_selected(&mut self, cx: &mut Context<Self>) {
        let shown = self.files.as_ref().and_then(|files| files.shown.as_ref());
        let lines = shown.and_then(|shown| shown.selected).map(|(a, b)| [a.min(b) + 1, a.max(b) + 1]);
        self.command("looking_at", json!({"path": shown.map(|shown| &shown.path), "lines": lines}), cx);
    }

    fn read_file(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(files) = &mut self.files else { return };
        if files.editor().is_some_and(|editor| files.shown.as_ref().is_some_and(|s| editor.text() != s.text)) {
            return self.show_toast("Save or cancel what you are writing first".into(), cx);
        }
        files.shown = Some(Shown::new(path));
        self.tell_selected(cx);
        self.ask_for_file(path, cx);
        cx.notify();
    }

    fn ask_for_file(&mut self, path: &str, cx: &mut Context<Self>) {
        // What has an address need not come through here.
        let by_address = self.gate().is_some();
        self.command("read_file", json!({"path": path, "byAddress": by_address}), cx);
    }

    /// Something that a plugin shows only small, or that is in an archive.
    pub fn look_at_file(
        &mut self,
        path: &str,
        entry: Option<&str>,
        is_picture: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_tool(Tool::Files, window, cx);
        let Some(files) = &mut self.files else { return };
        if files.editor().is_some() {
            return self.show_toast("Save or cancel what you are writing first".into(), cx);
        }
        files.shown = Some(Shown::new(entry.unwrap_or(path)));
        self.load_media(path, entry, is_picture, window, cx);
        cx.notify();
    }

    /// A copy of a file of the bridge's computer, in Downloads of this one.
    pub fn save_copy(&mut self, path: &str, cx: &mut Context<Self>) {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned();
        let Some(gate) = self.gate() else { return self.show_toast("Your computer cannot be reached".into(), cx) };
        let address = gate.address(path, &[]);
        let to = place_for(&name);
        let saving = cx.background_executor().spawn(async move {
            // The way there stays open until that is done.
            let _gate = gate;
            tive_core::gate::fetch_to(&address, &to, u64::MAX).map_err(|error| error.to_string())
        });
        cx.spawn(async move |this, cx| {
            let said = match saving.await {
                Ok(()) => "Saved to Downloads".to_owned(),
                Err(why) => format!("Could not save {name}: {why}"),
            };
            this.update(cx, |this, cx| this.show_toast(said, cx)).ok();
        })
        .detach();
    }

    /// Fills what is shown from the address of a file.
    fn load_media(
        &mut self,
        path: &str,
        entry: Option<&str>,
        is_picture: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((gate, shown)) = self.gate().zip(self.files.as_mut().and_then(|files| files.shown.as_mut())) else {
            return;
        };
        let entry = entry.map(|entry| ("entry", entry));
        let address = gate.address(path, &entry.into_iter().collect::<Vec<_>>());
        let of = shown.path.clone();
        let is_pdf = path_of(path, entry).to_lowercase().ends_with(".pdf");
        if !is_picture
            && !is_pdf
            && let Some(viewer) = Viewer::play(&address, window)
        {
            shown.content = Content::Media(Some(Rc::new(viewer)), None);
            return cx.notify();
        }
        let small = gate.address(path, &[("thumb", "2400")].into_iter().chain(entry).collect::<Vec<_>>());
        let loading = cx.background_executor().spawn(async move {
            // The way there stays open until that is done.
            let _gate = gate;
            if cfg!(mac) && is_pdf {
                return (tive_core::gate::fetch(&address).ok(), None);
            }
            (None, tive_core::gate::fetch(&small).ok().and_then(|picture| picture_of(&picture, (1200., 900.))))
        });
        cx.spawn_in(window, async move |this, cx| {
            let (pdf, picture) = loading.await;
            this.update_in(cx, |this, window, cx| {
                let shown = this.files.as_mut().and_then(|files| files.shown.as_mut());
                let Some(shown) = shown.filter(|shown| shown.path == of) else { return };
                let viewer = pdf.and_then(|pdf| Viewer::read(&pdf, window)).map(Rc::new);
                shown.content = if is_picture { Content::Picture(picture) } else { Content::Media(viewer, picture) };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn open_row(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(files) = &mut self.files else { return };
        let Some(row) = files.rows.iter().find(|row| row.path == path) else { return };
        let path = row.path.clone();
        if !row.is_dir && self.transcript.read(cx).replica.opener(&path).is_some() {
            return self.command("open_file", json!({"path": path}), cx);
        }
        if !row.is_dir {
            return self.read_file(&path, cx);
        }
        if files.open.remove(&path) {
            files.unfold();
            return cx.notify();
        }
        files.open.insert(path.clone());
        files.unfold();
        cx.notify();
        self.command("list_files", json!({"path": path}), cx);
    }

    fn choose_line(&mut self, line: usize, extends: bool, cx: &mut Context<Self>) {
        if let Some(shown) = self.files.as_mut().and_then(|files| files.shown.as_mut()) {
            shown.selected = match shown.selected {
                Some((first, _)) if extends => Some((first, line)),
                Some((first, last)) if first == line && last == line => None,
                _ => Some((line, line)),
            };
            cx.notify();
        }
        self.tell_selected(cx);
    }

    /// Puts the chosen lines, or else the name of the file, into the message.
    fn quote_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.files.as_ref().and_then(|files| files.shown.as_ref()) else { return };
        let path = shown.path.clone();
        let Some((a, b)) = shown.selected else {
            if let Some(composer) = &self.composer {
                composer.insert(&format!("@{path} "));
            }
            return self.focus_main(window, cx);
        };
        let (first, last) = (a.min(b), a.max(b));
        let text: Vec<_> = shown.text.lines().skip(first).take(last - first + 1).collect();
        let text = text.join("\n");
        let place =
            if first == last { format!("line {}", first + 1) } else { format!("lines {}–{}", first + 1, last + 1) };
        self.quote(&format!("From `{path}`, {place}:"), &kind::language(&path), &text, window, cx);
    }

    /// Adds something to the message as a block of code.
    pub fn quote(&mut self, intro: &str, language: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(composer) = &self.composer else { return };
        // More marks than any in the text, or it would end early.
        let mut fence = String::from("```");
        while text.contains(&fence) {
            fence.push('`');
        }
        let before = if composer.text().trim().is_empty() { "" } else { "\n\n" };
        composer.insert(&format!("{before}{intro}\n{fence}{language}\n{}\n{fence}\n", text.trim_end()));
        self.blocks.layout.unzoom();
        self.focus_main(window, cx);
        cx.notify();
    }

    fn edit_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(files) = &mut self.files else { return };
        if files.editor.is_none() {
            files.editor = Editor::new(window).map(Rc::new);
        }
        if let Some((shown, editor)) = files.shown.as_mut().zip(files.editor.as_ref()) {
            shown.editing = true;
            editor.set_text(&shown.text);
            let editor = editor.clone();
            // Ours takes it as it is drawn; that of the system has to be placed and visible first.
            if cfg!(mac) {
                window.on_next_frame(move |_, _| editor.focus());
            } else {
                editor.focus();
            }
        }
        cx.notify();
    }

    /// The search of the editor, if a file is being written. False if not.
    pub fn find_in_file(&self, replaces: bool) -> bool {
        let editor = self.files.as_ref().and_then(Files::editor).filter(|editor| editor.has_keyboard() || replaces);
        editor.is_some_and(|editor| editor.find(replaces))
    }

    /// Of a palette or a selection: as it is, whoever else could show it.
    pub fn open_plain(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_file(path, window, cx);
    }

    /// Leaves the editor. What was not saved is gone, as the button says.
    fn stop_editing_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(files) = self.files.as_mut() else { return };
        let is_changed = files
            .editor
            .as_ref()
            .zip(files.shown.as_ref())
            .is_some_and(|(editor, shown)| shown.editing && editor.text() != shown.text);
        // What was typed and not saved is only thrown away when asked twice.
        if is_changed && !std::mem::replace(&mut files.discarding, true) {
            return self.show_toast("Click Close again to discard the changes".into(), cx);
        }
        files.discarding = false;
        let Some(shown) = files.shown.as_mut() else { return };
        shown.editing = false;
        shown.modified = 0;
        let path = shown.path.clone();
        self.ask_for_file(&path, cx);
        self.focus_main(window, cx);
        cx.notify();
    }

    pub fn save_file(&mut self, cx: &mut Context<Self>) {
        self.save_file_over(false, cx);
    }

    /// With `anyway` also over what someone else wrote meanwhile.
    fn save_file_over(&mut self, anyway: bool, cx: &mut Context<Self>) {
        let Some(files) = &mut self.files else { return };
        let Some(text) = files.editor().map(Editor::text) else { return };
        if let Some(shown) = &mut files.shown {
            let command = json!({"path": shown.path, "text": text, "modified": shown.modified, "anyway": anyway});
            shown.text = text;
            self.command("write_file", command, cx);
        }
    }

    pub fn render_files(&mut self, width: f32, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let there = self.elsewhere();
        let Some(files) = &self.files else { return div().into_any_element() };
        // The editor is AppKit's, so it takes the size each frame.
        if let Some(editor) = files.editor.as_ref() {
            editor.set_text_size(cx.global::<Prefs>().editor_size() as f64);
        }
        let has_file = files.shown.is_some();
        let wide = width >= WIDE;
        let tree = (wide || !has_file).then(|| {
            let tree = self.render_tree(files, there, theme, cx);
            div()
                .h_full()
                .map(|d| {
                    if wide { d.w(px(TREE)).flex_none().border_r_1().border_color(theme.hairline) } else { d.w_full() }
                })
                .child(tree)
        });
        let file = files.shown.as_ref().map(|shown| self.render_file(files, shown, !wide, theme, cx));
        let nothing = (wide && !has_file).then(|| {
            div().flex_1().flex().items_center().justify_center().text_color(theme.faint).child(tr("Choose a file"))
        });
        div().size_full().flex().children(tree).children(file).children(nothing).into_any_element()
    }

    fn render_tree(
        &self,
        files: &Files,
        there: Elsewhere,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let chosen = files.shown.as_ref().map(|shown| shown.path.clone());
        let searching = !files.found.0.is_empty();
        let none = files.rows.is_empty() && searching;
        // Only what is in sight, and a little around it.
        let top = -f32::from(files.scroll.offset().y);
        let room = f32::from(files.scroll.bounds().size.height);
        let room = if room > 0. { room } else { 1600. };
        let project = files.folder.clone().unwrap_or_default();
        let marks = self.changes.as_ref().map(|changes| changes.marks(Path::new(&project))).unwrap_or_default();
        let mark = |row: &Row| {
            if !row.is_dir {
                return marks.get(&row.path).copied();
            }
            // Folded up, a folder speaks for what is in it.
            let within = |path: &&String| path.strip_prefix(&*row.path).is_some_and(|rest| rest.starts_with('/'));
            (!row.open && marks.keys().any(|path| within(&path))).then_some("within")
        };
        let in_sight = |y: f32| y + ROW > top - 200. && y < top + room + 200.;
        let mut shown = Vec::new();
        for (row, y, _) in files.left.iter().filter(|(_, y, at)| in_sight(*y) && at.elapsed() < FADE) {
            let id = ElementId::Name(format!("left {}", row.path).into());
            let row = div()
                .absolute()
                .left_0()
                .w_full()
                .top(px(*y))
                .child(self.render_entry(row, false, None, &there, &theme, cx));
            shown.push(row.with_animation(id, motion::fade(), |d, t| d.opacity(1. - t)).into_any_element());
        }
        for (ix, row) in files.rows.iter().enumerate().filter(|(ix, _)| in_sight(*ix as f32 * ROW)) {
            let y = ix as f32 * ROW;
            let entry = self.render_entry(row, Some(&row.path) == chosen.as_ref(), mark(row), &there, &theme, cx);
            // What was found is simply there, and moves with every letter.
            if searching {
                shown.push(div().absolute().left_0().w_full().top(px(y)).child(entry).into_any_element());
                continue;
            }
            let entry = match files.entered.get(&row.path).filter(|at| at.elapsed() < FADE) {
                Some(_) => {
                    let id = ElementId::Name(format!("new {}", row.path).into());
                    // Once the rows it takes the place of have moved on.
                    let appear = |d: gpui::Div, t: f32| d.opacity(((t - 0.6) / 0.4).max(0.)).top(px(-SHIFT * (1. - t)));
                    div().relative().child(entry).with_animation(id, motion::fade(), appear).into_any_element()
                }
                None => entry,
            };
            let place = div().absolute().left_0().w_full().child(entry);
            let id = ElementId::Name(format!("row {}", row.path).into());
            shown.push(place.with_spring(id, motion::spring().to(px(y)), |d, y| d.top(y)).into_any_element());
        }
        let list = div()
            .id("files")
            .overflow_y_scroll()
            .track_scroll(&files.scroll)
            .child(div().relative().w_full().h(px(files.rows.len() as f32 * ROW)).children(shown));
        let search =
            div().flex_none().px(px(EDGE)).pt(px(4.)).pb(px(6.)).child(ui::field(&files.search, &theme).py(px(3.)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_size(ui::words(12.5))
            .child(search)
            .when(none, |d| d.child(div().p_4().text_color(theme.faint).child(tr("No file fits"))))
            .child(list.flex_1().min_h_0().pb_2())
    }

    fn render_entry(
        &self,
        row: &Row,
        is_chosen: bool,
        mark: Option<&str>,
        there: &Elsewhere,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = *theme;
        let (color, says) = match mark {
            _ if row.ignored => (theme.faint, ""),
            Some("added") => (theme.added, "new"),
            Some("conflict") => (theme.removed, "conflict"),
            Some("within") => (theme.soft, "with changes"),
            Some(_) => (theme.tint("yellow"), "changed"),
            None => (theme.soft, ""),
        };
        let dot = (mark == Some("within"))
            .then(|| div().flex_none().ml_auto().size(px(5.)).rounded_full().bg(theme.tint("yellow")));
        let turn = ElementId::Name(format!("turn {}", row.path).into());
        let arrow =
            div().flex_none().w(px(12.)).when(row.is_dir, |d| d.child(ui::turning_arrow(turn, row.open, &theme)));
        let icon = match (row.is_dir, row.open) {
            (true, true) => ui::icon("folder-open", &theme),
            (true, false) => ui::icon("folder", &theme),
            _ => ui::file_icon(&row.path, &theme),
        };
        // Found files say where they are, after their name.
        let (folder, name) = row.name.rsplit_once('/').unwrap_or(("", &row.name));
        let path = row.path.clone();
        let project = self.files.as_ref().and_then(|files| files.folder.clone()).unwrap_or_default();
        let whole = Path::new(&project).join(&row.path);
        div()
            .h(px(ROW))
            .px(px(EDGE))
            .child(
                div()
                    .id(ElementId::Name(format!("file {}", row.path).into()))
                    .reachable(&theme)
                    .aria_label(
                        format!("{}{name} {says}", if row.is_dir { "Folder " } else { "" }).trim_end().to_owned(),
                    )
                    .h_full()
                    .pl(px(EDGE + 14. * row.depth as f32))
                    .pr_2()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .text_color(if is_chosen && mark.is_none() { theme.text } else { color })
                    .when(is_chosen, |d| d.glass(Glass::Row, 8., &theme))
                    .hover(move |s| s.bg(theme.hover))
                    .child(arrow)
                    .child(icon.size(px(14.)).when(row.ignored, |d| d.opacity(0.5)))
                    .child(div().flex_none().max_w_full().truncate().child(name.to_owned()))
                    .when(!folder.is_empty(), |d| {
                        d.child(div().min_w_0().truncate().text_color(theme.faint).child(folder.to_owned()))
                    })
                    .children(dot)
                    .on_drag(DraggedFile::of(whole, there.clone()), |file, _, _, cx| cx.new(|_| file.taken()))
                    .external_drag_payload(|file: &DraggedFile, _, _| file.payload())
                    .on_click(cx.listener(move |this, _, _, cx| this.open_row(&path, cx))),
            )
            .into_any_element()
    }

    /// Between a page and what it is written as.
    fn turn_page(&mut self, cx: &mut Context<Self>) {
        if let Some(shown) = self.files.as_mut().and_then(|files| files.shown.as_mut()) {
            shown.as_source = !shown.as_source;
            shown.selected = None;
            cx.notify();
        }
    }

    fn render_file(
        &self,
        files: &Files,
        shown: &Shown,
        has_back: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (folder, name) = shown.path.rsplit_once('/').unwrap_or(("", &shown.path));
        let editing = shown.editing;
        let small = |id: &'static str, label: &'static str| {
            ui::button(id, label, &theme).h(ui::row(24.)).text_size(ui::words(12.))
        };
        let opened = shown.path.clone();
        let head = div()
            .flex_none()
            .h(ui::row(32.))
            .pl(px(if has_back { 5. } else { 12. }))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(ui::words(12.5))
            .when(has_back && !editing, |d| {
                d.child(ui::icon_button("all-files", "back", &theme).size(px(24.)).on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Some(files) = &mut this.files {
                            files.shown = None;
                        }
                        this.tell_selected(cx);
                        cx.notify();
                    },
                )))
            })
            .child(ui::file_icon(&shown.path, &theme))
            .child(div().flex_none().max_w(px(260.)).truncate().font_weight(FontWeight::MEDIUM).child(name.to_owned()))
            .child(div().flex_1().min_w_0().truncate().text_color(theme.faint).child(folder.to_owned()))
            .when(!editing, |d| {
                let label = if shown.selected.is_some() { "Add lines to message" } else { "Add to message" };
                let is_text = matches!(shown.content, Content::Text(_));
                let is_site = ["html", "htm"].contains(&shown.path.rsplit('.').next().unwrap_or_default());
                let site = shown.path.clone();
                d.when(is_site, |d| {
                    d.child(small("open-page", "Open as a page").on_click(cx.listener(move |this, _, _, cx| {
                        this.command("page_file", json!({"path": site}), cx);
                    })))
                })
                .when(shown.page.is_some(), |d| {
                    let label = if shown.as_source { "Preview" } else { "Source" };
                    d.child(small("turn-page", label).on_click(cx.listener(|this, _, _, cx| this.turn_page(cx))))
                })
                .child(
                    small("quote-file", label).on_click(cx.listener(|this, _, window, cx| this.quote_file(window, cx))),
                )
                .when(is_text, |d| {
                    d.child(
                        small("edit-file", "Edit")
                            .on_click(cx.listener(|this, _, window, cx| this.edit_file(window, cx))),
                    )
                })
                .when(!self.is_here(), |d| {
                    let project = files.folder.clone().unwrap_or_default();
                    let whole = Path::new(&project).join(&shown.path).to_string_lossy().into_owned();
                    d.child(
                        ui::icon_button("save-copy", "download", &theme)
                            .size(px(24.))
                            .hint("Save it to Downloads here")
                            .on_click(cx.listener(move |this, _, _, cx| this.save_copy(&whole, cx))),
                    )
                })
                .when(self.is_here(), |d| {
                    d.child(
                        ui::icon_button("open-file", "open", &theme)
                            .size(px(24.))
                            .hint("Open in your editor")
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.open_in_editor(&opened, None, window, cx)),
                            ),
                    )
                })
            })
            .when(editing && shown.is_behind, |d| {
                let says =
                    div().flex_none().text_size(ui::words(12.)).text_color(theme.accent).child(tr("Changed meanwhile"));
                d.child(says).child(
                    small("save-anyway", "Save over it")
                        .on_click(cx.listener(|this, _, _, cx| this.save_file_over(true, cx))),
                )
            })
            .when(editing, |d| {
                d.child(
                    small("cancel-file", "Close")
                        .on_click(cx.listener(|this, _, window, cx| this.stop_editing_file(window, cx))),
                )
                .child(
                    ui::primary("save-file", "Save", &theme)
                        .h(ui::row(24.))
                        .text_size(ui::words(12.))
                        .on_click(cx.listener(|this, _, _, cx| this.save_file(cx))),
                )
            });
        let note = |text: String| {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_center()
                .text_color(theme.faint)
                .child(text)
        };
        let body = match &shown.content {
            _ if editing => {
                #[cfg(mac)]
                let editor = files.editor.clone();
                #[cfg(mac)]
                let place = gpui::canvas(
                    move |bounds, window, _| editor.iter().for_each(|editor| editor.place(bounds, window)),
                    |_, (), _, _| {},
                );
                let room = div().flex_1().min_h_0();
                #[cfg(not(mac))]
                let room = room.children(files.editor.clone().map(crate::panes::EditorField));
                #[cfg(mac)]
                let room = room.child(place.size_full());
                room.into_any_element()
            }
            _ if !shown.as_source && shown.page.is_some() => match &shown.page {
                Some(Page::Text(page)) => div().flex_1().min_h_0().child(page.clone()).into_any_element(),
                Some(Page::Drawing(drawing)) => div()
                    .flex_1()
                    .min_h_0()
                    .p_4()
                    .child(img(drawing.clone()).size_full().object_fit(ObjectFit::Contain))
                    .into_any_element(),
                None => div().into_any_element(),
            },
            Content::Loading => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(ui::working("file-loading", &theme))
                .into_any_element(),
            Content::Other(size) => {
                let path = shown.path.clone();
                let reveal =
                    ui::button("reveal-file", if cfg!(mac) { "Show in Finder" } else { "Show in its folder" }, &theme);
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child(ui::file_icon(&shown.path, &theme).size(px(44.)))
                    .child(div().text_color(theme.muted).child(tr(format!("Cannot be shown here · {}", weight(*size)))))
                    .child({
                        let path = shown.path.clone();
                        ui::button("inside-file", "Look inside", &theme).on_click(cx.listener(move |this, _, _, cx| {
                            this.command("open_file", json!({"path": path, "with": "viewer"}), cx);
                        }))
                    })
                    .children(self.is_here().then(|| {
                        reveal.on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(folder) = this.files.as_ref().and_then(|files| files.folder.as_ref()) {
                                cx.reveal_path(&Path::new(folder).join(&path));
                            }
                        }))
                    }))
                    .into_any_element()
            }
            Content::Nothing(why) => note(why.clone()).into_any_element(),
            Content::Media(Some(viewer), _) => {
                let viewer = viewer.clone();
                let place = gpui::canvas(move |bounds, window, _| viewer.place(bounds, window), |_, (), _, _| {});
                div()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(theme.hairline)
                    .child(place.size_full())
                    .into_any_element()
            }
            Content::Media(None, picture) => {
                let path = shown.path.clone();
                let picture = picture
                    .clone()
                    .map(|picture| img(picture).max_h(px(420.)).max_w_full().object_fit(ObjectFit::ScaleDown));
                let open = self.is_here().then(|| {
                    ui::button("play-file", "Open", &theme).on_click(cx.listener(move |this, _, _, cx| {
                        let folder = this.files.as_ref().and_then(|files| files.folder.clone()).unwrap_or_default();
                        cx.open_with_system(&Path::new(&folder).join(&path));
                    }))
                });
                let body =
                    div().flex_1().min_h_0().p_4().flex().flex_col().items_center().justify_center().gap(px(14.));
                body.children(picture).children(open).into_any_element()
            }
            Content::Picture(None) => note("The picture is damaged".into()).into_any_element(),
            Content::Picture(Some(picture)) => div()
                .flex_1()
                .min_h_0()
                .p_4()
                .child(img(picture.clone()).size_full().object_fit(ObjectFit::ScaleDown))
                .into_any_element(),
            Content::Text(lines) => self.render_code(shown, lines.clone(), theme, cx).into_any_element(),
        };
        // Each file, and each side of a page, comes in anew.
        let id = format!("{} {} {}", shown.path, shown.as_source, matches!(shown.content, Content::Loading));
        let body = div().flex_1().min_h_0().flex().flex_col().child(body).with_animation(
            ElementId::Name(id.into()),
            motion::fade(),
            |d, t| d.opacity(t),
        );
        div().flex_1().min_w_0().h_full().flex().flex_col().child(head).child(body)
    }

    fn render_code(
        &self,
        shown: &Shown,
        lines: Rc<Vec<Colored>>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let selected = shown.selected.map(|(a, b)| a.min(b)..=a.max(b));
        let size = cx.global::<Prefs>().code_size();
        let line = (size * 1.565).round();
        let digits = lines.len().to_string().len().max(3) as f32;
        let longest = lines.iter().enumerate().max_by_key(|(_, (text, _))| text.len()).map(|(ix, _)| ix);
        uniform_list(
            "code",
            lines.len(),
            cx.processor(move |_, range: Range<usize>, _, cx| {
                let line = |ix: usize| {
                    let (text, colors) = &lines[ix];
                    let color = |token| HighlightStyle { color: Some(theme.token(token)), ..HighlightStyle::default() };
                    let colors: Vec<_> = colors.iter().map(|(range, token)| (range.clone(), color(*token))).collect();
                    let is_selected = selected.as_ref().is_some_and(|lines| lines.contains(&ix));
                    let text: SharedString = if text.is_empty() { " ".into() } else { text.clone() };
                    div()
                        .id(ix)
                        .h(px(line))
                        .min_w_full()
                        .flex()
                        .when(is_selected, |d| d.bg(theme.selection))
                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                            this.choose_line(ix, event.modifiers().shift, cx);
                        }))
                        .child(
                            div()
                                .flex_none()
                                .w(px(16. + 7.2 * digits))
                                .pr(px(10.))
                                .text_right()
                                .text_color(theme.faint)
                                .child((ix + 1).to_string()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .pr_4()
                                .whitespace_nowrap()
                                .child(StyledText::new(text).with_highlights(colors)),
                        )
                };
                range.map(line).collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0()
        .with_width_from_item(longest)
        .with_horizontal_sizing_behavior(gpui::ListHorizontalSizingBehavior::Unconstrained)
        .track_scroll(&shown.scroll)
        .font_family(MONO)
        .text_size(px(size))
        .line_height(px(line))
        .text_color(theme.soft)
    }
}
