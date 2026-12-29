//! The viewer: what is in a file, whatever that is. Tables, workbooks, JSON and archives have
//! ways of their own to be looked at; of anything else there are the bytes.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::long::Long;
use super::table::{Bytes, Table, sheets};
use super::{About, Out, Shown, grouped, plain, size, when};
use crate::archive::{self, INSIDE, is_archive};

/// Of a file in an archive, or one that has to be read whole.
const LARGEST: u64 = 256 << 20;
const LARGEST_TEXT: usize = 2 << 20;

struct Json {
    value: Value,
    /// What is unfolded, by where it is.
    open: BTreeSet<String>,
    lines: Vec<Line>,
    table: Option<Table>,
    way: &'static str,
}

struct Line {
    id: String,
    depth: usize,
    name: String,
    about: String,
    /// Whether there is something in it, and whether that shows.
    open: Option<bool>,
}

struct Archive {
    entries: Vec<archive::Entry>,
    open: BTreeSet<String>,
    lines: Vec<Line>,
    chosen: Option<String>,
    text: Option<String>,
    filter: String,
}

enum Content {
    Loading,
    Failed(String),
    Table(Box<Table>),
    Book {
        names: Vec<String>,
        at: usize,
        sheets: Vec<Table>,
    },
    Json(Box<Json>),
    Archive(Box<Archive>),
    Text {
        text: String,
        language: String,
    },
    /// More than is sent at once.
    Long(Box<Long>),
    Bytes(Bytes),
}

pub struct Viewer {
    out: Out,
    path: PathBuf,
    /// In an archive, and in one in that.
    entry: String,
    content: Content,
    row: Option<usize>,
    about: bool,
    version: u64,
    wide: bool,
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn ending(name: &str) -> String {
    name.rsplit(['/', '\\'])
        .next()
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, ending)| ending.to_lowercase())
        .unwrap_or_default()
}

fn is_text(bytes: &[u8]) -> bool {
    let start = &bytes[..bytes.len().min(8 << 10)];
    // Cut in the middle of a letter is still text.
    let fits = std::str::from_utf8(start).map_or_else(|why| why.error_len().is_none(), |_| true);
    fits && !start.contains(&0)
}

fn load(path: &Path, entry: &str) -> anyhow::Result<Content> {
    let name = if entry.is_empty() { path.to_string_lossy().into_owned() } else { entry.to_owned() };
    if is_archive(&name) && !matches!(&*ending(&name), "xlsx" | "docx" | "pptx" | "epub") {
        let entries = archive::list(path, entry)?;
        return Ok(Content::Archive(Box::new(Archive::new(entries))));
    }
    let bytes = if entry.is_empty() {
        Bytes::of(path)?
    } else {
        let (bytes, is_all) = archive::read(path, entry, LARGEST)?;
        anyhow::ensure!(is_all, "it is too large to be shown from the archive");
        Bytes::Own(bytes)
    };
    let whole = |bytes: &Bytes| -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(bytes.len() as u64 <= LARGEST, "it is too large to be shown");
        Ok(bytes.to_vec())
    };
    Ok(match &*ending(&name) {
        "csv" | "tsv" | "tab" => Content::Table(Box::new(Table::separated(bytes, &name)?)),
        "jsonl" | "ndjson" => Content::Table(Box::new(Table::lines(bytes)?)),
        "xlsx" | "xls" | "xlsb" | "ods" => {
            let (names, sheets): (Vec<_>, Vec<_>) =
                sheets(whole(&bytes)?)?.into_iter().map(|(name, rows)| (name, Table::rows_of(rows))).unzip();
            Content::Book { names, at: 0, sheets }
        }
        "json" => match serde_json::from_slice(&whole(&bytes)?) {
            Ok(value) => Content::Json(Box::new(Json::new(value))),
            Err(_) => written(bytes, &name),
        },
        _ if is_text(&bytes) => written(bytes, &name),
        _ => Content::Bytes(bytes),
    })
}

fn written(bytes: Bytes, name: &str) -> Content {
    if bytes.len() > LARGEST_TEXT {
        return Content::Long(Box::new(Long::new(bytes)));
    }
    Content::Text { text: plain(&String::from_utf8_lossy(&bytes)), language: ending(name) }
}

