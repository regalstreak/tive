//! Files: everything on the computer, not only the project.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use super::changes::{Progress, Step, carry_all, copy_all, trash};
use super::{About, Heard, Out, Shown, plain, size, when};

/// With more, only what comes into sight is sent.
const INLINE: usize = 150;
/// So many steps can be taken back.
const STEPS: usize = 30;

struct Entry {
    name: String,
    is_dir: bool,
    size: u64,
    changed: Option<SystemTime>,
    leads_to: Option<PathBuf>,
}

pub struct Files {
    out: Out,
    project: PathBuf,
    at: PathBuf,
    entries: Vec<Entry>,
    /// Which of them are shown, in order.
    shown: Vec<usize>,
    problem: Option<String>,
    filter: String,
    hidden: bool,
    sort: String,
    chosen: Option<String>,
    renaming: Option<String>,
    is_naming: bool,
    version: u64,
    wide: bool,
    /// What was done here, the last at the end.
    steps: Vec<Step>,
    /// On its way to another folder.
    held: Vec<PathBuf>,
    /// What is being copied: what it is, and how far.
    copies: Vec<(String, Arc<Progress>)>,
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

impl Files {
    pub fn open(about: About, out: Out) -> Self {
        let (kept, wanted) = (&about.kept, about.params["path"].as_str());
        let at = wanted.or(kept["at"].as_str()).and_then(|path| crate::media::place(path).ok());
        let mut files = Self {
            out,
            at: about.project.clone(),
            project: about.project,
            entries: Vec::new(),
            shown: Vec::new(),
            problem: None,
            filter: String::new(),
            hidden: kept["hidden"] == true,
            sort: kept["sort"].as_str().unwrap_or("name").into(),
            chosen: None,
            renaming: None,
            is_naming: false,
            version: 0,
            wide: about.wide,
            steps: Vec::new(),
            held: Vec::new(),
            copies: Vec::new(),
        };
        files.go(&at.unwrap_or_else(|| files.project.clone()));
        files
    }

    /// Into a folder, or to where a file is.
    fn go(&mut self, to: &Path) {
        let (folder, file) = if to.is_dir() { (to, None) } else { (to.parent().unwrap_or(to), to.file_name()) };
        self.at = if folder.is_dir() { folder.to_owned() } else { home() };
        self.chosen = file.map(|name| name.to_string_lossy().into_owned());
        (self.filter, self.renaming, self.is_naming) = (String::new(), None, false);
        self.read();
    }

    fn read(&mut self) {
        self.problem = None;
        let found = match std::fs::read_dir(&self.at) {
            Ok(found) => found,
            Err(why) => {
                self.problem = Some(why.to_string());
                self.entries.clear();
                return self.arrange();
            }
        };
        self.entries = found
            .flatten()
            .map(|entry| {
                let leads_to = std::fs::read_link(entry.path()).ok();
                let about = std::fs::metadata(entry.path()).ok();
                Entry {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    is_dir: about.as_ref().is_some_and(std::fs::Metadata::is_dir),
                    size: about.as_ref().map_or(0, std::fs::Metadata::len),
                    changed: about.and_then(|about| about.modified().ok()),
                    leads_to,
                }
            })
            .collect();
        self.arrange();
    }

    fn arrange(&mut self) {
        let is_way = self.way_typed().is_some();
        let filter = if is_way { String::new() } else { self.filter.to_lowercase() };
        let fits = |entry: &Entry| {
            (self.hidden || !entry.name.starts_with('.'))
                && (filter.is_empty() || entry.name.to_lowercase().contains(&filter))
        };
        let mut shown: Vec<_> = (0..self.entries.len()).filter(|ix| fits(&self.entries[*ix])).collect();
        let entries = &self.entries;
        shown.sort_by(|a, b| {
            let (a, b) = (&entries[*a], &entries[*b]);
            let names = || natural(&a.name).cmp(&natural(&b.name));
            match self.sort.as_str() {
                "size" => b.is_dir.cmp(&a.is_dir).then(b.size.cmp(&a.size)).then_with(names),
                "changed" => b.changed.cmp(&a.changed).then_with(names),
                _ => b.is_dir.cmp(&a.is_dir).then_with(names),
            }
        });
        self.shown = shown;
        self.version += 1;
    }

