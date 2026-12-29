//! A project on its way to another computer: all that is committed, and what is not
//! yet, in one file. There it becomes the project, or if that is there already, a
//! copy beside it, so that nothing of what someone does there is touched.

use std::path::{Path, PathBuf};

use super::{Outcome, Repo, run};

const REF: &str = "refs/tive/moving";
/// The same files byte for byte. Git may keep a file with other ends of lines than it has on the disk, and
/// write it with others again, as `core.autocrlf` and the attributes of a project say.
const EXACT: &str = "refs/tive/moving-exact";
/// Nothing is changed on the way in or out. In `info/attributes` this counts more than what a project says.
const AS_IT_IS: &str = "* -text !eol -ident -filter !working-tree-encoding\n";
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

/// How lines end on the disk, for files git takes for texts: `core.autocrlf` and `core.eol`.
type Ends = [(&'static str, String); 2];

/// A git folder for a moment, with the objects of a project but not its settings.
struct Aside {
    folder: PathBuf,
    root: PathBuf,
    objects: PathBuf,
}

impl Aside {
    fn of(repo: &Repo) -> Outcome<Self> {
        let git = PathBuf::from(repo.git(&["rev-parse", "--absolute-git-dir"])?.trim());
        let objects = repo.root.join(repo.git(&["rev-parse", "--git-path", "objects"])?.trim());
        let folder = git.join(format!("tive-aside-{}", uuid::Uuid::new_v4().simple()));
        let aside = Self { folder, root: repo.root.clone(), objects };
        let mut init = vec!["init", "-q", "--bare", "--template="];
        if repo.line(&["rev-parse", "--show-object-format"]).as_deref() == Some("sha256") {
            init.push("--object-format=sha256");
        }
        init.push(aside.folder.to_str().ok_or("the repository has an odd path")?);
        run(&repo.root, &init, &[])?;
        let info = aside.folder.join("info");
        std::fs::create_dir_all(&info).map_err(|error| error.to_string())?;
        std::fs::write(info.join("attributes"), AS_IT_IS).map_err(|error| error.to_string())?;
        Ok(aside)
    }

    fn git(&self, args: &[&str]) -> Outcome<String> {
        let odd = "the repository has an odd path";
        let env = [
            ("GIT_DIR", self.folder.to_str().ok_or(odd)?),
            ("GIT_WORK_TREE", self.root.to_str().ok_or(odd)?),
            ("GIT_OBJECT_DIRECTORY", self.objects.to_str().ok_or(odd)?),
        ];
        Ok(String::from_utf8_lossy(&run(&self.root, args, &env)?).trim().to_owned())
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

impl Repo {
    fn ends(&self) -> Ends {
        let is_on = self.line(&["config", "--type=bool", "--get", "core.autocrlf"]);
        let auto = is_on.or_else(|| self.line(&["config", "--get", "core.autocrlf"])).unwrap_or_default();
        let eol = self.line(&["config", "--get", "core.eol"]).unwrap_or_default().to_lowercase();
        let of_system = if cfg!(windows) { "crlf" } else { "lf" };
        [
            ("core.autocrlf", if auto.is_empty() { "false".into() } else { auto.to_lowercase() }),
            ("core.eol", if matches!(&*eol, "lf" | "crlf") { eol } else { of_system.into() }),
        ]
    }

    /// The files of a tree as they are on the disk, as a commit that also says how lines end here.
    fn exact(&self, tree: &str, upon: &str) -> Outcome<String> {
        let aside = Aside::of(self)?;
        aside.git(&["read-tree", tree])?;
        aside.git(&["add", "-u"])?;
        let exact = aside.git(&["write-tree"])?;
        let ends = self.ends().map(|(name, value)| format!("{name}={value}")).join("\n");
        let made = run(&self.root, &["commit-tree", &exact, "-p", upon, "-m", &ends], &IDENTITY)?;
        Ok(String::from_utf8_lossy(&made).trim().to_owned())
    }

    fn has_exact(&self) -> bool {
        self.line(&["rev-parse", "-q", "--verify", EXACT]).is_some()
    }

    /// Where lines ended differently, git has to know, or it takes every file for changed. Only what
    /// came is told so: in a copy of a project, that project keeps its own settings.
    fn take_ends(&self, is_copy: bool) -> Outcome<()> {
        let said = self.git(&["log", "-1", "--format=%B", EXACT])?;
        let known = ["true", "false", "input", "lf", "crlf"];
        let ours = self.ends();
        let differs = ours.iter().filter_map(|(name, value)| {
            let theirs = said.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('='))?;
            (theirs != value && known.contains(&theirs)).then_some((*name, theirs))
        });
        let differs: Vec<_> = differs.collect();
        if differs.is_empty() {
            return Ok(());
        }
        if is_copy {
            // These two would have to be moved elsewhere first, which is not for us to do.
            let is_odd = self.line(&["config", "--type=bool", "--get", "core.bare"]).as_deref() == Some("true")
                || self.line(&["config", "--get", "core.worktree"]).is_some();
            if is_odd {
                return Ok(());
            }
            self.git(&["config", "extensions.worktreeConfig", "true"])?;
        }
        let place = if is_copy { "--worktree" } else { "--local" };
        differs.iter().try_for_each(|(name, value)| self.git(&["config", place, name, value]).map(drop))
    }

    fn write_exact(&self) -> Outcome<()> {
        let aside = Aside::of(self)?;
        // It has the objects, but not the names of any.
        aside.git(&["read-tree", self.git(&["rev-parse", EXACT])?.trim()])?;
        // Those that are right already are left alone. It says no if there are others.
        aside.git(&["update-index", "-q", "--refresh"]).ok();
        aside.git(&["checkout-index", "-q", "-f", "-a"])?;
        // What git remembers of the files on the disk is out of date.
        self.git(&["read-tree", "HEAD"])?;
        self.git(&["update-index", "-q", "--refresh"]).ok();
        Ok(())
    }

    fn forget_moved(&self) {
        for name in [REF, EXACT] {
            self.git(&["update-ref", "-d", name]).ok();
        }
    }

    /// Writes all of it into a file. The project stays as it is.
    pub fn bundle(&self, to: &Path) -> Outcome<About> {
        self.line(&["rev-parse", "-q", "--verify", "HEAD"]).ok_or("nothing is committed in this project yet")?;
        let tree = self.snapshot()?;
        // Upon the last commit, so that both can be told apart there.
        let args = ["commit-tree", &tree, "-p", "HEAD", "-m", "Not committed yet when it was moved"];
        let commit = String::from_utf8_lossy(&run(&self.root, &args, &IDENTITY)?).trim().to_owned();
        let exact = self.exact(&tree, &commit)?;
        let to = to.to_str().ok_or("an odd path")?;
        let made = self
            .git(&["update-ref", REF, &commit])
            .and_then(|_| self.git(&["update-ref", EXACT, &exact]))
            .and_then(|_| self.git(&["bundle", "create", "-q", to, REF, EXACT]));
        self.forget_moved();
        made?;
        Ok(About {
            branch: self.line(&["symbolic-ref", "-q", "--short", "HEAD"]),
            origin: self.line(&["config", "--get", "remote.origin.url"]),
        })
    }

    fn fetch_moved(&self, bundle: &Path) -> Outcome<()> {
        let from = bundle.to_str().ok_or("an odd path")?;
        self.forget_moved();
        // One of an older Tive has no exact files.
        let has_exact = self.git(&["bundle", "list-heads", from])?.lines().any(|line| line.ends_with(EXACT));
        let refs = [format!("+{REF}:{REF}"), format!("+{EXACT}:{EXACT}")];
        let refs = refs.iter().take(if has_exact { 2 } else { 1 }).map(String::as_str);
        let args: Vec<_> = ["fetch", "-q", "--no-tags", from].into_iter().chain(refs).collect();
        self.git(&args).map(drop)
    }

    /// Files as they were, with what was not committed still so.
    fn unfold(&self) -> Outcome<()> {
        self.git(&["read-tree", "-u", "--reset", REF])?;
        self.git(&["reset", "-q"])?;
        if self.has_exact() {
            self.write_exact()?;
        }
        self.forget_moved();
        Ok(())
    }

    /// Makes the project where nothing is.
    pub fn from_bundle(bundle: &Path, folder: &Path, about: &About) -> Outcome<()> {
        std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        run(folder, &["init", "-q"], &[])?;
        let repo = Self { root: folder.to_owned() };
        repo.fetch_moved(bundle)?;
        if repo.has_exact() {
            repo.take_ends(false)?;
        }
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
            self.forget_moved();
            return Err("the folder there is another project".into());
        }
        Ok(())
    }

    /// Puts what came into this copy of the project, which is new and has nothing of its own.
    pub fn settle(&self) -> Outcome<()> {
        if self.has_exact() {
            self.take_ends(true)?;
        }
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
        assert_eq!(std::fs::read_to_string(copy.join("a.txt")).unwrap(), "changed\n");
        assert_eq!(git(&copy, &["status", "--short"]), status);
        assert_eq!(std::fs::read_to_string(there.join("a.txt")).unwrap(), "someone works here\n");
        assert!(Repo::find(&made("other")).unwrap().takes(&bundle).unwrap_err().contains("another project"));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Whatever git is told about the ends of lines on either computer, and whatever a project says of its files.
    #[test]
    fn every_byte_arrives() {
        let root = std::env::temp_dir().join(format!("tive-moving-{}", uuid::Uuid::new_v4()));
        let files: [(&str, &[u8]); 8] = [
            ("lf.txt", b"one\ntwo\n"),
            ("crlf.txt", b"one\r\ntwo\r\n"),
            ("mixed.txt", b"one\r\ntwo\nthree\r\n"),
            ("binary", b"\0\r\n\xff\n\r"),
            ("run.bat", b"rem ends with lf, against the rule\n"),
            ("run.sh", b"# ends with crlf, against the rule\r\n"),
            ("id.c", b"/* $Id$ */\r\n"),
            (".gitattributes", b"*.bat text eol=crlf\r\n*.sh text eol=lf\r\n*.c ident\n"),
        ];
        let write = |folder: &Path, end: &[u8]| {
            for (name, bytes) in files {
                let end = if name == ".gitattributes" { b"" } else { end };
                std::fs::write(folder.join(name), [bytes, end].concat()).unwrap();
            }
        };
        for (at, (from, to)) in ["false", "true", "input"]
            .into_iter()
            .flat_map(|from| ["false", "true", "input"].map(|to| (from, to)))
            .enumerate()
        {
            let place = |name: &str| root.join(format!("{at}-{name}"));
            let here = place("here");
            std::fs::create_dir_all(&here).unwrap();
            git(&here, &["init", "-q", "-b", "work"]);
            git(&here, &["config", "core.autocrlf", from]);
            write(&here, b"");
            git(&here, &["add", "-A"]);
            git(&here, &["commit", "-qm", "one"]);
            // The other computer has it already, with a setting of its own.
            let known = place("known");
            git(
                &root,
                &["clone", "-q", "-c", &format!("core.autocrlf={to}"), here.to_str().unwrap(), known.to_str().unwrap()],
            );
            for (name, more) in [("clean", &b""[..]), ("changed", b"more\r\nand more\n")] {
                write(&here, more);
                std::fs::write(here.join("new.txt"), b"new\r\nnew\n").unwrap();
                let status = git(&here, &["status", "--short"]);
                let bundle = place(&format!("{name}.bundle"));
                let about = Repo::find(&here).unwrap().bundle(&bundle).unwrap();
                assert_eq!(git(&here, &["status", "--short"]), status, "nothing changes here");
                assert_eq!(git(&here, &["for-each-ref", "refs/tive"]), "");

                let there = place(&format!("{name}-there"));
                Repo::from_bundle(&bundle, &there, &about).unwrap();
                let copy = place(&format!("{name}-copy"));
                let project = Repo::find(&known).unwrap();
                let before = git(&known, &["status", "--short"]);
                project.takes(&bundle).unwrap();
                project.add_worktree(&copy, &format!("tive/{name}")).unwrap();
                Repo::find(&copy).unwrap().settle().unwrap();
                for came in [&there, &copy] {
                    for file in std::fs::read_dir(&here).unwrap().map(|file| file.unwrap().file_name()) {
                        if file != ".git" {
                            let (sent, got) = (std::fs::read(here.join(&file)), std::fs::read(came.join(&file)));
                            assert_eq!(got.unwrap(), sent.unwrap(), "{file:?} from {from} to {to}, {name}, {came:?}");
                        }
                    }
                    assert_eq!(git(came, &["status", "--short"]), status, "from {from} to {to}, {name}, {came:?}");
                    assert_eq!(git(came, &["for-each-ref", "refs/tive"]), "");
                    let inside = PathBuf::from(git(came, &["rev-parse", "--absolute-git-dir"]));
                    let left = std::fs::read_dir(inside).unwrap().map(|file| file.unwrap().file_name());
                    assert!(!left.into_iter().any(|name| name.to_string_lossy().starts_with("tive-")));
                }
                assert_eq!(git(&known, &["config", "core.autocrlf"]), to, "the project there keeps its setting");
                assert_eq!(git(&known, &["status", "--short"]), before);
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_an_older_tive_packed_still_arrives() {
        let root = std::env::temp_dir().join(format!("tive-moving-{}", uuid::Uuid::new_v4()));
        let here = root.join("here");
        std::fs::create_dir_all(&here).unwrap();
        git(&here, &["init", "-q", "-b", "work"]);
        std::fs::write(here.join("a.txt"), "a\n").unwrap();
        git(&here, &["add", "-A"]);
        git(&here, &["commit", "-qm", "one"]);
        let tree = git(&here, &["rev-parse", "HEAD^{tree}"]);
        let commit = git(&here, &["commit-tree", &tree, "-p", "HEAD", "-m", "older"]);
        git(&here, &["update-ref", REF, &commit]);
        let bundle = root.join("it.bundle");
        git(&here, &["bundle", "create", "-q", bundle.to_str().unwrap(), REF]);
        let there = root.join("there");
        let about = About { branch: Some("work".into()), origin: None };
        Repo::from_bundle(&bundle, &there, &about).unwrap();
        assert_eq!(git(&there, &["status", "--short"]), "");
        assert!(there.join("a.txt").is_file());
        std::fs::remove_dir_all(root).unwrap();
    }
}
