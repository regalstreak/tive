//! What was committed, what was put aside, and two versions that do not fit together.

use serde_json::{Value, json};

use super::{EMPTY, Outcome, Repo};

/// Commits told at once.
const PAGE: usize = 50;
/// What git puts into a file where both sides changed it.
const MARKS: [&str; 2] = ["<<<<<<< ", ">>>>>>> "];

/// A commit by its id, which comes from a client and so must not be an option or a path.
fn id(said: &str) -> Outcome<&str> {
    let is_id = (7..=64).contains(&said.len()) && said.chars().all(|c| c.is_ascii_hexdigit());
    if is_id { Ok(said) } else { Err("there is no such commit".into()) }
}

impl Repo {
    /// Commits, latest first, of all or of one file.
    pub fn history(&self, skip: u64, path: Option<&str>) -> Outcome<Value> {
        if !self.has_commits() {
            return Ok(json!({"commits": [], "more": false}));
        }
        let (count, skip) = (format!("-n{}", PAGE + 1), format!("--skip={skip}"));
        let format = "--format=%H%x1f%h%x1f%an%x1f%ae%x1f%at%x1f%D%x1f%s";
        // A project could name a program that checks signatures.
        let mut args = vec!["log", "-z", "--no-show-signature", &count, &skip, format, "--"];
        args.extend(path.map(|path| self.inside(path)).transpose()?);
        let listed = self.git(&args)?;
        let ahead = self.git(&["rev-list", "@{upstream}..HEAD"]).ok();
        let commits = listed.split('\0').filter_map(|line| {
            let mut fields = line.trim_start().splitn(7, '\x1f');
            let mut next = || fields.next();
            let (id, short, by, email) = (next()?, next()?, next()?, next()?);
            let (at, names, title) = (next()?, next()?, next()?);
            let names: Vec<_> = names.split(", ").filter(|name| !name.is_empty()).collect();
            Some(json!({"id": id, "short": short, "by": by, "email": email, "at": at.parse::<i64>().ok()? * 1000, "names": names,
                "title": title, "pushed": ahead.as_ref().map(|ahead| !ahead.contains(id))}))
        });
        let mut commits: Vec<_> = commits.collect();
        let more = commits.len() > PAGE;
        commits.truncate(PAGE);
        Ok(json!({"commits": commits, "more": more}))
    }

    /// The tree before a commit, and after it. Of what was put aside, too.
    fn sides(&self, commit: &str) -> Outcome<(String, String)> {
        let commit = id(commit)?;
        let after = self.line(&["rev-parse", "-q", "--verify", &format!("{commit}^{{tree}}")]);
        let before = self.line(&["rev-parse", "-q", "--verify", &format!("{commit}^1^{{tree}}")]);
        Ok((before.unwrap_or_else(|| EMPTY.into()), after.ok_or("there is no such commit")?))
    }

    /// New files that were put aside are in a commit of their own.
    fn aside_new(&self, commit: &str) -> Option<String> {
        let is_aside = self.line(&["rev-list", "--parents", "-n1", commit])?.split(' ').count() == 4;
        is_aside.then(|| self.line(&["rev-parse", "-q", "--verify", &format!("{commit}^3^{{tree}}")])).flatten()
    }

    /// All that is said in a commit, and its files.
    pub fn commit_files(&self, commit: &str) -> Outcome<Value> {
        let (before, after) = self.sides(commit)?;
        let mut files = self.between(&before, Some(&after))?;
        if let Some(new) = self.aside_new(commit) {
            files.extend(self.between(EMPTY, Some(&new))?);
        }
        let more = super::shortened(&mut files);
        let text = self.git(&["log", "-n1", "--no-show-signature", "--format=%B", commit, "--"])?;
        Ok(json!({"commit": commit, "text": text.trim(), "files": files, "more": more}))
    }

    pub fn commit_diff(&self, commit: &str, path: &str) -> Outcome<String> {
        let path = self.inside(path)?;
        let (before, after) = self.sides(commit)?;
        let new = self.aside_new(commit).filter(|new| self.blob(new, path).is_some());
        let (before, after) = new.map_or((before, after), |new| (EMPTY.to_owned(), new));
        self.git(&[&super::DIFF[..], &["-M", &before, &after, "--", path]].concat())
    }

