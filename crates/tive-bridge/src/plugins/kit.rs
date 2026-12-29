//! What whoever writes a plugin starts from: the kits, a first one, and some of ours.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};

use super::gallery::{self, Got};
use super::manifest::{Manifest, is_id};

pub const GUIDE: &str = include_str!("GUIDE.md");
const KIT: [(&str, &str); 6] = [
    ("tive.mjs", include_str!("kit/tive.mjs")),
    ("register.mjs", include_str!("kit/register.mjs")),
    ("bun.mjs", include_str!("kit/bun.mjs")),
    ("tive.d.ts", include_str!("kit/tive.d.ts")),
    ("tive.py", include_str!("kit/tive.py")),
    ("GUIDE.md", GUIDE),
];

/// Written with the kits, as anyone could: by id, the files of each.
const OURS: [(&str, &[(&str, &str)]); 7] = [
    (
        "board",
        &[
            ("plugin.json", include_str!("../../../../plugins/board/plugin.json")),
            ("main.ts", include_str!("../../../../plugins/board/main.ts")),
        ],
    ),
    (
        "pulls",
        &[
            ("plugin.json", include_str!("../../../../plugins/pulls/plugin.json")),
            ("main.ts", include_str!("../../../../plugins/pulls/main.ts")),
        ],
    ),
    (
        "database",
        &[
            ("plugin.json", include_str!("../../../../plugins/database/plugin.json")),
            ("main.ts", include_str!("../../../../plugins/database/main.ts")),
        ],
    ),
    (
        "space",
        &[
            ("plugin.json", include_str!("../../../../plugins/space/plugin.json")),
            ("main.py", include_str!("../../../../plugins/space/main.py")),
        ],
    ),
    (
        "canvas",
        &[
            ("plugin.json", include_str!("../../../../plugins/canvas/plugin.json")),
            ("main.ts", include_str!("../../../../plugins/canvas/main.ts")),
        ],
    ),
    (
        "whiteboard",
        &[
            ("plugin.json", include_str!("../../../../plugins/whiteboard/plugin.json")),
            ("main.ts", include_str!("../../../../plugins/whiteboard/main.ts")),
        ],
    ),
    (
        "chess",
        &[
            ("plugin.json", include_str!("../../../../plugins/chess/plugin.json")),
            ("rules.ts", include_str!("../../../../plugins/chess/rules.ts")),
            ("main.ts", include_str!("../../../../plugins/chess/main.ts")),
        ],
    ),
];

fn put(folder: &Path, files: &[(&str, &str)]) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    for (name, text) in files {
        let path = folder.join(name);
        if std::fs::read_to_string(&path).is_ok_and(|there| there == *text) {
            continue;
        }
        std::fs::write(path, text)?;
    }
    Ok(())
}

/// The kits, as they are in this version.
pub fn write(folder: &Path) -> std::io::Result<()> {
    put(folder, &KIT)?;
    // To be read by whoever makes one: whole, and known to work.
    OURS.iter().try_for_each(|(id, files)| put(&folder.join("examples").join(id), files))
}

/// What there is to get, and whether it is there already.
pub fn all(folder: &Path) -> Vec<Value> {
    let ours = OURS.iter().filter_map(|(id, files)| Some((id, Manifest::parse(files.first()?.1, id).ok()?)));
    ours.map(|(id, manifest)| {
        let mut wire = manifest.wire();
        (wire["id"], wire["there"]) = ((*id).into(), folder.join(id).join("plugin.json").is_file().into());
        wire
    })
    .collect()
}

fn ours(id: &str) -> Option<&'static [(&'static str, &'static str)]> {
    OURS.iter().find(|(known, _)| *known == id).map(|(_, files)| *files)
}

/// One of ours as it is in this version, if there is one of that name.
pub fn fresh(id: &str) -> Option<Result<Got>> {
    ours(id).map(|files| gallery::ours(id, files))
}

/// Whether the one that is there is not what this version has.
pub fn is_old(place: &Path, id: &str) -> bool {
    let differs =
        |(name, text): &(&str, &str)| std::fs::read(place.join(name)).ok().as_deref() != Some(text.as_bytes());
    ours(id).is_some_and(|files| files.iter().any(differs))
}

const FIRST: &str = r#"import { serve, ui } from "tive";

