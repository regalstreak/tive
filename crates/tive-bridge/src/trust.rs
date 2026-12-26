//! Which folders the user trusts. A project can bring settings and hooks that git
//! and agents run by themselves, so neither is started in one before.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::config::write_private;

/// What makes a folder a project of its own, with things to run in it.
const OWN: [&str; 9] =
    [".git", ".claude", ".codex", ".opencode", ".cursor", ".gemini", ".github/copilot", ".pi", ".mcp.json"];

pub struct Trust {
    file: PathBuf,
    folders: BTreeSet<PathBuf>,
    /// Given by whoever started the bridge.
    given: Vec<PathBuf>,
    home: PathBuf,
    /// Nothing was ever decided: folders with chats from before count.
    pub is_new: bool,
}

fn real(folder: &Path) -> PathBuf {
    crate::config::real(&folder).unwrap_or_else(|_| folder.to_owned())
}

impl Trust {
    pub fn load(state: &Path) -> Self {
        let file = state.join("trusted.json");
        let stored = std::fs::read(&file).ok();
        let given = std::env::var_os("TIVE_TRUSTED").unwrap_or_default();
        Self {
            is_new: stored.is_none(),
            folders: stored.and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default(),
            given: std::env::split_paths(&given).filter(|path| path.is_absolute()).map(|path| real(&path)).collect(),
            home: real(&std::env::home_dir().unwrap_or_default()),
            file,
        }
    }

    /// A trusted folder, or one further down in it that is no project of its own.
    pub fn has(&self, folder: &Path) -> bool {
        let folder = real(folder);
        if self.given.iter().any(|given| folder.starts_with(given)) {
            return true;
        }
        for (depth, at) in folder.ancestors().enumerate() {
            // Whoever works in their home does not mean everything they have.
            if depth > 0 && self.home.starts_with(at) {
                return false;
            }
            if self.folders.contains(at) {
                return true;
            }
            if OWN.iter().any(|own| at.join(own).symlink_metadata().is_ok()) {
                return false;
            }
        }
        false
    }

    pub fn add<P: AsRef<Path>>(&mut self, folders: impl IntoIterator<Item = P>) -> std::io::Result<()> {
        self.folders.extend(folders.into_iter().map(|folder| real(folder.as_ref())));
        self.is_new = false;
        write_private(&self.file, &serde_json::to_vec(&self.folders)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_inside_a_trusted_folder_are_asked_about() {
        let root = real(&std::env::temp_dir()).join(format!("tive-trust-{}", uuid::Uuid::new_v4()));
        for folder in ["work/app/src", "work/app/.git", "work/plain", "home/work"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let mut trust = Trust::load(&root.join("state"));
        trust.home = root.join("home");
        assert!(trust.is_new && !trust.has(&root.join("work")));
        trust.add([root.join("work"), root.join("home")]).unwrap();
        assert!(trust.has(&root.join("work/plain")));
        assert!(!trust.has(&root.join("work/app")) && !trust.has(&root.join("work/app/src")));
        assert!(trust.has(&root.join("home")) && !trust.has(&root.join("home/work")));
        trust.add([root.join("work/app")]).unwrap();
        let trust = Trust::load(&root.join("state"));
        assert!(!trust.is_new && trust.has(&root.join("work/app/src")));
        std::fs::remove_dir_all(root).unwrap();
    }
}