    /// Takes the last commit back; what was in it is there again, chosen.
    pub fn uncommit(&self) -> Outcome<String> {
        let title = self.line(&["log", "-n1", "--no-show-signature", "--format=%s"]).ok_or("there is no commit")?;
        let is_shared = self.line(&["branch", "-r", "--contains", "HEAD"]).is_some();
        if is_shared {
            return Err("it is pushed already, so others may have it".into());
        }
        if self.unfinished().is_some() {
            return Err("finish what is going on first".into());
        }
        if self.line(&["rev-parse", "-q", "--verify", "HEAD^1"]).is_none() {
            return Err("it is the first one".into());
        }
        self.git(&["reset", "-q", "--soft", "HEAD^1"])?;
        Ok(title)
    }

    // --- putting aside ---

    pub fn stashes(&self) -> Outcome<Vec<Value>> {
        let listed = self.git(&["stash", "list", "-z", "--no-show-signature", "--format=%H%x1f%ct%x1f%gs"])?;
        let one = |line: &str| {
            let mut fields = line.splitn(3, '\x1f');
            let (id, at, title) = (fields.next()?, fields.next()?, fields.next()?);
            // "On main: words", or "WIP on main: 1a2b3c the last commit".
            let (place, words) = title.split_once(": ").unwrap_or(("", title));
            let is_named = place.starts_with("On ");
            let branch = place.rsplit(' ').next().unwrap_or_default();
            Some(json!({"id": id, "at": at.parse::<i64>().ok()? * 1000, "branch": branch,
                "title": if is_named { words } else { "" }}))
        };
        Ok(listed.split('\0').filter_map(one).collect())
    }

    /// Puts all that is not committed aside, new files too.
    pub fn put_aside(&self, title: &str) -> Outcome<()> {
        if self.is_clean()? {
            return Err("there is nothing to put aside".into());
        }
        let mut args = vec!["stash", "push", "-q", "--include-untracked"];
        if !title.trim().is_empty() {
            args.extend(["-m", title]);
        }
        // Git means all by a pattern here, which it would take for a name otherwise.
        super::run(&self.root, &args, &[("GIT_LITERAL_PATHSPECS", "0")]).map(drop)
    }

    /// What git calls it now, as that changes with each that comes or goes.
    fn aside(&self, wanted: &str) -> Outcome<String> {
        let at = self.stashes()?.iter().position(|one| one["id"] == *wanted);
        at.map(|at| format!("stash@{{{at}}}")).ok_or_else(|| "it is not there any more".into())
    }

    pub fn bring_out(&self, wanted: &str) -> Outcome<()> {
        let name = self.aside(wanted)?;
        // With what had been chosen, if that still fits.
        if self.git(&["stash", "pop", "-q", "--index", &name]).is_ok() {
            return Ok(());
        }
        self.git(&["stash", "pop", "-q", &name]).map(drop).map_err(|error| {
            match self.conflicts().is_empty() {
                // It is kept by git until that is solved, and so by us.
                false => {
                    "It is back, but does not fit in some places. It also stays put aside until you remove it".into()
                }
                true => error,
            }
        })
    }

    pub fn drop_aside(&self, wanted: &str) -> Outcome<()> {
        self.git(&["stash", "drop", "-q", &self.aside(wanted)?]).map(drop)
    }

    // --- what does not fit together ---

    /// Files that both sides changed, and nobody has decided about.
    pub fn conflicts(&self) -> Vec<String> {
        let args = [&super::DIFF[..], &["--name-only", "--diff-filter=U", "-z"]].concat();
        let listed = self.git(&args).unwrap_or_default();
        listed.split('\0').filter(|path| !path.is_empty()).map(str::to_owned).collect()
    }