impl Json {
    fn new(value: Value) -> Self {
        let table = Table::objects(&value);
        let way = if table.is_some() { "table" } else { "tree" };
        let mut json = Self { value, open: BTreeSet::from([String::new()]), lines: Vec::new(), table, way };
        // One step further, if that is not too much.
        if let Some(object) = json.value.as_object().filter(|object| object.len() <= 12) {
            json.open.extend(
                object
                    .iter()
                    .filter(|(_, value)| length(value).is_some_and(|count| count <= 12))
                    .map(|(name, _)| format!("/{name}")),
            );
        }
        json.unfold();
        json
    }

    fn unfold(&mut self) {
        let mut lines = Vec::new();
        walk(&self.value, String::new(), "", 0, &self.open, &mut lines);
        // The first one is all of it.
        if lines.len() > 1 {
            lines.remove(0);
            lines.iter_mut().for_each(|line| line.depth -= 1);
        }
        self.lines = lines;
    }
}

fn length(value: &Value) -> Option<usize> {
    match value {
        Value::Array(list) => Some(list.len()),
        Value::Object(map) => Some(map.len()),
        _ => None,
    }
}

fn walk(value: &Value, id: String, name: &str, depth: usize, open: &BTreeSet<String>, lines: &mut Vec<Line>) {
    let is_open = open.contains(&id);
    let about = match value {
        Value::Array(list) => format!("[{}]", grouped(list.len())),
        Value::Object(map) => format!("{{{}}}", grouped(map.len())),
        Value::String(text) => format!("“{}”", plain(text).chars().take(300).collect::<String>().replace('\n', " ⏎ ")),
        other => other.to_string(),
    };
    lines.push(Line {
        id: id.clone(),
        depth,
        name: plain(name),
        about,
        open: length(value).filter(|count| *count > 0).map(|_| is_open),
    });
    if !is_open {
        return;
    }
    match value {
        Value::Array(list) => {
            for (ix, value) in list.iter().enumerate() {
                walk(value, format!("{id}/{ix}"), &ix.to_string(), depth + 1, open, lines);
            }
        }
        Value::Object(map) => {
            for (name, value) in map {
                walk(
                    value,
                    format!("{id}/{}", name.replace('~', "~0").replace('/', "~1")),
                    name,
                    depth + 1,
                    open,
                    lines,
                );
            }
        }
        _ => {}
    }
}

impl Archive {
    fn new(mut entries: Vec<archive::Entry>) -> Self {
        // Folders are often not said, only what is in them.
        let known: BTreeSet<_> = entries.iter().filter(|entry| entry.is_dir).map(|entry| entry.path.clone()).collect();
        let mut missing = BTreeSet::new();
        for entry in &entries {
            for (at, _) in entry.path.match_indices('/') {
                if !known.contains(&entry.path[..at]) {
                    missing.insert(entry.path[..at].to_owned());
                }
            }
        }
        entries.extend(missing.into_iter().map(|path| archive::Entry { path, is_dir: true, size: 0 }));
        let step = |entry: &archive::Entry| {
            let mut parts: Vec<_> = entry.path.split('/').map(|part| (false, part.to_lowercase())).collect();
            if let Some(last) = parts.last_mut() {
                last.0 = !entry.is_dir;
            }
            parts
        };
        entries.sort_by_cached_key(step);
        // Everything is in one folder more often than not.
        let tops: Vec<_> = entries.iter().filter(|entry| !entry.path.contains('/')).collect();
        let open = tops.iter().filter(|_| tops.len() == 1).map(|entry| entry.path.clone()).collect();
        let mut archive = Self { entries, open, lines: Vec::new(), chosen: None, text: None, filter: String::new() };
        archive.unfold();
        archive
    }