    fn item(&self, entry: &Entry) -> Value {
        let path = self.at.join(&entry.name);
        let note = if entry.is_dir {
            when(entry.changed)
        } else {
            format!("{}  ·  {}", size(entry.size), when(entry.changed))
        };
        let mut menu = vec![
            json!({"title": "Add to the message", "icon": "at", "do": {"add": entry.name}}),
            json!({"title": "Copy the path", "icon": "copy", "do": {"copy": entry.name}}),
            json!({"title": "Rename", "icon": "edit", "do": {"rename": entry.name}}),
            json!({"title": "Move or copy to another folder", "icon": "move", "do": {"take": entry.name}}),
        ];
        if !entry.is_dir {
            menu.insert(0, json!({"title": "Look inside", "icon": "eye", "do": {"inside": entry.name}}));
            menu.insert(1, json!({"title": "Open with…", "icon": "laptop", "do": {"with": entry.name}}));
            menu.push(json!({"title": "Duplicate", "icon": "clip", "do": {"double": entry.name}}));
        }
        menu.push(json!({"title": "Move to the trash", "icon": "trash", "danger": true, "do": {"trash": entry.name}}));
        let mut item = json!({"id": entry.name, "title": plain(&entry.name), "note": note, "menu": menu, "drag": path,
            "dim": entry.name.starts_with('.')});
        if entry.is_dir {
            item["icon"] = "folder".into();
        } else {
            item["file"] = entry.name.as_str().into();
        }
        if let Some(to) = &entry.leads_to {
            item["detail"] = format!("→ {}", plain(&to.to_string_lossy())).into();
        }
        item
    }

    /// The way here, as steps one can go back to. In a narrow place only the last ones.
    fn way(&self) -> Vec<Value> {
        let home = home();
        let (start, rest, name) = match self.at.strip_prefix(&home) {
            Ok(rest) => (home.clone(), rest, "Home".to_owned()),
            Err(_) => {
                let root = self.at.ancestors().last().unwrap_or(&self.at).to_owned();
                let name = root.to_string_lossy().into_owned();
                (root.clone(), self.at.strip_prefix(&root).unwrap_or(&self.at), name)
            }
        };
        let mut steps = vec![(name, start.clone())];
        let mut at = start;
        for part in rest.components() {
            at = at.join(part);
            steps.push((part.as_os_str().to_string_lossy().into_owned(), at.clone()));
        }
        let most = if self.wide { 5 } else { 2 };
        let cut = steps.len().saturating_sub(most);
        let mut parts = Vec::new();
        if cut > 0 {
            parts.push(json!({"type": "button", "label": "…", "tone": "muted", "do": {"go": steps[cut - 1].1}}));
        }
        for (ix, (name, path)) in steps.iter().enumerate().skip(cut) {
            if ix > cut || cut > 0 {
                parts.push(json!({"type": "icon", "name": "right", "tone": "muted", "size": 11}));
            }
            match ix + 1 == steps.len() {
                true => parts.push(json!({"type": "text", "text": plain(name), "strong": true, "lines": 1})),
                false => {
                    parts.push(json!({"type": "button", "label": plain(name), "tone": "muted", "do": {"go": path}}))
                }
            }
        }
        parts
    }

    fn about(&self, entry: &Entry) -> Value {
        let changed = entry.changed.and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok());
        json!({"path": self.at.join(&entry.name), "name": entry.name, "isFolder": entry.is_dir, "size": entry.size,
            "kind": if entry.is_dir { "folder" } else { crate::media::mime(&entry.name) },
            "changed": changed.and_then(|since| chrono::DateTime::from_timestamp(since.as_secs() as i64, 0)).map(|time| time.to_rfc3339())})
    }

    /// Something that can go wrong, after which the folder is read again.
    fn change(&mut self, done: std::io::Result<Step>) {
        match done {
            Ok(step) => self.did(step),
            Err(why) => self.out.toast(&format!("That did not work: {why}")),
        }
        self.read();
    }

    fn did(&mut self, step: Step) {
        self.steps.push(step);
        if self.steps.len() > STEPS {
            self.steps.remove(0);
        }
    }

    /// A folder or file that was typed whole, instead of something to look for here.
    fn way_typed(&self) -> Option<PathBuf> {
        let typed = self.filter.trim();
        typed.starts_with(['/', '~']).then(|| crate::media::place(typed).ok()).flatten()
    }

