//! What agents changed, seen through git.
//!
//! Before and after every turn the bridge records the whole working tree as a
//! git tree, through an index of its own, so neither the user's index nor their
//! branch is touched. That is what "last turn" shows and what undo goes back to.

mod moving;
mod parts;
mod past;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub use moving::About;
use serde_json::{Value, json};

/// Largest diff sent of one file.
const DIFF_CAP: usize = 400 * 1024;
/// An untracked file larger than this is listed, not counted or shown.
const LARGE: u64 = 2 * 1024 * 1024;
/// Files told of at once, and new ones that are read to count their lines. More is a folder
/// that git should leave out, and nothing anybody reads one by one.
const LISTED: usize = 2000;
const COUNTED: usize = 1000;
/// The tree with nothing in it.
const EMPTY: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// Snapshots kept per chat.
const KEPT: usize = 200;

type Outcome<T> = Result<T, String>;

pub struct Repo {
    root: PathBuf,
}

/// Git, for a folder. What it reads there may come from strangers.
pub fn git(folder: &Path) -> Command {
    let mut git = Command::new("git");
    git.arg("-C")
        .arg(folder)
        // Never the user's pager, prompts or signing dialogs in the background.
        .args(["-c", "core.quotepath=off", "-c", "color.ui=never"])
        // Not a program named in the settings of a project, nor a folder that
        // only looks like a repository.
        .args(["-c", "core.fsmonitor=false", "-c", "safe.bareRepository=explicit"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        // A file may be called `*`.
        .env("GIT_LITERAL_PATHSPECS", "1")
        .stdin(Stdio::null());
    for name in crate::config::SECRETS {
        git.env_remove(name);
    }
    git
}

/// `git diff` without the programs a project can name for it.
const DIFF: [&str; 3] = ["diff", "--no-ext-diff", "--no-textconv"];

fn run(root: &Path, args: &[&str], env: &[(&str, &str)]) -> Outcome<Vec<u8>> {
    let output =
        git(root).args(args).envs(env.iter().copied()).output().map_err(|error| format!("cannot run git: {error}"))?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let error = String::from_utf8_lossy(&output.stderr);
    let error = error.lines().filter(|line| !line.starts_with("hint:")).collect::<Vec<_>>().join("\n");
    Err(error.trim().trim_start_matches("fatal: ").trim_start_matches("error: ").to_owned())
}

impl Repo {
    /// The repository a folder is in.
    pub fn find(folder: &Path) -> Option<Self> {
        let root = run(folder, &["rev-parse", "--show-toplevel"], &[]).ok()?;
        Some(Self { root: PathBuf::from(String::from_utf8_lossy(&root).trim()) })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn has_branch(&self, name: &str) -> bool {
        self.line(&["rev-parse", "-q", "--verify", &format!("refs/heads/{name}")]).is_some()
    }

    /// Folders that git leaves out, from the top of the project.
    pub fn ignored_folders(&self) -> Vec<PathBuf> {
        let args = ["ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z"];
        let listed = self.git(&args).unwrap_or_default();
        listed.split('\0').filter_map(|path| path.strip_suffix('/')).map(PathBuf::from).collect()
    }

    pub fn add_worktree(&self, folder: &Path, branch: &str) -> Outcome<()> {
        let folder = folder.to_str().ok_or("the folder has an odd name")?;
        self.git(&["worktree", "add", "-q", "-b", branch, folder]).map(drop)
    }

    /// Removes a worktree and its branch, unless either has something that is
    /// nowhere else.
    pub fn remove_worktree(&self, folder: &Path, branch: &str) -> Outcome<()> {
        let elsewhere =
            ["rev-list", "--count", branch, "--not", &format!("--exclude={branch}"), "--branches", "--remotes"];
        if self.line(&elsewhere).is_some_and(|count| count != "0") {
            return Err(format!("{branch} has commits that are neither merged nor pushed"));
        }
        self.remove_folder(folder)?;
        self.git(&["branch", "-D", "-q", branch]).map(drop)
    }

    /// Removes the folder of a worktree, but not its branch.
    pub fn remove_folder(&self, folder: &Path) -> Outcome<()> {
        let folder = folder.to_str().ok_or("the folder has an odd name")?;
        let removed = self.git(&["worktree", "remove", folder]).map_err(|error| {
            if error.contains("modified or untracked") { "it has changes that are not committed".into() } else { error }
        });
        removed.map(drop)
    }

    pub fn has_commits(&self) -> bool {
        self.line(&["rev-parse", "--verify", "-q", "HEAD"]).is_some()
    }

    pub fn is_clean(&self) -> Outcome<bool> {
        self.git(&["status", "--porcelain"]).map(|out| out.trim().is_empty())
    }

    /// Merges a branch into the one checked out here, whose name it returns. If
    /// they do not fit together, nothing changes.
    pub fn merge(&self, branch: &str) -> Outcome<String> {
        let into = self.line(&["symbolic-ref", "--short", "-q", "HEAD"]).ok_or("the project is not on a branch")?;
        if let Err(error) = self.git(&["merge", "--no-edit", "-q", branch]) {
            let conflicts = self.line(&["diff", "--name-only", "--diff-filter=U"]);
            self.git(&["merge", "--abort"]).ok();
            return Err(match conflicts {
                Some(files) => format!("{into} changed the same lines in {}", files.replace('\n', ", ")),
                None => error,
            });
        }
        Ok(into)
    }

    fn git(&self, args: &[&str]) -> Outcome<String> {
        Ok(String::from_utf8_lossy(&run(&self.root, args, &[])?).into_owned())
    }

    fn line(&self, args: &[&str]) -> Option<String> {
        self.git(args).ok().map(|out| out.trim().to_owned()).filter(|out| !out.is_empty())
    }

    /// `HEAD`, or the empty tree in a repository without commits.
    fn head(&self) -> String {
        self.line(&["rev-parse", "--verify", "-q", "HEAD"]).unwrap_or_else(|| EMPTY.into())
    }

    // --- looking ---

    /// Branch, remote, and the files that differ from the last commit, or from
    /// how the last turn found them.
    pub fn changes(&self, turn: Option<&Turn>) -> Outcome<Value> {
        let mut files = match turn {
            Some(turn) => self.of_turn(turn)?,
            None => self.uncommitted()?,
        };
        if turn.is_none() {
            let (staged, rest) = self.staged()?;
            let conflicts = self.conflicts();
            // One that only the others changed or deleted looks as it was.
            for path in &conflicts {
                if !files.iter().any(|file| file["path"] == **path) {
                    files.push(json!({"path": path, "additions": 0, "deletions": 0, "binary": false}));
                }
            }
            for file in &mut files {
                let path = file["path"].as_str().unwrap_or_default();
                if conflicts.iter().any(|one| one == path) {
                    file["status"] = "conflict".into();
                } else if staged.contains(path) {
                    file["staged"] = if rest.contains(path) { "some" } else { "all" }.into();
                }
            }
        }
        // Of all, before the end is cut off.
        let count = files.iter().filter(|file| !file["staged"].is_null()).count();
        let more = shortened(&mut files);
        let branch = self.line(&["symbolic-ref", "--short", "-q", "HEAD"]);
        let upstream = self.line(&["rev-parse", "--abbrev-ref", "@{upstream}"]);
        let ahead = upstream.as_ref().and_then(|_| self.line(&["rev-list", "--count", "@{upstream}..HEAD"]));
        let remote = self.line(&["remote", "get-url", "origin"]);
        // Commits that are on no other branch here.
        let own = branch.as_ref().and_then(|branch| {
            let exclude = format!("--exclude={branch}");
            self.line(&["rev-list", "--count", "HEAD", "--not", &exclude, "--branches"])?.parse::<u64>().ok()
        });
        Ok(json!({"root": self.root, "branch": branch, "upstream": upstream, "remote": remote,
            "ahead": ahead.and_then(|n| n.parse::<u64>().ok()).unwrap_or(0),
            "defaultBranch": self.default_branch(), "ownCommits": own.unwrap_or(0), "files": files,
            "more": more, "staged": count, "unfinished": self.unfinished()}))
    }

    fn default_branch(&self) -> Option<String> {
        let head = self.line(&["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"]);
        let named = head.and_then(|head| Some(head.strip_prefix("origin/")?.to_owned()));
        named.or_else(|| {
            let exists =
                |name: &&str| self.line(&["rev-parse", "-q", "--verify", &format!("refs/heads/{name}")]).is_some();
            ["main", "master"].iter().find(|name| exists(name)).map(|name| (*name).to_owned())
        })
    }

    /// What a turn changed, without what was taken back since.
    fn of_turn(&self, turn: &Turn) -> Outcome<Vec<Value>> {
        let mut files = self.between(&turn.before, Some(&turn.after))?;
        let now = self.snapshot()?;
        files.retain(|file| {
            let paths = [file["path"].as_str(), file["oldPath"].as_str()];
            paths.into_iter().flatten().any(|path| self.blob(&now, path) != self.blob(&turn.before, path))
        });
        Ok(files)
    }

    fn uncommitted(&self) -> Outcome<Vec<Value>> {
        let mut files = self.between(&self.head(), None)?;
        let untracked = self.git(&["ls-files", "--others", "--exclude-standard", "-z"])?;
        for (at, path) in untracked.split('\0').filter(|path| !path.is_empty()).enumerate() {
            let file = self.root.join(path);
            let text = if at < COUNTED { contents(&file) } else { Some(String::new()) };
            files.push(json!({"path": path, "status": "added", "deletions": 0, "binary": text.is_none(),
                "additions": text.map_or(0, |text| text.lines().count())}));
        }
        files.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
        Ok(files)
    }

    /// Files that differ between two trees, or a tree and the working copy.
    fn between(&self, from: &str, to: Option<&str>) -> Outcome<Vec<Value>> {
        let range: Vec<_> = [Some(from), to].into_iter().flatten().collect();
        let list = |what: &str| self.git(&[&DIFF[..], &["-M", "-z", what], &range, &["--"]].concat());
        let (names, numbers) = (list("--name-status")?, list("--numstat")?);
        let mut files = Vec::new();
        let mut names = names.split('\0');
        while let Some(status) = names.next().filter(|status| !status.is_empty()) {
            let first = names.next().unwrap_or_default();
            let (status, old, path) = match status.chars().next() {
                Some('R' | 'C') => ("renamed", Some(first), names.next().unwrap_or_default()),
                Some('A') => ("added", None, first),
                Some('D') => ("deleted", None, first),
                _ => ("changed", None, first),
            };
            files.push(json!({"path": path, "oldPath": old, "status": status}));
        }
        // "1\t2\tpath", or for a rename "1\t2\t" followed by both paths.
        let mut numbers = numbers.split('\0').filter(|entry| !entry.is_empty());
        for file in &mut files {
            let Some(entry) = numbers.next() else { break };
            let mut fields = entry.splitn(3, '\t');
            let (added, removed) = (fields.next().unwrap_or("-"), fields.next().unwrap_or("-"));
            if fields.next().is_none_or(str::is_empty) {
                numbers.nth(1);
            }
            file["binary"] = (added == "-").into();
            file["additions"] = added.parse::<u64>().unwrap_or(0).into();
            file["deletions"] = removed.parse::<u64>().unwrap_or(0).into();
        }
        Ok(files)
    }

    /// The unified diff of one file.
    pub fn diff(&self, path: &str, turn: Option<&Turn>) -> Outcome<String> {
        let path = self.inside(path)?;
        let diff = match turn {
            Some(turn) => self.git(&[&DIFF[..], &["-M", &turn.before, &turn.after, "--", path]].concat())?,
            None => {
                let tracked = self.line(&["ls-files", "--", path]).is_some() || !self.root.join(path).exists();
                match tracked {
                    true => self.git(&[&DIFF[..], &["-M", &self.head(), "--", path]].concat())?,
                    // Git would follow a link to wherever it leads.
                    false => {
                        let text = contents(&self.root.join(path)).ok_or("too large, or not text")?;
                        let count = text.lines().count();
                        let lines: String = text.lines().map(|line| format!("+{line}\n")).collect();
                        format!("--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{count} @@\n{lines}")
                    }
                }
            }
        };
        Ok(crate::transcript::cap(&diff, DIFF_CAP))
    }

    /// Paths come from a client, and must not lead out of the repository.
    fn inside<'a>(&self, path: &'a str) -> Outcome<&'a str> {
        let is_plain = Path::new(path).components().all(|part| matches!(part, std::path::Component::Normal(_)));
        if path.is_empty() || !is_plain { Err("not a file of this project".into()) } else { Ok(path) }
    }

    // --- snapshots ---

    /// The working tree as it is, as a tree object.
    pub fn snapshot(&self) -> Outcome<String> {
        let git = PathBuf::from(self.git(&["rev-parse", "--absolute-git-dir"])?.trim());
        let index = git.join(format!("tive-index-{}", uuid::Uuid::new_v4().simple()));
        // Starting from the real one, only files that changed are read.
        std::fs::copy(git.join("index"), &index).ok();
        let env = [("GIT_INDEX_FILE", index.to_str().ok_or("the repository has an odd path")?)];
        let tree = run(&self.root, &["add", "-A", "--", "."], &env)
            .and_then(|_| run(&self.root, &["write-tree"], &env))
            .map(|tree| String::from_utf8_lossy(&tree).trim().to_owned());
        std::fs::remove_file(&index).ok();
        std::fs::remove_file(index.with_extension("lock")).ok();
        tree
    }

    /// Keeps git from cleaning up the trees of a turn, with the number of the
    /// prompt it began with.
    pub fn keep(&self, sid: &str, turn: &Turn, at: usize) -> Outcome<()> {
        let note = format!("{SNAPSHOT}{at}");
        let identity = [
            ("GIT_AUTHOR_NAME", "Tive"),
            ("GIT_AUTHOR_EMAIL", "tive@localhost"),
            ("GIT_COMMITTER_NAME", "Tive"),
            ("GIT_COMMITTER_EMAIL", "tive@localhost"),
        ];
        let commit = |tree: &str, parent: Option<&str>| {
            let parent: Vec<_> = parent.iter().flat_map(|parent| ["-p", parent]).collect();
            let args = [&["commit-tree", tree, "-m", &note][..], &parent].concat();
            run(&self.root, &args, &identity).map(|commit| String::from_utf8_lossy(&commit).trim().to_owned())
        };
        let before = commit(&turn.before, None)?;
        let after = commit(&turn.after, Some(&before))?;
        let prefix = format!("refs/tive/{sid}/");
        self.git(&["update-ref", &format!("{prefix}{:013}", crate::now_ms()), &after])?;
        let all = self.git(&["for-each-ref", "--format=%(refname)", &prefix])?;
        let all: Vec<_> = all.lines().collect();
        for old in &all[..all.len().saturating_sub(KEPT)] {
            self.git(&["update-ref", "-d", old])?;
        }
        Ok(())
    }

    /// The latest turn of a chat that changed anything.
    pub fn last_turn(&self, sid: &str) -> Option<Turn> {
        let latest = ["for-each-ref", "--sort=-refname", "--count=1", "--format=%(objectname)"];
        let after = self.line(&[&latest[..], &[&format!("refs/tive/{sid}/")]].concat())?;
        let tree = |commit: &str| self.line(&["rev-parse", &format!("{commit}^{{tree}}")]);
        Some(Turn { before: tree(&format!("{after}^"))?, after: tree(&after)? })
    }

    /// The turns from a prompt on that changed anything, latest first: the name
    /// they are kept by, their commit, and what they did.
    fn turns_since(&self, sid: &str, at: usize) -> Outcome<Vec<(String, String, Turn)>> {
        let format = "--format=%(refname) %(objectname) %(contents:subject)";
        let all = self.git(&["for-each-ref", "--sort=-refname", format, &format!("refs/tive/{sid}/")])?;
        let turns = all.lines().filter_map(|line| {
            let mut words = line.splitn(3, ' ');
            let (name, commit, note) = (words.next()?, words.next()?, words.next()?);
            note.strip_prefix(SNAPSHOT)?.parse().ok().filter(|began: &usize| *began >= at)?;
            let tree = |commit: &str| self.line(&["rev-parse", &format!("{commit}^{{tree}}")]);
            let turn = Turn { before: tree(&format!("{commit}^"))?, after: tree(commit)? };
            Some((name.to_owned(), commit.to_owned(), turn))
        });
        Ok(turns.collect())
    }

    /// The files that going back to a prompt would change, and those it would
    /// leave alone, as they changed since.
    pub fn changed_since(&self, sid: &str, at: usize) -> Outcome<(Vec<String>, Vec<String>)> {
        let now = self.snapshot()?;
        let (mut files, mut left) = (Vec::new(), Vec::new());
        for (.., turn) in self.turns_since(sid, at)? {
            for file in self.between(&turn.before, Some(&turn.after))? {
                for path in [file["path"].as_str(), file["oldPath"].as_str()].into_iter().flatten().map(str::to_owned) {
                    // The latest turn that changed it says how it should be.
                    if files.contains(&path) || left.contains(&path) {
                        continue;
                    }
                    let is_same = self.blob(&now, &path) == self.blob(&turn.after, &path);
                    if is_same { files.push(path) } else { left.push(path) }
                }
            }
        }
        Ok((files, left))
    }

    /// Takes back what the turns from a prompt on did to files.
    pub fn undo_since(&self, sid: &str, at: usize) -> Outcome<WentBack> {
        let before = self.snapshot()?;
        let turns = self.turns_since(sid, at)?;
        let mut left: Vec<String> = Vec::new();
        for (.., turn) in &turns {
            left.extend(self.undo(turn, None)?);
        }
        left.sort();
        left.dedup();
        let after = self.snapshot()?;
        let count = self.between(&before, Some(&after))?.len();
        // They are not there to be taken back once more.
        let turns: Vec<_> = turns.into_iter().map(|(name, commit, _)| (name, commit)).collect();
        // Both states have to last until it is certain that nobody wants them.
        self.keep(&format!("{sid}-back"), &Turn { before: before.clone(), after: after.clone() }, at)?;
        for (name, _) in &turns {
            self.git(&["update-ref", "-d", name])?;
        }
        Ok(WentBack { turn: Turn { before, after }, turns, left, count })
    }

    /// The other way round.
    pub fn bring_back(&self, sid: &str, files: WentBack) -> Outcome<WentBack> {
        let left = self.undo(&files.turn, None)?;
        for (name, commit) in &files.turns {
            self.git(&["update-ref", name, commit])?;
        }
        crate::log!("{sid}: brought back {} files, left {}", files.count, left.len());
        Ok(WentBack { left, ..files })
    }

    /// Files, lines added and lines removed since the last commit.
    pub fn totals(&self) -> Outcome<Value> {
        let files = self.uncommitted()?;
        let sum = |key: &str| files.iter().filter_map(|file| file[key].as_u64()).sum::<u64>();
        Ok(json!({"files": files.len(), "additions": sum("additions"), "deletions": sum("deletions")}))
    }

    /// Puts files back as they were before a turn. A file that changed since is
    /// left alone and named in the answer.
    pub fn undo(&self, turn: &Turn, only: Option<&str>) -> Outcome<Vec<String>> {
        let now = self.snapshot()?;
        let mut left = Vec::new();
        for file in self.between(&turn.before, Some(&turn.after))? {
            let paths = [file["path"].as_str(), file["oldPath"].as_str()];
            if only.is_some_and(|only| !paths.contains(&Some(only))) {
                continue;
            }
            for path in paths.into_iter().flatten() {
                if self.blob(&now, path) != self.blob(&turn.after, path) {
                    left.push(path.to_owned());
                    continue;
                }
                self.restore(&turn.before, path)?;
            }
        }
        Ok(left)
    }

    /// Puts one file back as it was committed.
    pub fn discard(&self, path: &str) -> Outcome<()> {
        let path = self.inside(path)?;
        let renamed = self.between(&self.head(), None)?.into_iter().find(|file| file["path"] == path);
        if let Some(old) = renamed.as_ref().and_then(|file| file["oldPath"].as_str()) {
            self.restore(&self.head(), old)?;
        }
        self.restore(&self.head(), path)
    }

    fn blob(&self, tree: &str, path: &str) -> Option<String> {
        self.line(&["rev-parse", "-q", "--verify", &format!("{tree}:{path}")])
    }

    fn restore(&self, tree: &str, path: &str) -> Outcome<()> {
        if self.blob(tree, path).is_some() {
            self.git(&["restore", &format!("--source={tree}"), "--worktree", "--", path])?;
            return Ok(());
        }
        // It was not there.
        let file = self.root.join(self.inside(path)?);
        std::fs::remove_file(&file).map_err(|error| format!("{path}: {error}"))?;
        // And neither were folders made only for it.
        let mut folder = file.parent();
        while let Some(empty) = folder.filter(|folder| *folder != self.root && std::fs::remove_dir(folder).is_ok()) {
            folder = empty.parent();
        }
        Ok(())
    }

    // --- sharing ---

    /// Commits everything, or only `paths`.
    pub fn commit(&self, message: &str, paths: &[String]) -> Outcome<String> {
        if message.trim().is_empty() {
            return Err("write a message first".into());
        }
        for path in paths {
            self.inside(path)?;
        }
        if self.unfinished().is_some() {
            // Git takes only all of it then.
            self.stage(None, None, true)?;
            return self.commit_staged(message);
        }
        let paths: Vec<_> = if paths.is_empty() { vec!["."] } else { paths.iter().map(String::as_str).collect() };
        self.git(&[&["add", "-A", "--"][..], &paths].concat())?;
        self.git(&[&["commit", "-m", message, "--"][..], &paths].concat())?;
        self.git(&["rev-parse", "--short", "HEAD"]).map(|commit| commit.trim().to_owned())
    }

    /// Commits what was chosen, and leaves the rest.
    pub fn commit_staged(&self, message: &str) -> Outcome<String> {
        if message.trim().is_empty() {
            return Err("write a message first".into());
        }
        if let Some(file) = self.conflicts().first() {
            return Err(format!("decide about {file} first"));
        }
        if self.staged()?.0.is_empty() && self.unfinished().is_none() {
            return Err("nothing is chosen".into());
        }
        self.git(&["commit", "-q", "-m", message])?;
        self.git(&["rev-parse", "--short", "HEAD"]).map(|commit| commit.trim().to_owned())
    }

    pub fn create_branch(&self, name: &str) -> Outcome<()> {
        self.git(&["check-ref-format", "--branch", name]).map_err(|_| "that is not a name for a branch".to_owned())?;
        self.git(&["switch", "-c", name]).map(drop)
    }

    pub fn push(&self) -> Outcome<()> {
        let branch = self.line(&["symbolic-ref", "--short", "-q", "HEAD"]).ok_or("not on a branch")?;
        self.git(&["push", "-u", "origin", &branch]).map(drop)
    }

    /// Opens a pull request with the GitHub CLI and returns its address, or
    /// that of the one there already is.
    pub fn pull_request(&self, title: &str, body: &str) -> Outcome<String> {
        let gh = |args: &[&str]| crate::pulls::gh(&self.root, args);
        if let Ok(url) = gh(&["pr", "view", "--json", "url,state", "-q", "select(.state==\"OPEN\").url"])
            && !url.is_empty()
        {
            return Ok(url);
        }
        let made = gh(&["pr", "create", "--title", title, "--body", body])?;
        made.lines().rfind(|line| line.starts_with("http")).map(str::to_owned).ok_or(made)
    }
}

/// The text of a file that git does not know yet, or where a link leads. Never
/// what is behind the link, which could be anything and without end.
fn contents(file: &Path) -> Option<String> {
    let meta = file.symlink_metadata().ok()?;
    if meta.is_symlink() {
        return Some(std::fs::read_link(file).ok()?.to_string_lossy().into_owned());
    }
    (meta.is_file() && meta.len() <= LARGE).then(|| std::fs::read_to_string(file).ok()).flatten()
}

/// Leaves out what is too much to tell, and says how many that were.
fn shortened(files: &mut Vec<Value>) -> usize {
    let more = files.len().saturating_sub(LISTED);
    files.truncate(LISTED);
    more
}

/// Before the number of the prompt that a turn began with.
const SNAPSHOT: &str = "Tive snapshot ";

/// Files that were put back, and how to have them again.
#[derive(Clone, Debug)]
pub struct WentBack {
    turn: Turn,
    /// Name and commit of the turns that were undone.
    turns: Vec<(String, String)>,
    /// Changed since, and so left alone.
    pub left: Vec<String>,
    pub count: usize,
}

/// The working tree before and after a turn.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Turn {
    pub before: String,
    pub after: String,
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub struct Scratch(pub PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    impl Scratch {
        pub fn new() -> (Self, Repo) {
            let folder = std::env::temp_dir().join(format!("tive-git-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&folder).unwrap();
            run(&folder, &["init", "-q", "-b", "main"], &[]).unwrap();
            for (key, value) in
                [("user.name", "t"), ("user.email", "t@t"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")]
            {
                run(&folder, &["config", key, value], &[]).unwrap();
            }
            let scratch = Self(folder);
            scratch.write("a.txt", "one\ntwo\n");
            scratch.write("gone.txt", "bye\n");
            let repo = Repo::find(&scratch.0).unwrap();
            repo.commit("first", &[]).unwrap();
            (scratch, repo)
        }

        pub fn write(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        pub fn read(&self, path: &str) -> Option<String> {
            std::fs::read_to_string(self.0.join(path)).ok()
        }
    }

    fn summary(files: &Value) -> Vec<(String, String, u64, u64)> {
        let files = files["files"].as_array().unwrap().iter();
        let text = |file: &Value, key: &str| file[key].as_str().unwrap().to_owned();
        let number = |file: &Value, key: &str| file[key].as_u64().unwrap();
        files.map(|f| (text(f, "path"), text(f, "status"), number(f, "additions"), number(f, "deletions"))).collect()
    }

    fn row(path: &str, status: &str, added: u64, removed: u64) -> (String, String, u64, u64) {
        (path.into(), status.into(), added, removed)
    }

    #[test]
    fn lists_every_kind_of_change() {
        let (scratch, repo) = Scratch::new();
        scratch.write("a.txt", "one\n2\nthree\n");
        scratch.write("dir/new file.txt", "x\ny\n");
        std::fs::remove_file(scratch.0.join("gone.txt")).unwrap();
        let changes = repo.changes(None).unwrap();
        assert_eq!(changes["branch"], "main");
        assert_eq!(
            summary(&changes),
            [row("a.txt", "changed", 2, 1), row("dir/new file.txt", "added", 2, 0), row("gone.txt", "deleted", 0, 1)]
        );
        assert!(repo.diff("a.txt", None).unwrap().contains("-two\n+2\n+three"));
        assert!(repo.diff("dir/new file.txt", None).unwrap().contains("+x\n+y"));
        assert!(repo.diff("gone.txt", None).unwrap().contains("-bye"));
        assert!(repo.diff("../secret", None).is_err());
        // Looking changed nothing.
        assert_eq!(repo.git(&["diff", "--cached", "--name-only"]).unwrap(), "");
    }

    #[test]
    fn a_turn_is_seen_and_undone_by_itself() {
        let (scratch, repo) = Scratch::new();
        // The user's own work, from before.
        scratch.write("mine.txt", "mine\n");
        let before = repo.snapshot().unwrap();
        scratch.write("a.txt", "one\n");
        scratch.write("new/deep.txt", "n\n");
        std::fs::remove_file(scratch.0.join("gone.txt")).unwrap();
        let turn = Turn { before, after: repo.snapshot().unwrap() };
        repo.keep("chat", &turn, 0).unwrap();
        run(&scratch.0, &["gc", "-q", "--prune=now"], &[]).unwrap();
        let seen = summary(&repo.changes(Some(&turn)).unwrap());
        assert_eq!(
            seen,
            [row("a.txt", "changed", 0, 1), row("gone.txt", "deleted", 0, 1), row("new/deep.txt", "added", 1, 0)]
        );
        // Changed since, so not ours to take back.
        scratch.write("a.txt", "one\nedited later\n");
        assert_eq!(repo.undo(&turn, None).unwrap(), ["a.txt"]);
        assert_eq!(scratch.read("a.txt").unwrap(), "one\nedited later\n");
        assert_eq!(scratch.read("gone.txt").unwrap(), "bye\n");
        assert_eq!(scratch.read("mine.txt").unwrap(), "mine\n");
        assert!(!scratch.0.join("new").exists());
        // What is back as it was is no longer listed.
        assert_eq!(summary(&repo.changes(Some(&turn)).unwrap()), [row("a.txt", "changed", 0, 1)]);
    }

    #[test]
    fn renames_and_discarding() {
        let (scratch, repo) = Scratch::new();
        run(&scratch.0, &["mv", "a.txt", "b.txt"], &[]).unwrap();
        let changes = repo.changes(None).unwrap();
        assert_eq!(summary(&changes), [row("b.txt", "renamed", 0, 0)]);
        assert_eq!(changes["files"][0]["oldPath"], "a.txt");
        repo.discard("b.txt").unwrap();
        assert_eq!((scratch.read("a.txt").as_deref(), scratch.read("b.txt")), (Some("one\ntwo\n"), None));
        scratch.write("fresh.txt", "f");
        repo.discard("fresh.txt").unwrap();
        assert_eq!(scratch.read("fresh.txt"), None);
    }

    #[test]
    fn commits_all_or_some_and_pushes() {
        let (scratch, repo) = Scratch::new();
        let remote = Scratch(std::env::temp_dir().join(format!("tive-remote-{}", uuid::Uuid::new_v4())));
        std::fs::create_dir_all(&remote.0).unwrap();
        run(&remote.0, &["init", "-q", "--bare"], &[]).unwrap();
        run(&scratch.0, &["remote", "add", "origin", remote.0.to_str().unwrap()], &[]).unwrap();
        scratch.write("a.txt", "1\n");
        scratch.write("c.txt", "c\n");
        assert!(repo.commit(" ", &[]).is_err());
        repo.commit("only c", &["c.txt".into()]).unwrap();
        assert_eq!(summary(&repo.changes(None).unwrap()), [row("a.txt", "changed", 1, 2)]);
        repo.create_branch("feat/x").unwrap();
        assert!(repo.create_branch("no good").is_err());
        repo.push().unwrap();
        repo.commit("rest", &[]).unwrap();
        let changes = repo.changes(None).unwrap();
        assert_eq!((&changes["branch"], &changes["ahead"]), (&json!("feat/x"), &json!(1)));
        assert_eq!(summary(&changes), []);
    }

    #[cfg(unix)]
    #[test]
    fn nothing_a_project_brings_is_run_or_followed() {
        let (scratch, repo) = Scratch::new();
        let ran = scratch.0.with_extension("ran");
        let program = format!("touch {}; false", ran.display());
        for key in ["core.fsmonitor", "diff.external", "diff.x.textconv", "diff.x.command"] {
            run(&scratch.0, &["config", key, &program], &[]).unwrap();
        }
        scratch.write(".gitattributes", "* diff=x\n");
        scratch.write("a.txt", "changed\n");
        std::os::unix::fs::symlink("/dev/zero", scratch.0.join("endless")).unwrap();
        repo.changes(None).unwrap();
        repo.diff("a.txt", None).unwrap();
        assert!(repo.diff("endless", None).unwrap().ends_with("+/dev/zero\n"));
        repo.snapshot().unwrap();
        assert!(!ran.exists());
        // A name that means every file, were it a pattern.
        std::fs::remove_file(scratch.0.join(".gitattributes")).unwrap();
        scratch.write(":(glob)**", "x");
        repo.discard(":(glob)**").unwrap();
        assert_eq!(scratch.read("a.txt").unwrap(), "changed\n");
        // One that git takes for a repository, with settings of its own.
        let hidden = scratch.0.join("sub");
        run(&scratch.0, &["init", "-q", "--bare", hidden.to_str().unwrap()], &[]).unwrap();
        let settings = format!(
            "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tworktree = {}\n\tfsmonitor = {program:?}\n",
            scratch.0.display()
        );
        std::fs::write(hidden.join("config"), settings).unwrap();
        crate::files::entries(&scratch.0, "sub", true).unwrap();
        crate::files::find(&hidden, "a", true);
        assert!(!ran.exists());
    }

    #[test]
    fn works_before_the_first_commit() {
        let folder = Scratch(std::env::temp_dir().join(format!("tive-git-{}", uuid::Uuid::new_v4())));
        std::fs::create_dir_all(&folder.0).unwrap();
        assert!(Repo::find(&folder.0).is_none());
        run(&folder.0, &["init", "-q"], &[]).unwrap();
        folder.write("x", "1\n");
        let repo = Repo::find(&folder.0).unwrap();
        assert_eq!(summary(&repo.changes(None).unwrap()), [row("x", "added", 1, 0)]);
        repo.snapshot().unwrap();
    }
}
