//! The files of the project: a tree, and one file to read, quote or change.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, ClickEvent, Context, Entity, FontWeight, HighlightStyle, ObjectFit, RenderImage, SharedString,
    StyledText, Subscription, UniformListScrollHandle, Window, canvas, div, img, prelude::*, px, uniform_list,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tive_core::highlight::{self, Token};

use crate::input::{InputEvent, TextInput};
use crate::panel::Tool;
use crate::panes::Editor;
use crate::theme::{MONO, Theme};
use crate::transcript::decode_picture;
use crate::ui;
use crate::workspace::Workspace;

/// From here on, the tree stays beside the file.
const WIDE: f32 = 720.;
const TREE: f32 = 240.;
const ROW: f32 = 26.;
const LINE: f32 = 18.;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Entry {
    name: String,
    is_dir: bool,
    ignored: bool,
}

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
}

struct Shown {
    path: String,
    /// As the bridge gave it when it was read, for saving.
    modified: u64,
    text: String,
    content: Content,
    /// First and last chosen line, in the order they were clicked.
    selected: Option<(usize, usize)>,
    /// Its text is in the editor.
    editing: bool,
    scroll: UniformListScrollHandle,
}

pub struct Files {
    folder: Option<String>,
    entries: HashMap<String, Vec<Entry>>,
    open: HashSet<String>,
    rows: Rc<Vec<Row>>,
    search: Entity<TextInput>,
    /// What was searched, and what fits.
    found: (String, Vec<String>),
    shown: Option<Shown>,
    editor: Option<Rc<Editor>>,
    _typed: Subscription,
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.into() } else { format!("{folder}/{name}") }
}

fn language(path: &str) -> &str {
    Path::new(path).extension().and_then(|end| end.to_str()).unwrap_or_default()
}

impl Files {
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

    pub fn is_typing(&self, window: &Window, cx: &gpui::App) -> bool {
        gpui::Focusable::focus_handle(self.search.read(cx), cx).is_focused(window)
    }