    /// Copies beside all else, and says how far it is.
    fn copy_here(&mut self, paths: Vec<PathBuf>) {
        let progress = Arc::<Progress>::default();
        let what = match &paths[..] {
            [one] => plain(&one.file_name().unwrap_or_default().to_string_lossy()),
            all => format!("{} files", all.len()),
        };
        self.copies.push((what, progress.clone()));
        let (to, works, ticks) = (self.at.clone(), progress.clone(), self.out.clone());
        std::thread::spawn({
            let progress = Arc::downgrade(&progress);
            move || {
                while progress.upgrade().is_some() {
                    std::thread::sleep(Duration::from_millis(400));
                    // Drawing is all that it is for.
                    ticks.later.send(Heard::Later(ticks.view.clone(), Box::new(|_| {}))).ok();
                }
            }
        });
        drop(progress);
        self.out.slowly(
            move || {
                let done = copy_all(&paths, &to, &works);
                (done, works)
            },
            |files: &mut Self, ((new, problem), works)| {
                files.copies.retain(|(_, one)| !Arc::ptr_eq(one, &works));
                match (problem, new.len()) {
                    (Some(why), _) => files.out.toast(&format!("Not everything was copied: {why}")),
                    (None, 1) => files.out.toast("Copied"),
                    (None, count) => files.out.toast(&format!("Copied {count}")),
                }
                if !new.is_empty() {
                    files.did(Step::Copied(new));
                }
                files.read();
            },
        );
    }
}

/// So that `file 10` comes after `file 9`.
fn natural(name: &str) -> Vec<(String, u64)> {
    let mut parts = vec![(String::new(), 0)];
    let mut digits = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_digit() && digits.len() < 18 {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            if let Some(last) = parts.last_mut() {
                last.1 = digits.parse().unwrap_or(0);
            }
            digits.clear();
            parts.push((String::new(), 0));
        }
        if let Some(last) = parts.last_mut() {
            last.0.push(c);
        }
    }
    if let Some(last) = parts.last_mut().filter(|_| !digits.is_empty()) {
        last.1 = digits.parse().unwrap_or(0);
    }
    parts
}

/// A name and nothing that leads elsewhere.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && !matches!(name, "." | "..")
        && !name.contains(['/', '\0'])
        && !(cfg!(windows) && name.contains(['\\', ':']))
}