    fn unfold(&mut self) {
        let filter = self.filter.to_lowercase();
        let is_shown = |entry: &&archive::Entry| match filter.is_empty() {
            true => entry.path.match_indices('/').all(|(at, _)| self.open.contains(&entry.path[..at])),
            false => !entry.is_dir && entry.path.to_lowercase().contains(&filter),
        };
        let line = |entry: &archive::Entry| {
            let (folder, name) = entry.path.rsplit_once('/').unwrap_or(("", &entry.path));
            let about = if entry.is_dir || entry.size == 0 { String::new() } else { size(entry.size) };
            let is_found = !filter.is_empty();
            Line {
                id: entry.path.clone(),
                depth: if is_found { 0 } else { entry.path.matches('/').count() },
                name: if is_found && !folder.is_empty() {
                    format!("{}  ·  {}", plain(name), plain(folder))
                } else {
                    plain(name)
                },
                about,
                open: entry.is_dir.then(|| self.open.contains(&entry.path)),
            }
        };
        self.lines = self.entries.iter().filter(is_shown).map(line).collect();
    }
}

fn items(lines: &[Line], in_archive: bool) -> impl Iterator<Item = Value> + '_ {
    lines.iter().map(move |line| {
        let mut item = json!({"id": line.id, "title": line.name, "depth": line.depth, "open": line.open});
        if in_archive {
            item["note"] = line.about.as_str().into();
            match line.open {
                Some(is_open) => item["icon"] = if is_open { "folder-open" } else { "folder" }.into(),
                None => item["file"] = line.id.as_str().into(),
            }
        } else {
            item["detail"] = line.about.as_str().into();
            item["menu"] = json!([{"title": "Copy the value", "icon": "copy", "do": {"value": line.id}},
                {"title": "Copy the way to it", "icon": "link", "do": {"way": line.id}}]);
        }
        item
    })
}

impl Viewer {
    pub fn open(about: About, out: Out) -> Self {
        let path = PathBuf::from(text(&about.params["path"]));
        let entry = text(&about.params["entry"]).to_owned();
        let mut viewer =
            Self { out, path, entry, content: Content::Loading, row: None, about: false, version: 0, wide: about.wide };
        viewer.load();
        viewer
    }

    fn load(&mut self) {
        self.content = Content::Loading;
        self.row = None;
        let (path, entry) = (self.path.clone(), self.entry.clone());
        self.out.slowly(
            move || load(&path, &entry).unwrap_or_else(|why| Content::Failed(format!("{why:#}"))),
            |viewer: &mut Self, content| {
                viewer.content = content;
                viewer.version += 1;
            },
        );
    }

    fn table(&mut self) -> Option<&mut Table> {
        match &mut self.content {
            Content::Table(table) => Some(table),
            Content::Book { at, sheets, .. } => sheets.get_mut(*at),
            Content::Json(json) if json.way == "table" => json.table.as_mut(),
            _ => None,
        }
    }

    fn name(&self) -> String {
        let last = if self.entry.is_empty() { self.path.to_string_lossy().into_owned() } else { self.entry.clone() };
        plain(last.rsplit(['/', '\\']).next().unwrap_or_default())
    }

    /// Of what kind it is, and how much of it there is.
    fn said(&self) -> (String, String) {
        let rows = |table: &Table| match table.count() == table.whole() {
            true => format!("{} rows, {} columns", grouped(table.whole()), table.width()),
            false => format!("{} of {} rows", grouped(table.count()), grouped(table.whole())),
        };
        match &self.content {
            Content::Loading => ("".into(), "Loading".into()),
            Content::Failed(_) => ("".into(), "".into()),
            Content::Table(table) => ("Table".into(), rows(table)),
            Content::Book { at, sheets, .. } => ("Workbook".into(), sheets.get(*at).map(rows).unwrap_or_default()),
            Content::Json(json) => (
                "JSON".into(),
                match (&json.table, length(&json.value)) {
                    (Some(table), _) if json.way == "table" => rows(table),
                    (_, Some(count)) => format!("{} at the top", grouped(count)),
                    _ => String::new(),
                },
            ),
            Content::Archive(archive) => {
                let files = archive.entries.iter().filter(|entry| !entry.is_dir);
                let whole: u64 = files.clone().map(|entry| entry.size).sum();
                let count = files.count();
                let count =
                    if count == archive::MOST { format!("more than {}", grouped(count)) } else { grouped(count) };
                (
                    "Archive".into(),
                    format!(
                        "{count} files{}",
                        if whole > 0 { format!(", {} unpacked", size(whole)) } else { String::new() }
                    ),
                )
            }
            Content::Text { text, .. } => ("Text".into(), format!("{} lines", grouped(text.lines().count()))),
            Content::Long(long) => (
                "Text".into(),
                match long.filter.is_empty() {
                    true => format!("{} lines", grouped(long.whole())),
                    false => format!("{} of {} lines", grouped(long.count()), grouped(long.whole())),
                },
            ),
            Content::Bytes(bytes) => ("Bytes".into(), size(bytes.len() as u64)),
        }
    }

