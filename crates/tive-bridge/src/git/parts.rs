//! Choosing what goes into a commit: files, or single lines of one. It is kept in git's own
//! index, so that every other program that knows git sees the same.
//!
//! A line is named by its number and whether it was removed, as the diff against the last
//! commit shows it. What is chosen is read from the index each time and never remembered.

use std::collections::BTreeSet;
use std::io::Write as _;
use std::process::Stdio;

use serde_json::{Value, json};

use super::{DIFF, Outcome, Repo, git};

/// A line: its number, in the old file if it was removed and in the new one otherwise.
type Line = (usize, bool);

/// Lines that were replaced by others, counted from 0.
struct Hunk {
    old: std::ops::Range<usize>,
    new: std::ops::Range<usize>,
}

/// The three states of a file, as blobs: last commit, index, and as it is now.
struct States {
    head: String,
    index: String,
    now: String,
}

/// `@@ -5,2 +6 @@` as ranges. Without lines on a side, git names the line before.
fn hunk(line: &str) -> Option<Hunk> {
    let mut sides = line.strip_prefix("@@ -")?.split(' ');
    let range = |side: &str| {
        let (start, count) = side.split_once(',').unwrap_or((side, "1"));
        let (start, count): (usize, usize) = (start.parse().ok()?, count.parse().ok()?);
        let start = if count == 0 { start } else { start.checked_sub(1)? };
        Some(start..start + count)
    };
    Some(Hunk { old: range(sides.next()?)?, new: range(sides.next()?.strip_prefix('+')?)? })
}

/// The old lines with only those changes in it that were chosen.
fn mixed(old: &[u8], new: &[u8], hunks: &[Hunk], chosen: &BTreeSet<Line>) -> Vec<u8> {
    let lines = |text: &[u8]| text.split_inclusive(|byte| *byte == b'\n').map(<[u8]>::to_vec).collect::<Vec<_>>();
    let (old, new) = (lines(old), lines(new));
    let mut out: Vec<&[u8]> = Vec::new();
    let mut at = 0;
    for hunk in hunks {
        out.extend(old[at..hunk.old.start].iter().map(|line| &**line));
        out.extend(hunk.old.clone().filter(|ix| !chosen.contains(&(ix + 1, true))).map(|ix| &*old[ix]));
        out.extend(hunk.new.clone().filter(|ix| chosen.contains(&(ix + 1, false))).map(|ix| &*new[ix]));
        at = hunk.old.end;
    }
    out.extend(old[at..].iter().map(|line| &**line));
    let mut text = Vec::new();
    for line in out {
        // The last line of one may stand in the middle now.
        if text.last().is_some_and(|byte| *byte != b'\n') {
            text.push(b'\n');
        }
        text.extend_from_slice(line);
    }
    text
}