impl Shown for Files {
    fn any(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn draw(&mut self) -> Value {
        let button = |icon: &str, label: &str, action: Value, tone: Option<&str>| json!({"type": "button", "icon": icon, "label": label, "do": action, "tone": tone.unwrap_or("muted"), "id": icon});
        let mut way = self.way();
        way.push(json!({"type": "space"}));
        let undo = self.steps.last().map(Step::says);
        let mut tools = vec![
            button("eye", "", json!("hidden"), self.hidden.then_some("accent")),
            button("folder-plus", "", json!("new"), None),
        ];
        if undo.is_some() {
            tools.insert(0, button("reload", "Undo", json!("undo"), None));
        }
        if self.at != self.project && self.project.is_dir() {
            tools.insert(0, button("home", "", json!("project"), None));
        }
        way.extend(tools);
        let mut parts = vec![
            json!({"type": "row", "gap": "small", "children": way}),
            json!({"type": "row", "children": [
                {"type": "search", "id": "filter", "value": self.filter, "hint": "Find here, or a path like ~/Downloads", "do": "filter", "grow": true},
                {"type": "choice", "id": "sort", "value": self.sort, "do": "sort", "options": [
                    {"id": "name", "title": "Name"}, {"id": "changed", "title": "Changed"}, {"id": "size", "title": "Size"}]}]}),
        ];
        if let Some(to) = self.way_typed().filter(|to| to.exists()) {
            let label = format!("Go to {}", plain(&to.to_string_lossy()));
            parts.push(json!({"type": "button", "id": "there", "icon": "right", "label": label, "primary": true, "do": "there"}));
        }
        if !self.held.is_empty() {
            let what = match &self.held[..] {
                [one] => plain(&one.file_name().unwrap_or_default().to_string_lossy()),
                all => format!("{} files", all.len()),
            };
            parts.push(json!({"type": "row", "id": "held", "gap": "small", "children": [
                {"type": "text", "text": format!("Go where “{what}” is to be"), "size": "small", "lines": 1},
                {"type": "space"},
                {"type": "button", "label": "Move here", "primary": true, "do": "move"},
                {"type": "button", "label": "Copy here", "do": "copy"},
                {"type": "button", "label": "Cancel", "tone": "muted", "do": "let-go"}]}));
        }
        for (ix, (what, progress)) in self.copies.iter().enumerate() {
            parts.push(json!({"type": "row", "id": format!("copy-{ix}"), "gap": "small", "children": [
                {"type": "progress", "value": progress.share(), "label": format!("Copying {what}")},
                {"type": "button", "label": "Stop", "do": {"stop": ix}}]}));
        }
        let asks = |id: &str, label: &str, value: &str, submit: &str| {
            json!({"type": "form", "id": id, "submit": submit, "do": id, "children": [
                {"type": "input", "id": "name", "label": label, "value": value, "focus": true},
                {"type": "button", "label": "Cancel", "do": "cancel"}]})
        };
        if let Some(name) = &self.renaming {
            parts.push(asks("renamed", "New name", name, "Rename"));
        } else if self.is_naming {
            parts.push(asks("made", "Name of the folder", "", "Make it"));
        }
        let empty = match &self.problem {
            Some(why) => why.clone(),
            None if !self.filter.is_empty() => "Nothing here is called that".into(),
            None => "This folder is empty. Drop files here to copy them".into(),
        };
        let mut list = json!({"type": "list", "id": "files", "grow": true, "chosen": self.chosen, "do": "open", "drop": "drop",
            "empty": empty});
        if self.shown.len() > INLINE {
            (list["count"], list["version"]) = (self.shown.len().into(), self.version.into());
        } else {
            list["items"] = self.shown.iter().map(|ix| self.item(&self.entries[*ix])).collect();
        }
        parts.push(list);
        let title = self.at.file_name().map_or_else(|| self.at.to_string_lossy(), |name| name.to_string_lossy());
        json!({"title": plain(&title), "note": plain(&self.at.to_string_lossy()),
            "kept": {"at": self.at, "hidden": self.hidden, "sort": self.sort},
            "tree": {"type": "column", "gap": "small", "children": parts}})
    }

    fn rows(&mut self, _: &str, from: usize, count: usize) -> Vec<Value> {
        self.shown.iter().skip(from).take(count).map(|ix| self.item(&self.entries[*ix])).collect()
    }

    fn visible(&mut self, on: bool, wide: bool) {
        self.wide = wide;
        if on {
            self.read();
        }
    }

    fn event(&mut self, action: &Value, value: &Value) {
        if let Some(action) = action.as_str() {
            match action {
                "open" => {
                    let path = self.at.join(text(value));
                    if path.is_dir() {
                        return self.go(&path);
                    }
                    self.chosen = value.as_str().map(str::to_owned);
                    // Whoever can show it does: we do not know who that is.
                    self.out.ask("open_file", json!({"path": path}));
                }
                "filter" => {
                    self.filter = text(value).to_owned();
                    self.arrange();
                }
                "sort" => {
                    self.sort = text(value).to_owned();
                    self.arrange();
                }
                "hidden" => {
                    self.hidden = !self.hidden;
                    self.arrange();
                }
                "project" => self.go(&self.project.clone()),
                "new" => (self.is_naming, self.renaming) = (true, None),
                "cancel" => (self.is_naming, self.renaming) = (false, None),
                "made" => {
                    let name = text(&value["name"]).trim().to_owned();
                    if !is_name(&name) {
                        return self.out.toast("That is no name for a folder");
                    }
                    self.is_naming = false;
                    let path = self.at.join(&name);
                    self.change(std::fs::create_dir(&path).map(|()| Step::MadeFolder(path)));
                    self.chosen = Some(name);
                }
                "renamed" => {
                    let (name, Some(old)) = (text(&value["name"]).trim().to_owned(), self.renaming.clone()) else {
                        return;
                    };
                    if !is_name(&name) {
                        return self.out.toast("That is no name for a file");
                    }
                    let to = self.at.join(&name);
                    // Only letters that change their size are the same file on many systems.
                    if to.symlink_metadata().is_ok() && !name.eq_ignore_ascii_case(&old) {
                        return self.out.toast("Something else has that name already");
                    }
                    self.renaming = None;
                    let from = self.at.join(old);
                    self.change(std::fs::rename(&from, &to).map(|()| Step::Moved(vec![(from, to)])));
                    self.chosen = Some(name);
                }
                "drop" => {
                    let paths: Vec<PathBuf> =
                        value.as_array().into_iter().flatten().filter_map(Value::as_str).map(Into::into).collect();
                    self.copy_here(paths);
                }
                "there" => {
                    if let Some(to) = self.way_typed() {
                        self.go(&to);
                    }
                }
                "copy" => {
                    let held = std::mem::take(&mut self.held);
                    self.copy_here(held);
                }
                "move" => {
                    let (moved, problem) = carry_all(&std::mem::take(&mut self.held), &self.at);
                    if let Some(why) = problem {
                        self.out.toast(&format!("Not everything was moved: {why}"));
                    }
                    if !moved.is_empty() {
                        self.did(Step::Moved(moved));
                    }
                    self.read();
                }
                "let-go" => self.held.clear(),
                "undo" => {
                    if let Some(step) = self.steps.pop() {
                        let what = step.says();
                        match step.undo() {
                            Ok(()) => self.out.toast(&what.replacen("Undo", "Undone:", 1)),
                            Err(why) => self.out.toast(&format!("That cannot be undone: {why}")),
                        }
                        self.read();
                    }
                }
                _ => {}
            }
            return;
        }
        let Some((action, what)) = action.as_object().and_then(|action| action.iter().next()) else { return };
        let path = self.at.join(text(what));
        match action.as_str() {
            "go" => self.go(&path),
            "add" => self.out.ask("compose", json!({"text": format!("@{} ", path.display())})),
            "copy" => self.out.ask("copy", json!({"text": path})),
            "with" => self.out.ask("open_file", json!({"path": path, "with": "choose"})),
            "inside" => self.out.ask("open_file", json!({"path": path, "with": "viewer"})),
            "rename" => (self.renaming, self.is_naming) = (Some(text(what).to_owned()), false),
            "double" => {
                let to = crate::media::free(&path);
                self.change(std::fs::copy(&path, &to).map(|_| Step::Copied(vec![to])));
            }
            "trash" => {
                match trash(&path) {
                    Ok(trashed) => self.did(Step::Trashed(trashed)),
                    Err(why) => self.out.toast(&format!("It could not be moved to the trash: {why}")),
                }
                self.read();
            }
            "take" => self.held = vec![path],
            "stop" => {
                let copy = what.as_u64().and_then(|ix| self.copies.get(ix as usize));
                copy.into_iter().for_each(|(_, progress)| progress.stop.store(true, Ordering::Relaxed));
            }
            _ => {}
        }
    }

    fn call(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        let folder = params["path"].as_str().map(crate::media::place).transpose().map_err(|why| why.to_string())?;
        match method {
            "selected" => {
                let chosen =
                    self.chosen.as_ref().and_then(|name| self.entries.iter().find(|entry| entry.name == *name));
                Ok(json!({"folder": self.at, "selected": chosen.map(|entry| self.about(entry))}))
            }
            "list" => {
                let wanted = folder.unwrap_or_else(|| self.at.clone());
                let at = std::mem::replace(&mut self.at, wanted);
                self.read();
                let (problem, folder) = (self.problem.take(), self.at.clone());
                let all: Vec<_> = self.shown.iter().take(500).map(|ix| self.about(&self.entries[*ix])).collect();
                self.at = at;
                self.read();
                problem.map_or(Ok(json!({"folder": folder, "entries": all})), Err)
            }
            "go" => {
                self.go(&folder.ok_or("say which folder, as `path`")?);
                self.problem.clone().map_or(Ok(json!({"folder": self.at})), Err)
            }
            _ => Err(format!("Files has no method “{method}”")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_sorted_as_people_count() {
        let mut names = ["file 10", "File 9", "a", "file 9b", "2", "10"];
        names.sort_by_key(|name| natural(name));
        assert_eq!(names, ["2", "10", "a", "File 9", "file 9b", "file 10"]);
        assert!(is_name("a b.txt") && !is_name("../x") && !is_name("a/b") && !is_name(""));
    }
}