    pub fn show_editor(&self, visible: bool) {
        if let Some(editor) = &self.editor {
            editor.set_visible(visible && self.shown.as_ref().is_some_and(|shown| shown.editing));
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
                search,
                found: Default::default(),
                shown: None,
                editor: None,
                _typed: typed,
            });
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
        asks.extend(files.shown.iter().filter(|s| !s.editing).map(|shown| ("read_file", shown.path.clone())));
        for (kind, path) in asks {
            self.command(kind, json!({"path": path}), cx);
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

    pub fn file_answered(&mut self, frame: &Value, cx: &mut Context<Self>) {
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
                    files.entries.insert(path.to_owned(), entries);
                }
            }
            files.rebuild();
            return cx.notify();
        }
        let Some(shown) = files.shown.as_mut().filter(|shown| shown.path == path) else { return };
        let modified = frame["modified"].as_u64().unwrap_or(0);
        if frame["type"] == "file_saved" {
            match problem {
                Some(why) => self.show_toast(format!("Not saved: {why}"), cx),
                None => {
                    shown.modified = modified;
                    self.show_toast("Saved".into(), cx);
                }
            }
            return cx.notify();
        }
        // It is being written; what is on disk matters again when saving.
        if shown.editing || (shown.modified == modified && problem.is_none()) {
            return;
        }
        shown.modified = modified;
        shown.selected = None;
        shown.text.clear();
        shown.content = match () {
            () if problem.is_some() => Content::Nothing(format!("Cannot show it: {}", problem.unwrap_or_default())),
            () if frame["text"].is_string() => {
                shown.text = frame["text"].as_str().unwrap_or_default().to_owned();
                let lines = highlight::lines(&shown.text, language(path));
                Content::Text(Rc::new(lines.into_iter().map(|(line, colors)| (line.into(), colors)).collect()))
            }
            () if frame["data"].is_string() => {
                Content::Picture(frame["data"].as_str().and_then(|data| decode_picture(data, (1200., 900.))))
            }
            () => Content::Nothing("Not text, or too large to show here".into()),
        };
        cx.notify();
    }

    /// Opens a file in the panel, from wherever it was clicked.
    pub fn show_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_tool(Tool::Files, window, cx);
        self.read_file(path, cx);
    }

    fn read_file(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(files) = &mut self.files else { return };
        if files.editor().is_some_and(|editor| files.shown.as_ref().is_some_and(|s| editor.text() != s.text)) {
            return self.show_toast("Save or cancel what you are writing first".into(), cx);
        }
        files.shown = Some(Shown {
            path: path.to_owned(),
            modified: 0,
            text: String::new(),
            content: Content::Loading,
            selected: None,
            editing: false,
            scroll: UniformListScrollHandle::new(),
        });
        self.command("read_file", json!({"path": path}), cx);
        cx.notify();
    }

    fn open_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(files) = &mut self.files else { return };
        let Some(row) = files.rows.get(ix) else { return };
        let path = row.path.clone();
        if !row.is_dir {
            return self.read_file(&path, cx);
        }
        if files.open.remove(&path) {
            files.rebuild();
            return cx.notify();
        }
        files.open.insert(path.clone());
        files.rebuild();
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
        self.quote(&format!("From `{path}`, {place}:"), language(&path), &text, window, cx);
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
        self.panel_full = false;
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
            // Once it is placed and visible.
            window.on_next_frame(move |_, _| editor.focus());
        }
        cx.notify();
    }

    /// Leaves the editor. What was not saved is gone, as the button says.
    fn stop_editing_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.files.as_mut().and_then(|files| files.shown.as_mut()) else { return };
        shown.editing = false;
        shown.modified = 0;
        let path = shown.path.clone();
        self.command("read_file", json!({"path": path}), cx);
        self.focus_main(window, cx);
        cx.notify();
    }

    pub fn save_file(&mut self, cx: &mut Context<Self>) {
        let Some(files) = &mut self.files else { return };
        let Some(text) = files.editor().map(Editor::text) else { return };
        if let Some(shown) = &mut files.shown {
            let command = json!({"path": shown.path, "text": text, "modified": shown.modified});
            shown.text = text;
            self.command("write_file", command, cx);
        }
    }

    pub fn render_files(&mut self, width: f32, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(files) = &self.files else { return div().into_any_element() };
        let has_file = files.shown.is_some();
        let wide = width >= WIDE;
        let tree = (wide || !has_file).then(|| {
            let tree = self.render_tree(files, theme, cx);
            div()
                .h_full()
                .map(|d| {
                    if wide { d.w(px(TREE)).flex_none().border_r_1().border_color(theme.hairline) } else { d.w_full() }
                })
                .child(tree)
        });
        let file = files.shown.as_ref().map(|shown| self.render_file(files, shown, !wide, theme, cx));
        let nothing = (wide && !has_file).then(|| {
            div().flex_1().flex().items_center().justify_center().text_color(theme.faint).child("Choose a file")
        });
        div().size_full().flex().children(tree).children(file).children(nothing).into_any_element()
    }

    fn render_tree(&self, files: &Files, theme: Theme, cx: &Context<Self>) -> impl IntoElement + use<> {
        let rows = files.rows.clone();
        let chosen = files.shown.as_ref().map(|shown| shown.path.clone());
        let none = rows.is_empty() && !files.found.0.is_empty();
        let list = uniform_list(
            "files",
            rows.len(),
            cx.processor(move |_, range: Range<usize>, _, cx| {
                let row = |ix: usize| {
                    let row = &rows[ix];
                    let is_chosen = Some(&row.path) == chosen.as_ref();
                    let color = if row.ignored { theme.faint } else { theme.soft };
                    let arrow = if row.open { "down" } else { "right" };
                    let arrow = div()
                        .flex_none()
                        .w(px(12.))
                        .when(row.is_dir, |d| d.child(ui::icon(arrow, &theme).size(px(11.)).text_color(theme.faint)));
                    let icon = if row.is_dir { "folder" } else { "file" };
                    div().h(px(ROW)).px(px(6.)).child(
                        div()
                            .id(ix)
                            .h_full()
                            .pl(px(6. + 14. * row.depth as f32))
                            .pr_2()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(7.))
                            .cursor_pointer()
                            .text_color(if is_chosen { theme.text } else { color })
                            .when(is_chosen, |d| d.bg(theme.active))
                            .hover(move |s| s.bg(theme.hover))
                            .child(arrow)
                            .child(ui::icon(icon, &theme).size(px(14.)).text_color(theme.faint))
                            .child(div().truncate().child(row.name.clone()))
                            .on_click(cx.listener(move |this, _, _, cx| this.open_row(ix, cx))),
                    )
                };
                range.map(row).collect::<Vec<_>>()
            }),
        );
        let search = div().flex_none().px(px(8.)).pb(px(6.)).child(ui::field(&files.search, &theme).py(px(3.)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(12.5))
            .child(search)
            .when(none, |d| d.child(div().p_4().text_color(theme.faint).child("No file fits")))
            .child(list.flex_1().min_h_0().pb_2())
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
        let small = |id: &'static str, label: &'static str| ui::button(id, label, &theme).h(px(24.)).text_size(px(12.));
        let opened = shown.path.clone();
        let head = div()
            .flex_none()
            .h(px(32.))
            .pl(px(if has_back { 5. } else { 12. }))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(12.5))
            .when(has_back && !editing, |d| {
                d.child(ui::icon_button("all-files", "back", &theme).size(px(24.)).on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Some(files) = &mut this.files {
                            files.shown = None;
                        }
                        cx.notify();
                    },
                )))
            })
            .child(div().flex_none().max_w(px(260.)).truncate().font_weight(FontWeight::MEDIUM).child(name.to_owned()))
            .child(div().flex_1().min_w_0().truncate().text_color(theme.faint).child(folder.to_owned()))
            .when(!editing, |d| {
                let label = if shown.selected.is_some() { "Add lines to message" } else { "Add to message" };
                let is_text = matches!(shown.content, Content::Text(_));
                d.child(
                    small("quote-file", label).on_click(cx.listener(|this, _, window, cx| this.quote_file(window, cx))),
                )
                .when(is_text, |d| {
                    d.child(
                        small("edit-file", "Edit")
                            .on_click(cx.listener(|this, _, window, cx| this.edit_file(window, cx))),
                    )
                })
                .child(
                    ui::icon_button("open-file", "open", &theme)
                        .size(px(24.))
                        .tooltip(ui::tip_of("Open in your editor"))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_in_editor(&opened, None, cx))),
                )
            })
            .when(editing, |d| {
                d.child(
                    small("cancel-file", "Close")
                        .on_click(cx.listener(|this, _, window, cx| this.stop_editing_file(window, cx))),
                )
                .child(
                    ui::primary("save-file", "Save", &theme)
                        .h(px(24.))
                        .text_size(px(12.))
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
                #[cfg(target_os = "macos")]
                let editor = files.editor.clone();
                #[cfg(target_os = "macos")]
                let place = canvas(
                    move |bounds, window, _| editor.iter().for_each(|editor| editor.place(bounds, window)),
                    |_, (), _, _| {},
                );
                let room = div().flex_1().min_h_0();
                #[cfg(not(target_os = "macos"))]
                let room = room.children(files.editor.clone().map(crate::panes::EditorField));
                #[cfg(target_os = "macos")]
                let room = room.child(place.size_full());
                room.into_any_element()
            }
            Content::Loading => note(String::new()).into_any_element(),
            Content::Nothing(why) => note(why.clone()).into_any_element(),
            Content::Picture(None) => note("The picture is damaged".into()).into_any_element(),
            Content::Picture(Some(picture)) => div()
                .flex_1()
                .min_h_0()
                .p_4()
                .child(img(picture.clone()).size_full().object_fit(ObjectFit::ScaleDown))
                .into_any_element(),
            Content::Text(lines) => self.render_code(shown, lines.clone(), theme, cx).into_any_element(),
        };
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
                        .h(px(LINE))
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
        .text_size(px(11.5))
        .line_height(px(LINE))
        .text_color(theme.soft)
    }
}