    fn facts(&self) -> Value {
        let about = self.path.metadata().ok();
        let mut facts = vec![("Place", plain(&self.path.to_string_lossy()))];
        if !self.entry.is_empty() {
            facts.push(("In it", plain(&self.entry.replace(INSIDE, "  →  "))));
        }
        if let Some(about) = about {
            facts.push(("Size", format!("{} ({} bytes)", size(about.len()), grouped(about.len() as usize))));
            facts.push(("Changed", when(about.modified().ok())));
        }
        facts.push(("Kind", crate::media::mime(&self.name()).to_owned()));
        let items: Vec<_> = facts.into_iter().map(|(label, value)| json!({"label": label, "value": value})).collect();
        json!({"type": "card", "children": [{"type": "facts", "items": items}]})
    }

    /// What is beside it that would be shown here as well.
    fn beside(&self) -> (Option<PathBuf>, Option<PathBuf>) {
        let same = |path: &Path| {
            let name = path.to_string_lossy();
            let kinds: [&[&str]; 4] = [
                &["csv", "tsv", "tab", "jsonl", "ndjson", "xlsx", "xls", "ods"],
                &["json"],
                &["zip", "tar", "gz", "tgz", "jar", "apk"],
                &["log", "txt"],
            ];
            let of = |name: &str| kinds.iter().position(|kinds| kinds.contains(&&*ending(name)));
            of(&name).is_some() && of(&name) == of(&self.path.to_string_lossy())
        };
        let folder = self.path.parent().and_then(|folder| std::fs::read_dir(folder).ok());
        let mut all: Vec<_> = folder
            .into_iter()
            .flatten()
            .flatten()
            .take(5000)
            .map(|entry| entry.path())
            .filter(|path| same(path))
            .collect();
        all.sort();
        let Some(at) = all.iter().position(|path| *path == self.path) else { return (None, None) };
        (at.checked_sub(1).map(|at| all[at].clone()), all.get(at + 1).cloned())
    }

    fn head(&self) -> Value {
        let (kind, said) = self.said();
        let button = |icon: &str, action: Value, tone: &str, disabled: bool| json!({"type": "button", "id": icon, "icon": icon, "label": "", "do": action, "tone": tone, "disabled": disabled});
        let mut parts = Vec::new();
        if !self.entry.is_empty() {
            parts.push(button("back", json!("out"), "muted", false));
            parts.push(json!({"type": "text", "text": self.name(), "strong": true, "lines": 1}));
        }
        if !kind.is_empty() {
            parts.push(json!({"type": "badge", "text": kind}));
        }
        parts.push(json!({"type": "text", "text": said, "size": "small", "tone": "muted", "lines": 1}));
        parts.push(json!({"type": "space"}));
        if self.entry.is_empty() {
            let (before, after) = self.beside();
            if before.is_some() || after.is_some() {
                parts.push(button("arrow-up", json!({"go": before}), "muted", before.is_none()));
                parts.push(button("arrow-down", json!({"go": after}), "muted", after.is_none()));
            }
        }
        parts.push(button("info", json!("about"), if self.about { "accent" } else { "muted" }, false));
        json!({"type": "row", "gap": "small", "children": parts})
    }