impl Repo {
    /// Writes something down as a blob.
    fn write_blob(&self, text: &[u8]) -> Outcome<String> {
        let mut child = git(&self.root)
            .args(["hash-object", "-w", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| error.to_string())?;
        let mut stdin = child.stdin.take().ok_or("git takes nothing")?;
        let wrote = stdin.write_all(text);
        drop(stdin);
        let ended = child.wait_with_output().map_err(|error| error.to_string())?;
        wrote.map_err(|error| error.to_string())?;
        Ok(String::from_utf8_lossy(&ended.stdout).trim().to_owned()).filter_empty("git could not keep it")
    }

    fn states(&self, path: &str) -> Outcome<States> {
        let path = self.inside(path)?;
        let empty = || self.write_blob(b"");
        let or_empty = |blob: Option<String>| blob.map_or_else(empty, Ok);
        let file = self.root.join(path);
        let now = match file.symlink_metadata() {
            Ok(meta) if meta.is_file() => self.git(&["hash-object", "-w", "--", path])?.trim().to_owned(),
            Ok(_) => return Err("only whole files of this kind can be chosen".into()),
            Err(_) => empty()?,
        };
        Ok(States { head: or_empty(self.blob(&self.head(), path))?, index: or_empty(self.blob("", path))?, now })
    }

    fn hunks(&self, from: &str, to: &str) -> Outcome<Vec<Hunk>> {
        if from == to {
            return Ok(Vec::new());
        }
        let diff = self.git(&[&DIFF[..], &["-U0", from, to]].concat())?;
        // A line of a file can begin like this as well, but not outside of a hunk.
        let mut left = 0;
        let mut hunks = Vec::new();
        for line in diff.lines() {
            if left > 0 {
                left -= usize::from(!line.starts_with('\\'));
            } else if let Some(hunk) = hunk(line) {
                left = hunk.old.len() + hunk.new.len();
                hunks.push(hunk);
            }
        }
        Ok(hunks)
    }

    fn chosen(&self, states: &States) -> Outcome<BTreeSet<Line>> {
        let all = self.hunks(&states.head, &states.now)?;
        let gone: BTreeSet<_> =
            self.hunks(&states.head, &states.index)?.into_iter().flat_map(|hunk| hunk.old).collect();
        let lacks: BTreeSet<_> =
            self.hunks(&states.index, &states.now)?.into_iter().flat_map(|hunk| hunk.new).collect();
        let removed = all.iter().flat_map(|hunk| hunk.old.clone()).filter(|ix| gone.contains(ix));
        let added = all.iter().flat_map(|hunk| hunk.new.clone()).filter(|ix| !lacks.contains(ix));
        Ok(removed.map(|ix| (ix + 1, true)).chain(added.map(|ix| (ix + 1, false))).collect())
    }

    /// The lines of a file that are chosen, for its diff. None if that cannot be told.
    pub fn staged_lines(&self, path: &str) -> Option<Value> {
        let chosen = self.chosen(&self.states(path).ok()?).ok()?;
        let of = |removed: bool| chosen.iter().filter(|line| line.1 == removed).map(|line| line.0).collect::<Vec<_>>();
        Some(json!({"added": of(false), "removed": of(true)}))
    }

    /// Which files are chosen: all of it, or some.
    pub(super) fn staged(&self) -> Outcome<(BTreeSet<String>, BTreeSet<String>)> {
        let list = |more: &[&str]| {
            let args = [&DIFF[..], &["--no-renames", "--name-only", "-z"], more].concat();
            let listed = self.git(&args)?;
            Ok::<_, String>(listed.split('\0').filter(|path| !path.is_empty()).map(str::to_owned).collect())
        };
        Ok((list(&["--cached", &self.head()])?, list(&[])?))
    }

    /// Chooses a file, or some lines of it, or takes that back. Without a path it is about all.
    pub fn stage(&self, path: Option<&str>, lines: Option<&[Line]>, on: bool) -> Outcome<()> {
        let Some(path) = path else {
            return if on { self.stage_whole(&["."]) } else { self.unstage(&["."]) };
        };
        let path = self.inside(path)?;
        let Some(lines) = lines else {
            let renamed = self.between(&self.head(), None)?.into_iter().find(|file| file["path"] == path);
            let old = renamed.as_ref().and_then(|file| file["oldPath"].as_str());
            let paths: Vec<_> = [Some(path), old].into_iter().flatten().collect();
            return if on { self.stage_whole(&paths) } else { self.unstage(&paths) };
        };
        let states = self.states(path)?;
        let all = self.hunks(&states.head, &states.now)?;
        let lines_of = |range: fn(&Hunk) -> &std::ops::Range<usize>, removed: bool| {
            all.iter().flat_map(move |hunk| range(hunk).clone()).map(move |ix| (ix + 1, removed)).collect::<Vec<_>>()
        };
        let there: BTreeSet<_> =
            [lines_of(|hunk| &hunk.old, true), lines_of(|hunk| &hunk.new, false)].concat().into_iter().collect();
        if lines.iter().any(|line| !there.contains(line)) {
            return Err("the file changed meanwhile; look at it again".into());
        }
        let mut chosen = self.chosen(&states)?;
        for line in lines {
            if on {
                chosen.insert(*line)
            } else {
                chosen.remove(line)
            };
        }
        if chosen == there {
            return self.stage_whole(&[path]);
        }
        if chosen.is_empty() {
            return self.unstage(&[path]);
        }
        let text = |blob: &str| super::run(&self.root, &["cat-file", "blob", blob], &[]);
        let blob = self.write_blob(&mixed(&text(&states.head)?, &text(&states.now)?, &all, &chosen))?;
        let mode = self.mode(path);
        // Also for a file with commas in its name.
        self.git(&["update-index", "--add", "--cacheinfo", &mode, &blob, path]).map(drop)
    }

    fn mode(&self, path: &str) -> String {
        let known = self.line(&["ls-files", "-s", "--", path]).or_else(|| self.line(&["ls-tree", "HEAD", "--", path]));
        if let Some(mode) = known.as_deref().and_then(|line| line.split(' ').next()) {
            return mode.to_owned();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let meta = self.root.join(path).metadata();
            if meta.is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0) {
                return "100755".into();
            }
        }
        "100644".into()
    }

    fn stage_whole(&self, paths: &[&str]) -> Outcome<()> {
        self.no_marks_left(paths)?;
        self.git(&[&["add", "-A", "--"][..], paths].concat()).map(drop)
    }

