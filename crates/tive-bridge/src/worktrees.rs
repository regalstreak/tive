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

/// What takes long to build or fetch and still works in another place. Others
/// hold on to where they were made, such as Python's environments.
const BUILT: [&str; 3] = ["target", "node_modules", "Pods"];

/// Gives a copy what was built in the project, so that it does not start from
/// nothing. The disk holds both once, until one of them changes.
fn share_builds(repo: &Repo, copy: &Path) {
    for folder in repo.ignored_folders() {
        let is_built = folder.file_name().is_some_and(|name| BUILT.iter().any(|built| name == *built));
        let to = copy.join(&folder);
        if is_built && !to.exists() && to.parent().is_some_and(Path::is_dir) {
            clone_folder(&repo.root().join(&folder), &to);
        }
    }
}

/// Only where the disk can share: a real copy could take minutes and fill it.
#[cfg(target_os = "macos")]
fn clone_folder(from: &Path, to: &Path) {
    use std::os::unix::ffi::OsStrExt as _;
    let name = |path: &Path| std::ffi::CString::new(path.as_os_str().as_bytes());
    let (Ok(source), Ok(target)) = (name(from), name(to)) else { return };
    // SAFETY: both are strings that end, and live until it returns.
    if unsafe { libc::clonefile(source.as_ptr(), target.as_ptr(), 0) } != 0 {
        // Half of it is worse than nothing.
        std::fs::remove_dir_all(to).ok();
    }
}

#[cfg(not(target_os = "macos"))]
fn clone_folder(_: &Path, _: &Path) {}

/// Makes a copy of the project at its last commit, under `folder`. This can
/// take a while, so it is no method: the bridge goes on meanwhile.
pub fn create(folder: &Path, project: &Path) -> Result<(PathBuf, Worktree), String> {
    // Git refuses to make two at the same moment, and two could choose the same name.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let repo = Repo::find(project).ok_or("only a git repository can be copied to work in")?;
    let title = repo.root().file_name().unwrap_or_default().to_string_lossy().into_owned();
    std::fs::create_dir_all(folder.join(&title)).map_err(|error| error.to_string())?;
    // Agents say where they are by the real path.
    let parent = crate::config::real(&folder).map_err(|error| error.to_string())?.join(&title);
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
    share_builds(&repo, &copy);
    // The chat may start in a folder further down.
    let inside = crate::config::real(&project).ok();
    let inside = inside.and_then(|project| Some(project.strip_prefix(repo.root()).ok()?.to_owned()));
    let folder = inside.map(|inside| copy.join(inside)).filter(|folder| folder.is_dir()).unwrap_or(copy);
    Ok((folder, Worktree { project: project.to_owned(), branch }))
}

impl Worktrees {
    pub fn load(state: &Path) -> Self {
        let raw = std::fs::read(state.join("worktrees.json")).unwrap_or_default();
        let folder = state.join("worktrees");
        // Agents say where they are by the real path.
        let folder = crate::config::real(&folder).unwrap_or(folder);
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

    /// Removes the folder of a copy. All that was committed there stays on its branch.
    pub fn shelve(&mut self, folder: &Path) -> Result<(), String> {
        let worktree = self.all.get(folder).ok_or("not a copy of a project")?.clone();
        let repo = Repo::find(&worktree.project).ok_or("the project is gone")?;
        if let Some(copy) = Repo::find(folder) {
            repo.remove_folder(copy.root())?;
        }
        self.all.remove(folder);
        self.save()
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
    fn many_copies_are_made_at_once() {
        let root = std::env::temp_dir().join(format!("tive-trees-{}", uuid::Uuid::new_v4()));
        let project = root.join("shop");
        std::fs::create_dir_all(&project).unwrap();
        git(&project, &["init", "-q", "-b", "main"]);
        git(&project, &["commit", "-qm", "first", "--allow-empty"]);
        let made: Vec<_> = std::thread::scope(|scope| {
            let all: Vec<_> = (0..12).map(|_| scope.spawn(|| create(&root.join("copies"), &project))).collect();
            all.into_iter().map(|one| one.join().unwrap().unwrap().0).collect()
        });
        assert_eq!(made.iter().collect::<std::collections::BTreeSet<_>>().len(), 12);
        std::fs::remove_dir_all(root).unwrap();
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
        git(&project, &["config", "core.autocrlf", "false"]);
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
    #[cfg(target_os = "macos")]
    fn a_copy_starts_with_what_was_built() {
        let root = std::env::temp_dir().join(format!("tive-built-{}", uuid::Uuid::new_v4()));
        let project = root.join("shop");
        for folder in ["target/debug", "web/node_modules/a", ".venv/bin", "src"] {
            std::fs::create_dir_all(project.join(folder)).unwrap();
            std::fs::write(project.join(folder).join("x"), "x").unwrap();
        }
        std::fs::write(project.join("web/a.txt"), "a").unwrap();
        std::fs::write(project.join(".gitignore"), "target\nnode_modules\n.venv\n").unwrap();
        git(&project, &["init", "-q", "-b", "main"]);
        git(&project, &["add", "."]);
        git(&project, &["commit", "-qm", "first"]);
        let mut trees = Worktrees::load(&root.join("state"));
        let copy = trees.create(&project).unwrap();
        assert!(copy.join("target/debug/x").exists() && copy.join("web/node_modules/a/x").exists());
        assert!(!copy.join(".venv").exists(), "it only works where it was made");
        std::fs::write(copy.join("target/debug/x"), "other").unwrap();
        assert_eq!(std::fs::read(project.join("target/debug/x")).unwrap(), b"x");
        trees.remove(&copy).unwrap();
        assert!(!copy.exists() && project.join("target/debug/x").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// `TIVE_COPY=/a/project cargo test -p tive-bridge copy_a_real -- --ignored --nocapture`
    #[test]
    #[ignore = "for measuring"]
    fn copy_a_real_project() {
        let project = PathBuf::from(std::env::var("TIVE_COPY").unwrap());
        let started = std::time::Instant::now();
        let (copy, tree) = create(&std::env::temp_dir().join("tive-real"), &project).unwrap();
        println!("COPY {} {} {:?}", copy.display(), tree.branch, started.elapsed());
    }

    #[test]
    fn names_avoid_what_is_taken() {
        assert_ne!(name(|name| name != "warm-willow" && name.len() < 20), "");
    }
}