    fn detail(&self, archive: &Archive) -> Option<Value> {
        let chosen = archive.chosen.as_ref()?;
        let (name, inside) = (chosen.rsplit('/').next().unwrap_or(chosen), self.inside(chosen));
        let mut parts = vec![json!({"type": "row", "gap": "small", "children": [
            {"type": "text", "text": plain(name), "strong": true, "lines": 1}, {"type": "space"},
            {"type": "button", "icon": "download", "label": "Save it here", "do": "save"}]})];
        let mime = crate::media::mime(name);
        let place = json!({"path": self.path, "entry": inside});
        parts.push(match () {
            () if mime.starts_with("image/") => json!({"type": "picture", "path": place["path"], "entry": place["entry"], "grow": true}),
            () if mime.starts_with("video/") || mime.starts_with("audio/") => json!({"type": "media", "path": place["path"], "entry": place["entry"]}),
            () if is_archive(name) || matches!(&*ending(name), "csv" | "tsv" | "json" | "jsonl" | "xlsx") => {
                json!({"type": "empty", "title": plain(name), "icon": "archive", "action": {"type": "button", "label": "Look inside", "primary": true, "do": "enter"}})
            }
            () => match &archive.text {
                Some(text) => json!({"type": "code", "text": text, "language": ending(name), "grow": true}),
                None => json!({"type": "empty", "title": "It is not written as text", "icon": "file", "action": {"type": "button", "label": "Look at its bytes", "do": "enter"}}),
            },
        });
        Some(json!({"type": "column", "grow": true, "gap": "small", "children": parts}))
    }

    /// The whole way to something in what is shown now.
    fn inside(&self, entry: &str) -> String {
        if self.entry.is_empty() { entry.to_owned() } else { format!("{}{INSIDE}{entry}", self.entry) }
    }

    fn body(&self) -> Vec<Value> {
        let search = |value: &str, hint: &str| json!({"type": "search", "id": "filter", "value": value, "hint": hint, "do": "filter"});
        let with_row = |table: &Table| {
            let detail = self.row.map(|row| {
                let facts: Vec<_> = table.facts(row).into_iter().map(|(name, cell)| json!({"label": plain(&name), "value": plain(&cell)})).collect();
                json!({"type": "section", "title": format!("Row {}", grouped(row + 1)), "children": [{"type": "facts", "items": facts}],
                    "action": {"type": "button", "icon": "copy", "label": "Copy", "do": "copy"}})
            });
            json!({"type": "split", "grow": true, "list": table.part(self.row), "detail": detail, "back": "unrow", "ratio": 0.66})
        };
        match &self.content {
            Content::Loading => vec![json!({"type": "progress", "label": "Reading it"})],
            Content::Failed(why) => {
                vec![json!({"type": "empty", "icon": "warning", "title": "It cannot be shown", "detail": why,
                "action": {"type": "button", "label": "Look at its bytes", "do": "bytes"}})]
            }
            Content::Table(table) => vec![search(table.filtered(), "Find in all rows"), with_row(table)],
            Content::Book { names, at, sheets } => {
                let options: Vec<_> = names
                    .iter()
                    .enumerate()
                    .map(|(ix, name)| json!({"id": ix.to_string(), "title": plain(name)}))
                    .collect();
                let Some(table) = sheets.get(*at) else { return Vec::new() };
                let mut parts = vec![search(table.filtered(), "Find in all rows"), with_row(table)];
                if names.len() > 1 {
                    parts.insert(0, json!({"type": "tabs", "id": "sheets", "value": at.to_string(), "options": options, "do": "sheet"}));
                }
                parts
            }
            Content::Json(json) => {
                let mut ways = vec![json!({"id": "tree", "title": "Tree"}), json!({"id": "text", "title": "Text"})];
                if json.table.is_some() {
                    ways.insert(0, json!({"id": "table", "title": "Table"}));
                }
                let mut parts =
                    vec![json!({"type": "tabs", "id": "ways", "value": json.way, "options": ways, "do": "way"})];
                match (json.way, &json.table) {
                    ("table", Some(table)) => parts.extend([search(table.filtered(), "Find in all rows"), with_row(table)]),
                    ("text", _) => {
                        let text = serde_json::to_string_pretty(&json.value).unwrap_or_default();
                        let cut = text.char_indices().map(|(at, _)| at).nth(LARGEST_TEXT).unwrap_or(text.len());
                        parts.push(json!({"type": "code", "text": plain(&text[..cut]), "language": "json", "grow": true}));
                    }
                    _ => parts.push(json!({"type": "list", "id": "tree", "grow": true, "do": "fold", "count": json.lines.len(), "version": self.version})),
                }
                parts
            }
            Content::Archive(archive) => {
                let list = json!({"type": "list", "id": "entries", "grow": true, "do": "entry", "chosen": archive.chosen,
                    "count": archive.lines.len(), "version": self.version, "empty": "Nothing in it is called that"});
                let bar = json!({"type": "row", "children": [
                    {"type": "search", "id": "filter", "value": archive.filter, "hint": "Find in the archive", "do": "filter", "grow": true},
                    {"type": "button", "icon": "archive", "label": "Unpack here", "do": "unpack", "disabled": !self.entry.is_empty()}]});
                vec![
                    bar,
                    json!({"type": "split", "grow": true, "list": list, "detail": self.detail(archive), "back": "unentry", "ratio": 0.45}),
                ]
            }
            Content::Text { text, language, .. } => {
                vec![json!({"type": "code", "text": text, "language": language, "grow": true})]
            }
            Content::Long(long) => {
                let list = json!({"type": "table", "id": "lines", "grow": true, "count": long.count(), "version": self.version,
                    "empty": "No line has that", "columns": [{"title": "", "width": 8, "mono": true}, {"title": "Text", "width": 120, "mono": true}]});
                vec![search(&long.filter, "Find lines"), list]
            }
            Content::Bytes(bytes) => {
                vec![json!({"type": "table", "id": "bytes", "grow": true, "count": bytes.len().div_ceil(self.across()),
                "version": self.across(), "columns": [{"title": "At", "width": 9, "mono": true}, {"title": "Bytes", "width": self.across() * 3, "mono": true},
                    {"title": "Text", "width": self.across() + 1, "mono": true}]})]
            }
        }
    }