// `tive block guide` explains all there is. Save this file, and what is on screen changes.
serve({
  open(view) {
    view.state.count = view.kept ?? 0;
  },
  render(view) {
    return ui.column(
      ui.heading(`Hello from NAME`),
      ui.text(`Pressed ${view.state.count} times`, { tone: "muted" }),
      ui.button("Press me", () => view.keep(++view.state.count), { primary: true }),
    );
  },
  methods: {
    count: (_, { view }) => view?.kept ?? 0,
  },
});
"#;

const FIRST_PYTHON: &str = r#"from tive import serve, ui


# `tive block guide` explains all there is. Save this file, and what is on screen changes.
def press(view):
    view.keep((view.kept or 0) + 1)


def render(view):
    return ui.column(
        ui.heading("Hello from NAME"),
        ui.text(f"Pressed {view.kept or 0} times", tone="muted"),
        ui.button("Press me", lambda: press(view), primary=True),
    )


serve(render=render, methods={"count": lambda params, view: view.kept or 0 if view else 0})
"#;

/// Where one of this name goes, if there is none yet.
fn place_of(folder: &Path, name: &str) -> Result<PathBuf> {
    let id: String =
        name.trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let id = id.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-");
    ensure!(is_id(&id), "it needs a name");
    let place = folder.join(&id);
    ensure!(!place.exists(), "{} is there already", place.display());
    Ok(place)
}

/// One that is a program in a terminal. It needs nothing but the line that starts it.
pub fn new_terminal(folder: &Path, name: &str, line: &str, icon: &str) -> Result<PathBuf> {
    let place = place_of(folder, name)?;
    let icon = if icon.is_empty() { "terminal" } else { icon };
    let manifest = json!({"name": name.trim(), "description": "", "icon": icon, "terminal": line.trim()});
    let manifest = serde_json::to_string_pretty(&manifest)?;
    Manifest::parse(&manifest, "it")?;
    put(&place, &[("plugin.json", &manifest)])?;
    Ok(place)
}

/// A first one to go on from. Says where it is.
pub fn new(folder: &Path, name: &str, python: bool, kit: &Path) -> Result<PathBuf> {
    let place = place_of(folder, name)?;
    let file = if python { "main.py" } else { "main.ts" };
    let manifest = json!({"name": name.trim(), "description": "", "icon": "puzzle", "version": "0.1", "run": file, "may": [],
        "methods": [{"name": "count", "description": "How often it was pressed", "reads": true}]});
    let manifest = serde_json::to_string_pretty(&manifest)?;
    let main =
        if python { FIRST_PYTHON } else { FIRST }.replace("NAME", &name.trim().replace(['`', '"', '\\', '$'], ""));
    // For whoever opens it in an editor: where the kit is, and what it has.
    let paths = if python {
        ("pyrightconfig.json", json!({"extraPaths": [kit]}))
    } else {
        (
            "jsconfig.json",
            json!({"compilerOptions": {"target": "esnext", "module": "nodenext", "strict": false}, "files": ["main.ts", kit.join("tive.d.ts")]}),
        )
    };
    let paths = (paths.0, serde_json::to_string_pretty(&paths.1)?);
    // The one that says it is a plugin goes last, so that nobody finds half of it.
    put(&place, &[(file, &main), (paths.0, &paths.1), ("plugin.json", &manifest)])?;
    Ok(place)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_one_is_whole_and_nothing_is_replaced() {
        let folder = std::env::temp_dir().join(format!("tive-kit-{}", uuid::Uuid::new_v4()));
        let place = new(&folder, "My Bugs!", false, Path::new("/kit")).unwrap();
        assert!(place.ends_with("my-bugs") && Manifest::read(&place).unwrap().name == "My Bugs!");
        assert!(
            new(&folder, "my bugs", true, Path::new("/kit")).is_err()
                && new(&folder, " ! ", true, Path::new("/kit")).is_err()
        );
        assert!(all(&folder).iter().all(|one| one["there"] == false));
        for (id, _) in OURS {
            let got = fresh(id).unwrap().unwrap();
            gallery::install(&got, &folder, None).unwrap();
            assert!(gallery::install(&got, &folder, None).is_err() && !is_old(&folder.join(id), id));
        }
        assert!(all(&folder).iter().all(|one| one["there"] == true));
        std::fs::write(folder.join("board/main.ts"), "older").unwrap();
        assert!(is_old(&folder.join("board"), "board"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
