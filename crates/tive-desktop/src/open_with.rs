//! Who shows a file: Tive itself, a block of one's own, a web page or the program that the computer
//! has for it. The user picks it for one file, or for all that end the same.

use std::path::Path;

use gpui::{Context, Window};
use serde_json::{Value, json};

use crate::palette::{Choice, Item, Kind};
use crate::workspace::Workspace;

/// What a browser shows by itself.
const PAGES: [&str; 5] = ["html", "htm", "xhtml", "svg", "pdf"];

fn ending(path: &str) -> Option<String> {
    let name = path.rsplit(['/', '\\']).next()?;
    let (before, ending) = name.rsplit_once('.')?;
    (!before.is_empty() && !ending.is_empty()).then(|| ending.to_lowercase())
}

/// Ids and names of all that can show it, the usual one first.
fn ways(path: &str, blocks: &[(String, String)], is_here: bool) -> Vec<(String, String)> {
    let mut all = vec![("tive".to_owned(), "Tive".to_owned())];
    all.extend(blocks.iter().cloned());
    let ending = ending(path);
    if ending.is_some_and(|ending| PAGES.contains(&&*ending)) {
        all.push(("browser".into(), "Web page".into()));
    }
    if is_here && !tive_core::kind::is_run(path) {
        all.push(("system".into(), "The program of this computer".into()));
    }
    all
}

impl Workspace {
    /// For the file that is selected or looked at.
    pub fn open_with(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = || self.files.as_ref()?.shown_path();
        match self.selected_path(window, cx).or_else(shown) {
            Some(path) => self.command("open_file", json!({"path": path, "with": "choose"}), cx),
            None => self.show_toast("Choose a file in Files, or select its path in a terminal".into(), cx),
        }
    }

    pub fn ways_to_open(&self, path: &str, blocks: &[(String, String)], cx: &gpui::App) -> Vec<Item> {
        let usual = self.transcript.read(cx).replica.opener(path).unwrap_or("tive").to_owned();
        let ways = ways(path, blocks, self.is_here());
        let item = |(id, name): &(String, String), always: Option<&String>| Item {
            label: always.map_or_else(|| name.clone(), |ending| format!("Always for .{ending}: {name}")),
            detail: String::new(),
            icon: Some(match &**id {
                "tive" => "eye",
                "browser" => "globe",
                "system" => "laptop",
                _ => "puzzle",
            }),
            current: always.is_none() && *id == usual,
            choice: Choice::OpenWith(path.to_owned(), id.clone(), always.is_some()),
        };
        let mut all: Vec<_> = ways.iter().map(|way| item(way, None)).collect();
        if let Some(ending) = ending(path) {
            all.extend(ways.iter().map(|way| item(way, Some(&ending))));
        }
        all
    }

    pub fn opened_with(&mut self, path: &str, with: &str, always: bool, cx: &mut Context<Self>) {
        if let Some(ending) = ending(path).filter(|_| always) {
            self.request(json!({"type": "opener_set", "ext": ending, "plugin": with}), cx);
        }
        self.command("open_file", json!({"path": path, "with": with}), cx);
    }

    /// The bridge said who is to show it, and that is no block of one's own.
    pub fn show_file_elsewhere(&mut self, frame: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let path = frame["path"].as_str().unwrap_or_default();
        match frame["with"].as_str() {
            Some("choose") => {
                let ways = frame["choices"].as_array().into_iter().flatten().filter_map(|way| {
                    Some((way["id"].as_str()?.to_owned(), way["name"].as_str().unwrap_or_default().to_owned()))
                });
                self.show_palette(Kind::OpenWith(path.to_owned(), ways.collect()), window, cx);
            }
            Some("browser") => self.command("page_file", json!({"path": path}), cx),
            // Of another computer, there is nothing here that a program could open.
            Some("system") if self.is_here() && frame["show"] != true => cx.open_with_system(Path::new(path)),
            _ => self.show_file(path, window, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_run_is_never_opened_by_the_system() {
        let ids = |path: &str, here| ways(path, &[], here).into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        assert_eq!(ids("/a/b.csv", true), ["tive", "system"]);
        assert_eq!(ids("/a/b.csv", false), ["tive"]);
        assert_eq!(ids("/a/b.HTML", true), ["tive", "browser", "system"]);
        for path in ["/a/x.command", "/a/x.EXE", "/a/run", "/a/x.app"] {
            assert_eq!(ids(path, true), ["tive"], "{path}");
        }
        assert_eq!((ending("/a.b/c"), ending("/a/.env"), ending("x.tar.gz")), (None, None, Some("gz".into())));
    }
}