    /// Bytes in a row.
    fn across(&self) -> usize {
        if self.wide { 16 } else { 8 }
    }
}

impl Shown for Viewer {
    fn any(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn draw(&mut self) -> Value {
        let mut parts = vec![self.head()];
        if self.about {
            parts.push(self.facts());
        }
        parts.extend(self.body());
        json!({"title": plain(&self.path.file_name().map(|name| name.to_string_lossy()).unwrap_or_default()),
            "icon": icon_of(&self.path), "note": self.said().1, "tree": {"type": "column", "gap": "small", "children": parts}})
    }

    fn visible(&mut self, _: bool, wide: bool) {
        self.wide = wide;
    }

    fn rows(&mut self, list: &str, from: usize, count: usize) -> Vec<Value> {
        let across = self.across();
        match (&self.content, list) {
            (Content::Bytes(bytes), _) => {
                let start = from.saturating_mul(across).min(bytes.len());
                let rows = bytes[start..].chunks(across).take(count).enumerate();
                rows.map(|(ix, row)| {
                    let hex = row.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" ");
                    let letters: String =
                        row.iter().map(|byte| if (32..127).contains(byte) { *byte as char } else { '·' }).collect();
                    json!([{"text": format!("{:08x}", start + ix * across), "tone": "muted"}, hex, letters])
                })
                .collect()
            }
            (Content::Long(long), _) => long.rows(from, count),
            (Content::Json(json), "tree") => {
                items(&json.lines[from.min(json.lines.len())..], false).take(count).collect()
            }
            (Content::Archive(archive), _) => {
                items(&archive.lines[from.min(archive.lines.len())..], true).take(count).collect()
            }
            _ => self.table().map(|table| table.wire(from, count)).unwrap_or_default(),
        }
    }