    fn unstage(&self, paths: &[&str]) -> Outcome<()> {
        match self.has_commits() {
            true => self.git(&[&["reset", "-q", "HEAD", "--"][..], paths].concat()).map(drop),
            false => {
                self.git(&[&["rm", "-r", "-q", "--cached", "--ignore-unmatch", "--"][..], paths].concat()).map(drop)
            }
        }
    }
}

trait FilterEmpty {
    fn filter_empty(self, why: &str) -> Self;
}

impl FilterEmpty for Outcome<String> {
    fn filter_empty(self, why: &str) -> Self {
        self.and_then(|text| if text.is_empty() { Err(why.to_owned()) } else { Ok(text) })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::Scratch;
    use super::*;

    fn of(repo: &Repo, path: &str) -> (Option<String>, Value) {
        let changes = repo.changes(None).unwrap();
        let file = changes["files"].as_array().unwrap().iter().find(|file| file["path"] == path).cloned().unwrap();
        (file["staged"].as_str().map(str::to_owned), repo.staged_lines(path).unwrap())
    }

    #[test]
    fn lines_are_chosen_one_by_one_and_committed_alone() {
        let (scratch, repo) = Scratch::new();
        scratch.write("a.txt", "1\n2\n3\n4\n5\n6\n");
        repo.commit("lines", &[]).unwrap();
        // One replaced, one gone, one new at the end without a line end.
        scratch.write("a.txt", "1\ntwo\n3\n5\n6\n7");
        assert_eq!(of(&repo, "a.txt"), (None, json!({"added": [], "removed": []})));
        repo.stage(Some("a.txt"), Some(&[(2, true), (2, false)]), true).unwrap();
        assert_eq!(of(&repo, "a.txt"), (Some("some".into()), json!({"added": [2], "removed": [2]})));
        repo.stage(Some("a.txt"), Some(&[(6, false)]), true).unwrap();
        assert_eq!(repo.git(&["show", ":a.txt"]).unwrap(), "1\ntwo\n3\n4\n5\n6\n7");
        repo.stage(Some("a.txt"), Some(&[(6, false)]), false).unwrap();
        assert!(repo.stage(Some("a.txt"), Some(&[(1, false)]), true).is_err(), "that line did not change");
        scratch.write("other.txt", "x\n");
        repo.commit_staged("two").unwrap();
        assert_eq!(repo.git(&["show", "HEAD:a.txt"]).unwrap(), "1\ntwo\n3\n4\n5\n6\n");
        // The file itself was never touched.
        assert_eq!(scratch.read("a.txt").unwrap(), "1\ntwo\n3\n5\n6\n7");
        assert!(repo.commit_staged("nothing").unwrap_err().contains("chosen"));
        // All of its lines is all of it.
        repo.stage(Some("a.txt"), Some(&[(4, true), (6, false)]), true).unwrap();
        assert_eq!(of(&repo, "a.txt").0.as_deref(), Some("all"));
        repo.stage(Some("a.txt"), Some(&[(4, true), (6, false)]), false).unwrap();
        assert_eq!(of(&repo, "a.txt").0, None);
    }

    #[test]
    fn new_deleted_and_renamed_files_are_chosen_too() {
        let (scratch, repo) = Scratch::new();
        scratch.write("new, odd.txt", "a\nb\nc\n");
        std::fs::remove_file(scratch.0.join("gone.txt")).unwrap();
        repo.stage(Some("new, odd.txt"), Some(&[(2, false)]), true).unwrap();
        assert_eq!(repo.git(&["show", ":new, odd.txt"]).unwrap(), "b\n");
        assert_eq!(of(&repo, "new, odd.txt").0.as_deref(), Some("some"));
        repo.stage(Some("new, odd.txt"), None, false).unwrap();
        assert_eq!(of(&repo, "new, odd.txt").0, None);
        repo.stage(Some("gone.txt"), None, true).unwrap();
        assert_eq!(of(&repo, "gone.txt").0.as_deref(), Some("all"));
        super::super::run(&scratch.0, &["mv", "a.txt", "b.txt"], &[]).unwrap();
        repo.stage(Some("b.txt"), None, false).unwrap();
        repo.stage(None, None, true).unwrap();
        repo.commit_staged("all").unwrap();
        assert!(repo.is_clean().unwrap());
        assert!(repo.stage(Some("../x"), None, true).is_err());
    }

    #[test]
    fn what_looks_like_a_hunk_is_only_a_line() {
        let (scratch, repo) = Scratch::new();
        scratch.write("a.txt", "@@ -1,1 +1,1 @@\none\ntwo\n@@ -9 +9 @@\n");
        repo.stage(Some("a.txt"), Some(&[(4, false)]), true).unwrap();
        assert_eq!(repo.git(&["show", ":a.txt"]).unwrap(), "one\ntwo\n@@ -9 +9 @@\n");
    }
}