    /// What git is in the middle of.
    pub fn unfinished(&self) -> Option<&'static str> {
        let there = |name: &str| {
            let at = self.line(&["rev-parse", "--git-path", name]);
            at.is_some_and(|at| self.root.join(at).exists())
        };
        let all = [
            ("rebase-merge", "rebase"),
            ("rebase-apply", "rebase"),
            ("MERGE_HEAD", "merge"),
            ("CHERRY_PICK_HEAD", "cherry-pick"),
            ("REVERT_HEAD", "revert"),
        ];
        all.into_iter().find(|(file, _)| there(file)).map(|(_, what)| what)
    }

    /// Nothing counts as solved that still has the marks of git in it.
    pub(super) fn no_marks_left(&self, paths: &[&str]) -> Outcome<()> {
        let is_meant = |file: &String| paths.iter().any(|path| *path == "." || path == file);
        let has_marks = |file: &String| {
            let text = super::contents(&self.root.join(file)).unwrap_or_default();
            MARKS.iter().all(|mark| text.lines().any(|line| line.starts_with(mark)))
        };
        match self.conflicts().into_iter().filter(is_meant).find(has_marks) {
            Some(file) => Err(format!("{file} still has both versions in it")),
            None => Ok(()),
        }
    }

    /// Takes one side of a file whole: ours, or what is being brought in.
    pub fn take_side(&self, path: &str, theirs: bool) -> Outcome<()> {
        let path = self.inside(path)?;
        if !self.conflicts().iter().any(|file| file == path) {
            return Err("it is decided already".into());
        }
        // A rebase puts our commits on top of theirs, so there it is the other way round.
        let is_swapped = self.unfinished() == Some("rebase");
        let stage = if theirs != is_swapped { 3 } else { 2 };
        if self.line(&["rev-parse", "-q", "--verify", &format!(":{stage}:{path}")]).is_none() {
            // That side has deleted it.
            return self.git(&["rm", "-q", "-f", "--", path]).map(drop);
        }
        self.git(&["checkout", "-q", if stage == 3 { "--theirs" } else { "--ours" }, "--", path])?;
        self.git(&["add", "--", path]).map(drop)
    }

    /// Goes on with what git is in the middle of, or gives it up.
    pub fn finish(&self, gives_up: bool) -> Outcome<String> {
        let what = self.unfinished().ok_or("nothing is going on here")?;
        if gives_up {
            self.git(&[what, "--abort"])?;
            return Ok(format!("The {what} was given up; all is as before"));
        }
        self.no_marks_left(&["."])?;
        if let Some(file) = self.conflicts().first() {
            return Err(format!("decide about {file} first"));
        }
        // Without an editor for a message there is already.
        let env = [("GIT_EDITOR", "true")];
        super::run(&self.root, &[what, "--continue"], &env)?;
        Ok(match self.unfinished() {
            Some(_) => format!("The {what} went on to the next commit"),
            None => format!("The {what} is done"),
        })
    }

    /// Brings another branch into this one. What does not fit stays to be decided.
    pub fn bring_in(&self, branch: &str) -> Outcome<String> {
        self.git(&["check-ref-format", "--branch", branch]).map_err(|_| "there is no such branch".to_owned())?;
        if !self.is_clean()? {
            return Err("commit your changes first, or put them aside".into());
        }
        let has = |name: &str| self.line(&["rev-parse", "-q", "--verify", name]).is_some();
        // Theirs, as it is now, if there is one.
        let fetched = self.git(&["fetch", "-q", "origin", branch]).is_ok();
        let there = format!("refs/remotes/origin/{branch}");
        let from = if fetched && has(&there) { there } else { format!("refs/heads/{branch}") };
        if !has(&from) {
            return Err(format!("there is no branch {branch}"));
        }
        match self.git(&["merge", "--no-edit", "-q", &from]) {
            Ok(_) => Ok(format!("{branch} is in this branch")),
            Err(_) if !self.conflicts().is_empty() => {
                Ok(format!("{branch} is in, but {} files do not fit: decide about them", self.conflicts().len()))
            }
            Err(error) => Err(error),
        }
    }

    /// What to ask an agent for.
    pub fn conflict_task(&self) -> Outcome<String> {
        let files = self.conflicts();
        if files.is_empty() {
            return Err("there is nothing to decide".into());
        }
        let what = self.unfinished().unwrap_or("merge");
        Ok(format!(
            "A {what} is not finished, as both sides changed the same places in:\n\n{}\n\nResolve them so that both sides \
             keep what they meant, run the tests, and `git add` each file. Do not commit, and do not abort: tell me what \
             you decided where it was not obvious.",
            files.iter().map(|file| format!("- {file}")).collect::<Vec<_>>().join("\n")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::run;
    use super::super::tests::Scratch;
    use super::*;

    #[test]
    fn commits_are_listed_opened_and_taken_back() {
        let (scratch, repo) = Scratch::new();
        scratch.write("a.txt", "one\n");
        scratch.write("ü b.txt", "new\n");
        repo.commit("second: with\n\nmore words", &[]).unwrap();
        let all = repo.history(0, None).unwrap();
        let titles: Vec<_> = all["commits"].as_array().unwrap().iter().map(|one| one["title"].clone()).collect();
        assert_eq!((titles, &all["more"]), (vec![json!("second: with"), json!("first")], &json!(false)));
        assert_eq!(repo.history(0, Some("gone.txt")).unwrap()["commits"].as_array().unwrap().len(), 1);
        let last = all["commits"][0]["id"].as_str().unwrap();
        let seen = repo.commit_files(last).unwrap();
        assert_eq!((&seen["text"], seen["files"].as_array().unwrap().len()), (&json!("second: with\n\nmore words"), 2));
        assert!(repo.commit_diff(last, "a.txt").unwrap().contains("-two"));
        let first = all["commits"][1]["id"].as_str().unwrap();
        assert_eq!(
            repo.commit_files(first).unwrap()["files"].as_array().unwrap().len(),
            2,
            "the first has none before it"
        );
        for wrong in ["--output=x", "HEAD", "", "1234567"] {
            assert!(repo.commit_files(wrong).is_err(), "{wrong}");
        }
        assert_eq!(repo.uncommit().unwrap(), "second: with");
        assert_eq!(repo.changes(None).unwrap()["files"].as_array().unwrap().len(), 2);
        assert!(repo.uncommit().is_err(), "the first one stays");
    }

    #[test]
    fn what_was_put_aside_comes_back_with_new_files() {
        let (scratch, repo) = Scratch::new();
        assert!(repo.put_aside("").is_err());
        scratch.write("a.txt", "changed\n");
        scratch.write("new.txt", "n\n");
        repo.put_aside("half: done").unwrap();
        assert!(repo.is_clean().unwrap() && scratch.read("new.txt").is_none());
        scratch.write("gone.txt", "other\n");
        repo.put_aside("").unwrap();
        let all = repo.stashes().unwrap();
        assert_eq!(
            (&all[0]["title"], &all[1]["title"], &all[1]["branch"]),
            (&json!(""), &json!("half: done"), &json!("main"))
        );
        let id = all[1]["id"].as_str().unwrap();
        let seen = repo.commit_files(id).unwrap();
        assert_eq!(seen["files"].as_array().unwrap().len(), 2);
        assert!(repo.commit_diff(id, "new.txt").unwrap().contains("+n"));
        repo.bring_out(id).unwrap();
        assert_eq!(
            (scratch.read("a.txt").unwrap(), scratch.read("new.txt").unwrap()),
            ("changed\n".into(), "n\n".into())
        );
        repo.drop_aside(all[0]["id"].as_str().unwrap()).unwrap();
        assert!(repo.stashes().unwrap().is_empty() && repo.bring_out(id).is_err());
    }

    /// `main` and `side` changed the same line, and `side` deleted a file that `main` changed.
    fn apart() -> (Scratch, Repo) {
        let (scratch, repo) = Scratch::new();
        repo.create_branch("side").unwrap();
        scratch.write("a.txt", "one\nside\n");
        std::fs::remove_file(scratch.0.join("gone.txt")).unwrap();
        repo.commit("side", &[]).unwrap();
        run(&scratch.0, &["switch", "-q", "main"], &[]).unwrap();
        scratch.write("a.txt", "one\nmain\n");
        scratch.write("gone.txt", "still here\n");
        repo.commit("main", &[]).unwrap();
        (scratch, repo)
    }

    #[test]
    fn both_versions_are_decided_about_before_it_goes_on() {
        let (scratch, repo) = apart();
        assert!(repo.bring_in("side").unwrap().contains("2 files do not fit"));
        let changes = repo.changes(None).unwrap();
        assert_eq!(changes["unfinished"], "merge");
        let files = changes["files"].as_array().unwrap();
        assert_eq!(files.len(), 2, "each once: {changes}");
        assert!(files.iter().all(|file| file["status"] == "conflict"), "{changes}");
        assert!(repo.conflict_task().unwrap().contains("- a.txt"));
        for tried in
            [repo.stage(Some("a.txt"), None, true), repo.commit("x", &[]).map(drop), repo.finish(false).map(drop)]
        {
            assert!(tried.unwrap_err().contains("both versions"));
        }
        repo.take_side("a.txt", true).unwrap();
        assert_eq!(scratch.read("a.txt").unwrap(), "one\nside\n");
        repo.take_side("gone.txt", true).unwrap();
        assert!(scratch.read("gone.txt").is_none() && repo.take_side("a.txt", false).is_err());
        repo.finish(false).unwrap();
        assert!(repo.unfinished().is_none() && repo.is_clean().unwrap());
    }

    #[test]
    fn ours_is_ours_in_a_rebase_too_and_giving_up_changes_nothing() {
        let (scratch, repo) = apart();
        repo.bring_in("side").unwrap();
        repo.finish(true).unwrap();
        assert_eq!(scratch.read("a.txt").unwrap(), "one\nmain\n");
        run(&scratch.0, &["rebase", "-q", "side"], &[]).unwrap_err();
        assert_eq!(repo.unfinished(), Some("rebase"));
        repo.take_side("a.txt", false).unwrap();
        assert_eq!(scratch.read("a.txt").unwrap(), "one\nmain\n");
        repo.take_side("gone.txt", false).unwrap();
        assert_eq!(scratch.read("gone.txt").unwrap(), "still here\n");
        assert!(repo.finish(false).unwrap().contains("is done"));
        assert!(repo.finish(false).is_err());
    }
}