    fn event(&mut self, action: &Value, value: &Value) {
        self.version += 1;
        let Some(action) = action.as_str() else {
            let Some((action, what)) = action.as_object().and_then(|action| action.iter().next()) else { return };
            match (action.as_str(), &self.content) {
                ("go", _) if what.is_string() => {
                    (self.path, self.entry) = (text(what).into(), String::new());
                    self.load();
                }
                ("value", Content::Json(json)) => {
                    let value = json.value.pointer(text(what)).cloned().unwrap_or_default();
                    let said = value
                        .as_str()
                        .map_or_else(|| serde_json::to_string_pretty(&value).unwrap_or_default(), str::to_owned);
                    self.out.ask("copy", json!({"text": said}));
                }
                ("way", _) => {
                    let steps = text(what).split('/').skip(1).map(|step| step.replace("~1", "/").replace("~0", "~"));
                    let way: String = steps
                        .map(
                            |step| if step.parse::<usize>().is_ok() { format!("[{step}]") } else { format!(".{step}") },
                        )
                        .collect();
                    self.out.ask("copy", json!({"text": way.trim_start_matches('.')}));
                }
                _ => {}
            }
            return;
        };
        match action {
            "about" => self.about = !self.about,
            "row" => self.row = value.as_u64().map(|row| row as usize),
            "unrow" => self.row = None,
            "copy" => {
                let row = self.row;
                if let Some((table, row)) = self.table().zip(row) {
                    let lines: Vec<_> =
                        table.facts(row).into_iter().map(|(name, cell)| format!("{name}: {cell}")).collect();
                    self.out.ask("copy", json!({"text": lines.join("\n")}));
                }
            }
            "sort" => {
                if let Some(table) = self.table() {
                    table.sort(text(value));
                }
            }
            "filter" => {
                if let Content::Archive(archive) = &mut self.content {
                    text(value).clone_into(&mut archive.filter);
                    archive.unfold();
                } else if let Content::Long(long) = &mut self.content {
                    long.filter(text(value).trim());
                } else if let Some(table) = self.table() {
                    table.filter(text(value).trim());
                }
            }
            "bytes" => {
                self.content =
                    Bytes::of(&self.path).map_or_else(|why| Content::Failed(why.to_string()), Content::Bytes);
            }
            // Out of what is in an archive, to that.
            "out" => {
                self.entry = self.entry.rsplit_once(INSIDE).map(|(outer, _)| outer.to_owned()).unwrap_or_default();
                self.load();
            }
            "enter" => {
                if let Content::Archive(archive) = &self.content
                    && let Some(chosen) = &archive.chosen
                {
                    self.entry = self.inside(chosen);
                    self.load();
                }
            }
            "unpack" => {
                let (path, name) = (
                    self.path.clone(),
                    self.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
                );
                let stem = name.split('.').next().filter(|stem| !stem.is_empty()).unwrap_or("unpacked").to_owned();
                let to = crate::media::free(&path.with_file_name(stem));
                self.out.toast("Unpacking…");
                self.out.slowly(
                    move || archive::unpack(&path, &to).map(|count| (count, to)).map_err(|why| format!("{why:#}")),
                    |viewer: &mut Self, done| match done {
                        Ok((count, to)) => {
                            viewer.out.toast(&format!("Unpacked {} files", grouped(count)));
                            viewer.out.ask("open_file", json!({"path": to}));
                        }
                        Err(why) => viewer.out.toast(&format!("It could not be unpacked: {why}")),
                    },
                );
            }
            "save" => {
                if let Content::Archive(archive) = &self.content
                    && let Some(chosen) = &archive.chosen
                {
                    let (path, entry) = (self.path.clone(), self.inside(chosen));
                    let name = chosen.rsplit('/').next().unwrap_or("file").to_owned();
                    let to = crate::media::free(&path.with_file_name(name));
                    let done = archive::read(&path, &entry, LARGEST).and_then(|(bytes, is_all)| {
                        anyhow::ensure!(is_all, "it is too large");
                        Ok(std::fs::write(&to, bytes)?)
                    });
                    match done {
                        Ok(()) => self.out.toast(&format!(
                            "Saved as {}",
                            to.file_name().map(|name| name.to_string_lossy()).unwrap_or_default()
                        )),
                        Err(why) => self.out.toast(&format!("It could not be saved: {why}")),
                    }
                }
            }
            _ => {}
        }
        let path = self.path.clone();
        let inside = self.entry.clone();
        match (&mut self.content, action) {
            (Content::Book { at, .. }, "sheet") => {
                *at = text(value).parse().unwrap_or(0);
                self.row = None;
            }
            (Content::Json(json), "way") => {
                json.way = ["table", "tree", "text"].into_iter().find(|way| *way == text(value)).unwrap_or("tree");
                self.row = None;
            }
            (Content::Json(json), "fold") => {
                let id = text(value).to_owned();
                if !json.open.remove(&id) {
                    json.open.insert(id);
                }
                json.unfold();
            }
            (Content::Archive(archive), "entry") => {
                let id = text(value).to_owned();
                if archive.entries.iter().any(|entry| entry.is_dir && entry.path == id) {
                    if !archive.open.remove(&id) {
                        archive.open.insert(id);
                    }
                    return archive.unfold();
                }
                let whole = if inside.is_empty() { id.clone() } else { format!("{inside}{INSIDE}{id}") };
                let read = archive::read(&path, &whole, LARGEST_TEXT as u64).ok().map(|(bytes, _)| bytes);
                archive.text = read.filter(|bytes| is_text(bytes)).map(|bytes| plain(&String::from_utf8_lossy(&bytes)));
                archive.chosen = Some(id);
            }
            (Content::Archive(archive), "unentry") => archive.chosen = None,
            _ => {}
        }
    }

