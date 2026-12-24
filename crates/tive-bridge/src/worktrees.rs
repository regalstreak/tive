//! Copies of a project for a chat to work in by itself, each on a branch of its
//! own. They live in the bridge's folder, away from the project.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::write_private;
use crate::git::Repo;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Worktree {
    /// The folder the chat would have worked in.
    pub project: PathBuf,
    pub branch: String,
}

/// By the folder of the copy.
#[derive(Default)]
pub struct Worktrees {
    /// Where the copies go.
    folder: PathBuf,
    all: BTreeMap<PathBuf, Worktree>,
}

const FIRST: [&str; 16] = [
    "amber", "brisk", "calm", "clear", "dusky", "early", "fair", "gentle", "keen", "light", "mellow", "north", "quiet",
    "rapid", "still", "warm",
];
const SECOND: [&str; 16] = [
    "birch", "brook", "cedar", "cliff", "cove", "delta", "field", "grove", "harbor", "heron", "maple", "meadow",
    "otter", "reef", "ridge", "willow",
];

/// A name that is easy to say, and not taken.
fn name(taken: impl Fn(&str) -> bool) -> String {
    let random = uuid::Uuid::new_v4().as_u128() as usize;
    let names = (0..FIRST.len() * SECOND.len()).map(|step| {
        let at = random.wrapping_add(step);
        format!("{}-{}", FIRST[at % 16], SECOND[at / 16 % 16])
    });
    let mut names = names.chain(std::iter::once(uuid::Uuid::new_v4().simple().to_string()));
    names.find(|name| !taken(name)).unwrap_or_default()
}

/// Makes a copy of the project at its last commit, under `folder`. This can
/// take a while, so it is no method: the bridge goes on meanwhile.
pub fn create(folder: &Path, project: &Path) -> Result<(PathBuf, Worktree), String> {
    let repo = Repo::find(project).ok_or("only a git repository can be copied to work in")?;
    let title = repo.root().file_name().unwrap_or_default().to_string_lossy().into_owned();
    std::fs::create_dir_all(folder.join(&title)).map_err(|error| error.to_string())?;
    // Agents say where they are by the real path.
    let parent = folder.canonicalize().map_err(|error| error.to_string())?.join(&title);
    let name = name(|name| parent.join(name).exists() || repo.has_branch(&format!("tive/{name}")));
    let (copy, branch) = (parent.join(&name), format!("tive/{name}"));
    repo.add_worktree(&copy, &branch)?;
    // Secrets are not in git, but little works without them.
    for entry in std::fs::read_dir(repo.root()).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with(".env") && !copy.join(&name).exists() && entry.path().is_file() {
            std::fs::copy(entry.path(), copy.join(&name)).ok();
        }
    }
    // The chat may start in a folder further down.
    let inside = project.canonicalize().ok();
    let inside = inside.and_then(|project| Some(project.strip_prefix(repo.root()).ok()?.to_owned()));
    let folder = inside.map(|inside| copy.join(inside)).filter(|folder| folder.is_dir()).unwrap_or(copy);
    Ok((folder, Worktree { project: project.to_owned(), branch }))
}

impl Worktrees {
    pub fn load(state: &Path) -> Self {
        let raw = std::fs::read(state.join("worktrees.json")).unwrap_or_default();
        let folder = state.join("worktrees");
        // Agents say where they are by the real path.
        let folder = folder.canonicalize().unwrap_or(folder);
        Self { folder, all: serde_json::from_slice(&raw).unwrap_or_default() }
    }

    fn save(&self) -> Result<(), String> {
        let body = serde_json::to_vec(&self.all).unwrap_or_default();
        let path = self.folder.with_file_name("worktrees.json");
        write_private(&path, &body).map_err(|error| error.to_string())
    }

    pub fn get(&self, folder: &Path) -> Option<&Worktree> {
        self.all.get(folder)
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn add(&mut self, folder: PathBuf, worktree: Worktree) -> Result<(), String> {
        self.all.insert(folder, worktree);
        self.save()
    }

    #[cfg(test)]
    fn create(&mut self, project: &Path) -> Result<PathBuf, String> {
        let (folder, worktree) = create(&self.folder, project)?;
        self.add(folder.clone(), worktree)?;
        Ok(folder)
    }

    /// Removes a copy. Refuses while it has anything that is nowhere else.
    pub fn remove(&mut self, folder: &Path) -> Result<(), String> {
        let worktree = self.all.get(folder).ok_or("not a copy of a project")?.clone();
        let repo = Repo::find(&worktree.project).ok_or("the project is gone")?;
        if let Some(copy) = Repo::find(folder) {
            repo.remove_worktree(copy.root(), &worktree.branch)?;
        }
        self.all.remove(folder);
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(folder: &Path, args: &[&str]) {
        let identity = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
        assert!(Command::new("git").arg("-C").arg(folder).args(identity).args(args).status().unwrap().success());
    }

    #[test]
    fn a_copy_is_made_merged_and_removed() {
        let root = std::env::temp_dir().join(format!("tive-tree-{}", uuid::Uuid::new_v4()));
        let project = root.join("shop");
        std::fs::create_dir_all(project.join("web")).unwrap();
        std::fs::write(project.join("web/a.txt"), "a\n").unwrap();
        std::fs::write(project.join(".gitignore"), ".env\n").unwrap();
        std::fs::write(project.join(".env"), "KEY=1").unwrap();
        git(&project, &["init", "-q", "-b", "main"]);
        git(&project, &["config", "user.name", "t"]);
        git(&project, &["config", "user.email", "t@t"]);
        git(&project, &["add", "."]);
        git(&project, &["commit", "-qm", "first"]);
        let mut trees = Worktrees::load(&root.join("state"));
        let copy = trees.create(&project.join("web")).unwrap();
        assert!(copy.ends_with("web") && copy.join("a.txt").exists());
        assert!(copy.parent().unwrap().join(".env").exists());
        let known = Worktrees::load(&root.join("state")).get(&copy).unwrap().clone();
        assert_eq!(known.project, project.join("web"));
        assert!(known.branch.starts_with("tive/"));

        std::fs::write(copy.join("b.txt"), "b\n").unwrap();
        assert!(trees.remove(&copy).is_err(), "it has a file that is nowhere else");
        let repo = Repo::find(&copy).unwrap();
        repo.commit("more", &[]).unwrap();
        assert!(trees.remove(&copy).is_err(), "it has a commit that is nowhere else");
        assert_eq!(Repo::find(&project).unwrap().merge(&known.branch).unwrap(), "main");
        assert!(project.join("web/b.txt").exists());
        trees.remove(&copy).unwrap();
        assert!(!copy.exists() && trees.get(&copy).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn names_avoid_what_is_taken() {
        assert_ne!(name(|name| name != "warm-willow" && name.len() < 20), "");
    }
}
