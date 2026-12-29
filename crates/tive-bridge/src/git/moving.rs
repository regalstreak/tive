//! A project on its way to another computer: all that is committed, and what is not
//! yet, in one file. There it becomes the project, or if that is there already, a
//! copy beside it, so that nothing of what someone does there is touched.

use std::path::Path;

use super::{Outcome, Repo, run};

const REF: &str = "refs/tive/moving";
const IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "Tive"),
    ("GIT_AUTHOR_EMAIL", "tive@localhost"),
    ("GIT_COMMITTER_NAME", "Tive"),
    ("GIT_COMMITTER_EMAIL", "tive@localhost"),
];

/// What a bundle does not say by itself.
#[derive(Debug, PartialEq)]
pub struct About {
    pub branch: Option<String>,
    pub origin: Option<String>,
}

impl Repo {
    /// Writes all of it into a file. The project stays as it is.
    pub fn bundle(&self, to: &Path) -> Outcome<About> {
        self.line(&["rev-parse", "-q", "--verify", "HEAD"]).ok_or("nothing is committed in this project yet")?;
        let tree = self.snapshot()?;
        // Upon the last commit, so that both can be told apart there.
        let args = ["commit-tree", &tree, "-p", "HEAD", "-m", "Not committed yet when it was moved"];
        let commit = String::from_utf8_lossy(&run(&self.root, &args, &IDENTITY)?).trim().to_owned();
        self.git(&["update-ref", REF, &commit])?;
        let made = self.git(&["bundle", "create", "-q", to.to_str().ok_or("an odd path")?, REF]);
        self.git(&["update-ref", "-d", REF]).ok();
        made?;
        Ok(About {
            branch: self.line(&["symbolic-ref", "-q", "--short", "HEAD"]),
            origin: self.line(&["config", "--get", "remote.origin.url"]),
        })
    }

    fn fetch_moved(&self, bundle: &Path) -> Outcome<()> {
        let from = bundle.to_str().ok_or("an odd path")?;
        self.git(&["fetch", "-q", "--no-tags", from, &format!("+{REF}:{REF}")]).map(drop)
    }

    /// Files as they were, with what was not committed still so.
    fn unfold(&self) -> Outcome<()> {
        self.git(&["read-tree", "-u", "--reset", REF])?;
        self.git(&["reset", "-q"])?;
        self.git(&["update-ref", "-d", REF]).map(drop)
    }

    /// Makes the project where nothing is.
    pub fn from_bundle(bundle: &Path, folder: &Path, about: &About) -> Outcome<()> {
        std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        run(folder, &["init", "-q"], &[])?;
        let repo = Self { root: folder.to_owned() };
        repo.fetch_moved(bundle)?;
        let branch = about.branch.as_deref().unwrap_or("main");
        repo.git(&["check-ref-format", "--branch", branch])?;
        repo.git(&["checkout", "-q", "-B", branch, &format!("{REF}^")])?;
        // An address is not a command: git runs those that begin so.
        if let Some(origin) = about.origin.as_deref().filter(|url| !url.contains("::") && !url.starts_with('-')) {
            repo.git(&["remote", "add", "origin", origin])?;
        }
        repo.unfold()
    }

    /// Whether what comes is of the same project; it is in here afterwards.
    pub fn takes(&self, bundle: &Path) -> Outcome<()> {
        self.fetch_moved(bundle)?;
        if self.line(&["merge-base", "HEAD", REF]).is_none() {
            self.git(&["update-ref", "-d", REF]).ok();
            return Err("the folder there is another project".into());
        }
        Ok(())
    }

    /// Puts what came into this copy of the project, which is new and has nothing of its own.
    pub fn settle(&self) -> Outcome<()> {
        self.git(&["reset", "-q", "--hard", &format!("{REF}^")])?;
        self.unfold()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn git(folder: &Path, args: &[&str]) -> String {
        let identity = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
        let ran = std::process::Command::new("git").arg("-C").arg(folder).args(identity).args(args).output().unwrap();
        assert!(ran.status.success(), "{args:?}: {}", String::from_utf8_lossy(&ran.stderr));
        String::from_utf8(ran.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn a_project_arrives_with_what_is_not_committed() {
        let root = std::env::temp_dir().join(format!("tive-moving-{}", uuid::Uuid::new_v4()));
        let made = |name: &str| -> PathBuf {
            let folder = root.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            git(&folder, &["init", "-q", "-b", "work"]);
            git(&folder, &["config", "core.autocrlf", "false"]);
            std::fs::write(folder.join("a.txt"), "a\n").unwrap();
            std::fs::write(folder.join("gone.txt"), "x\n").unwrap();
            git(&folder, &["add", "-A"]);
            git(&folder, &["commit", "-qm", name]);
            folder
        };
        let here = made("here");
        git(&here, &["remote", "add", "origin", "https://example.com/x.git"]);
        std::fs::write(here.join("a.txt"), "changed\n").unwrap();
        std::fs::write(here.join("new.txt"), "new\n").unwrap();
        std::fs::remove_file(here.join("gone.txt")).unwrap();
        let status = git(&here, &["status", "--short"]);
        let bundle = root.join("it.bundle");
        let about = Repo::find(&here).unwrap().bundle(&bundle).unwrap();
        assert_eq!(git(&here, &["status", "--short"]), status, "nothing changes here");
        assert_eq!(git(&here, &["for-each-ref", "refs/tive"]), "");

        let there = root.join("there");
        Repo::from_bundle(&bundle, &there, &about).unwrap();
        assert_eq!(git(&there, &["status", "--short"]), status);
        assert_eq!(git(&there, &["branch", "--show-current"]), "work");
        assert_eq!(git(&there, &["log", "--format=%s"]), "here");
        assert_eq!(git(&there, &["remote", "get-url", "origin"]), "https://example.com/x.git");

        // Where it is already, only a copy of it changes; another project is left alone.
        std::fs::write(there.join("a.txt"), "someone works here\n").unwrap();
        let known = Repo::find(&there).unwrap();
        known.takes(&bundle).unwrap();
        let copy = root.join("copy");
        known.add_worktree(&copy, "tive/copy").unwrap();
        Repo::find(&copy).unwrap().settle().unwrap();
        // Git on Windows ends lines the way of Windows, unless told not to.
        assert_eq!(std::fs::read_to_string(copy.join("a.txt")).unwrap().replace("\r\n", "\n"), "changed\n");
        assert_eq!(git(&copy, &["status", "--short"]), status);
        assert_eq!(std::fs::read_to_string(there.join("a.txt")).unwrap(), "someone works here\n");
        assert!(Repo::find(&made("other")).unwrap().takes(&bundle).unwrap_err().contains("another project"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