    fn call(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        let kind = self.said();
        let (path, entry, row) = (self.path.clone(), self.entry.clone(), self.row);
        match method {
            "shown" => {
                let mut about = json!({"path": path, "entry": Some(entry).filter(|entry| !entry.is_empty()), "kind": kind.0, "about": kind.1});
                if let Content::Archive(archive) = &self.content {
                    about["chosen"] = json!(archive.chosen);
                }
                if let Some((table, row)) = self.table().zip(row) {
                    about["row"] = table
                        .facts(row)
                        .into_iter()
                        .map(|(name, cell)| (name, Value::String(cell)))
                        .collect::<serde_json::Map<_, _>>()
                        .into();
                }
                Ok(about)
            }
            "rows" => {
                let from = params["from"].as_u64().unwrap_or(0) as usize;
                let count = params["count"].as_u64().unwrap_or(50).min(200) as usize;
                let table = self.table().ok_or("what the user looks at is no table")?;
                let rows: Vec<_> = (from..from + count).map_while(|ix| table.shown(ix)).map(|(_, row)| row).collect();
                Ok(
                    json!({"path": path, "columns": table.names().collect::<Vec<_>>(), "count": table.count(), "from": from, "rows": rows}),
                )
            }
            _ => Err(format!("Viewer has no method “{method}”")),
        }
    }
}

fn icon_of(path: &Path) -> &'static str {
    match &*ending(&path.to_string_lossy()) {
        "csv" | "tsv" | "tab" | "xlsx" | "xls" | "ods" | "jsonl" | "ndjson" => "file-table",
        "json" => "file-data",
        name if is_archive(&format!("a.{name}")) => "archive",
        _ => "file",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_unfolds_step_by_step() {
        let mut json = Json::new(json!({"a": {"b/c": [1, 2]}, "d": "x"}));
        let names = |json: &Json| {
            json.lines.iter().map(|line| format!("{}{}", " ".repeat(line.depth), line.name)).collect::<Vec<_>>()
        };
        assert_eq!(names(&json), ["a", " b/c", "d"]);
        json.open.insert("/a/b~1c".into());
        json.unfold();
        assert_eq!(names(&json), ["a", " b/c", "  0", "  1", "d"]);
        assert_eq!(json.value.pointer("/a/b~1c/1"), Some(&json!(2)));
        assert_eq!(Json::new(json!([{"a": 1}])).way, "table");
    }

    #[test]
    fn archives_unfold_folders_that_were_never_said() {
        let entry = |path: &str| archive::Entry { path: path.into(), is_dir: false, size: 1 };
        let mut archive = Archive::new(vec![entry("top/b.txt"), entry("top/in/a.txt")]);
        let names = |archive: &Archive| archive.lines.iter().map(|line| line.id.clone()).collect::<Vec<_>>();
        assert_eq!(names(&archive), ["top", "top/in", "top/b.txt"]);
        archive.filter = "A.TXT".into();
        archive.unfold();
        assert_eq!(names(&archive), ["top/in/a.txt"]);
    }

    #[test]
    fn text_is_told_from_bytes() {
        assert!(
            is_text("é".repeat(5000).as_bytes()) && is_text(b"") && !is_text(b"a\0b") && !is_text(&[0xff, 0xd8, 0xff])
        );
    }
}
