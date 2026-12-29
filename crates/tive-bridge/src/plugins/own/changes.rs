//! What Files does to files: each step can be taken back, and copying says how
//! far it is and can be stopped. Nothing is ever put over something else.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Copied by hand from here on, so that it can be stopped on the way.
const LARGE: u64 = 32 << 20;

/// Something that was done.
#[derive(Debug)]
pub enum Step {
    /// From where to where each went, by moving or by a new name.
    Moved(Vec<(PathBuf, PathBuf)>),
    /// These are new.
    Copied(Vec<PathBuf>),
    MadeFolder(PathBuf),
    Trashed(Trashed),
}

/// Where something was, and what the system needs to find it again.
#[derive(Debug)]
pub struct Trashed {
    from: PathBuf,
    #[cfg(target_os = "macos")]
    at: PathBuf,
}

fn named(path: &Path) -> String {
    path.file_name().map(|name| format!("“{}”", name.to_string_lossy())).unwrap_or_default()
}

impl Step {
    /// For the button that takes it back.
    pub fn says(&self) -> String {
        let count = |paths: usize, first: &Path| if paths == 1 { named(first) } else { format!("{paths} files") };
        match self {
            Step::Moved(all) if all.len() == 1 && all[0].0.parent() == all[0].1.parent() => {
                format!("Undo the new name {}", named(&all[0].1))
            }
            Step::Moved(all) => format!("Undo moving {}", count(all.len(), &all[0].1)),
            Step::Copied(all) => format!("Undo copying {}", count(all.len(), &all[0])),
            Step::MadeFolder(path) => format!("Undo making {}", named(path)),
            Step::Trashed(trashed) => format!("Undo throwing away {}", named(&trashed.from)),
        }
    }

    pub fn undo(self) -> Result<(), String> {
        match self {
            Step::Moved(all) => {
                for (from, to) in all.into_iter().rev() {
                    carry(&to, &from).map_err(|why| why.to_string())?;
                }
                Ok(())
            }
            // Someone may have worked on a copy already, so it is not gone for good.
            Step::Copied(all) => all.iter().try_for_each(|path| trash(path).map(drop)),
            // Only if nothing is in it.
            Step::MadeFolder(path) => std::fs::remove_dir(path).map_err(|why| why.to_string()),
            Step::Trashed(trashed) => restore(&trashed),
        }
    }
}

/// Moves one, also to another disk. Never over something else.
pub fn carry(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Err(std::io::Error::other(format!("{} is there already", named(to))));
    }
    if to.starts_with(from) {
        return Err(std::io::Error::other("a folder does not fit into itself"));
    }
    match std::fs::rename(from, to) {
        Err(why) if why.kind() == std::io::ErrorKind::CrossesDevices => {
            copy(from, to, &Progress::default())?;
            if from.is_dir() && !from.is_symlink() { std::fs::remove_dir_all(from) } else { std::fs::remove_file(from) }
        }
        done => done,
    }
}

/// Moves several into a folder. What was moved, and what went wrong first.
pub fn carry_all(paths: &[PathBuf], to: &Path) -> (Vec<(PathBuf, PathBuf)>, Option<String>) {
    let mut moved = Vec::new();
    for path in paths {
        let Some(name) = path.file_name() else { continue };
        let target = to.join(name);
        // It is there already, and stays.
        if path == &target {
            continue;
        }
        match carry(path, &target) {
            Ok(()) => moved.push((path.clone(), target)),
            Err(why) => return (moved, Some(why.to_string())),
        }
    }
    (moved, None)
}

/// How far copying is, for whoever looks, and whether to go on.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub whole: AtomicU64,
    pub stop: AtomicBool,
}

impl Progress {
    fn check(&self) -> std::io::Result<()> {
        match self.stop.load(Ordering::Relaxed) {
            true => Err(std::io::Error::other("it was stopped")),
            false => Ok(()),
        }
    }

    /// Of 1.
    pub fn share(&self) -> f64 {
        let (done, whole) = (self.done.load(Ordering::Relaxed), self.whole.load(Ordering::Relaxed));
        if whole == 0 { 0. } else { (done as f64 / whole as f64).min(1.) }
    }
}

fn weigh(path: &Path, progress: &Progress) -> u64 {
    let Ok(about) = path.symlink_metadata() else { return 0 };
    if !about.is_dir() || progress.check().is_err() {
        return about.len();
    }
    std::fs::read_dir(path).into_iter().flatten().flatten().map(|entry| weigh(&entry.path(), progress)).sum()
}

/// Copies files and folders, never over anything. Which are new, and what went wrong first.
pub fn copy_all(paths: &[PathBuf], to: &Path, progress: &Progress) -> (Vec<PathBuf>, Option<String>) {
    let whole = paths.iter().map(|path| weigh(path, progress)).sum();
    progress.whole.store(whole, Ordering::Relaxed);
    let (mut new, mut problem) = (Vec::new(), None);
    for path in paths {
        let Some(name) = path.file_name() else { continue };
        let target = crate::media::free(&to.join(name));
        match copy(path, &target, progress) {
            Ok(()) => new.push(target),
            Err(why) => {
                problem.get_or_insert(why.to_string());
                // Half of something is worth nothing. It is ours, as nothing was there before.
                if target.is_dir() { std::fs::remove_dir_all(&target) } else { std::fs::remove_file(&target) }.ok();
            }
        }
        if progress.check().is_err() {
            break;
        }
    }
    (new, problem)
}

fn copy(from: &Path, to: &Path, progress: &Progress) -> std::io::Result<()> {
    progress.check()?;
    // A link stays one, or it could lead round in a circle.
    #[cfg(unix)]
    if from.is_symlink() {
        return std::os::unix::fs::symlink(std::fs::read_link(from)?, to);
    }
    let about = from.metadata()?;
    if !about.is_dir() {
        if about.len() < LARGE || is_on_same_disk(from, to) {
            std::fs::copy(from, to)?;
            progress.done.fetch_add(about.len(), Ordering::Relaxed);
            return Ok(());
        }
        let (mut reads, mut writes) = (std::fs::File::open(from)?, std::fs::File::create_new(to)?);
        let mut piece = vec![0; 1 << 20];
        loop {
            progress.check()?;
            let count = reads.read(&mut piece)?;
            if count == 0 {
                return writes.set_permissions(about.permissions());
            }
            writes.write_all(&piece[..count])?;
            progress.done.fetch_add(count as u64, Ordering::Relaxed);
        }
    }
    // Into itself, it would never end.
    if to.starts_with(from) {
        return Err(std::io::Error::other("a folder does not fit into itself"));
    }
    std::fs::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        copy(&entry.path(), &to.join(entry.file_name()), progress)?;
    }
    Ok(())
}

/// Where a Mac copies at once, whatever the size.
fn is_on_same_disk(from: &Path, to: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::MetadataExt as _;
        let disk = |path: &Path| path.metadata().ok().map(|about| about.dev());
        disk(from).is_some() && disk(from) == to.parent().and_then(disk)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (from, to);
        false
    }
}

/// Moves something to where the system keeps what was thrown away.
#[cfg(target_os = "macos")]
pub fn trash(path: &Path) -> Result<Trashed, String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    if path.symlink_metadata().is_err() {
        return Err("it is not there any more".into());
    }
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let mut at = None;
    let manager = NSFileManager::defaultManager();
    manager
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut at))
        .map_err(|why| why.localizedDescription().to_string())?;
    let at = at.and_then(|at| at.path()).map(|at| PathBuf::from(at.to_string())).unwrap_or_default();
    Ok(Trashed { from: path.to_owned(), at })
}

#[cfg(target_os = "macos")]
fn restore(trashed: &Trashed) -> Result<(), String> {
    carry(&trashed.at, &trashed.from).map_err(|why| match why.kind() {
        std::io::ErrorKind::PermissionDenied => "the system does not let Tive into the Trash; open it to get it".into(),
        _ => why.to_string(),
    })
}

#[cfg(any(windows, target_os = "linux"))]
pub fn trash(path: &Path) -> Result<Trashed, String> {
    if path.symlink_metadata().is_err() {
        return Err("it is not there any more".into());
    }
    trash::delete(path).map_err(|why| why.to_string())?;
    Ok(Trashed { from: path.to_owned() })
}

#[cfg(any(windows, target_os = "linux"))]
fn restore(trashed: &Trashed) -> Result<(), String> {
    let all = trash::os_limited::list().map_err(|why| why.to_string())?;
    let ours = all.into_iter().filter(|item| item.original_path() == trashed.from);
    let item = ours.max_by_key(|item| item.time_deleted).ok_or("it is not in the trash any more")?;
    trash::os_limited::restore_all([item]).map_err(|why| why.to_string())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn trash(_: &Path) -> Result<Trashed, String> {
    Err("this system has no such place".into())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn restore(_: &Trashed) -> Result<(), String> {
    Err("this system has no such place".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("tive-changes-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(folder.join("a/b")).unwrap();
        std::fs::write(folder.join("a/b/c.txt"), "one").unwrap();
        std::fs::create_dir(folder.join("to")).unwrap();
        folder
    }

    #[test]
    fn copies_replace_nothing_and_folders_come_whole() {
        let folder = folder();
        let all = [folder.join("a"), folder.join("a/b/c.txt"), folder.join("a/b/c.txt")];
        let progress = Progress::default();
        let (new, problem) = copy_all(&all, &folder.join("to"), &progress);
        assert_eq!((new.len(), problem, progress.share()), (3, None, 1.));
        assert_eq!(std::fs::read_to_string(folder.join("to/a/b/c.txt")).unwrap(), "one");
        assert!(folder.join("to/c 2.txt").is_file());
        assert!(copy_all(&[folder.join("a")], &folder.join("a/b"), &Progress::default()).1.is_some());
        let stopped = Progress { stop: true.into(), ..Progress::default() };
        let (new, problem) = copy_all(&all, &folder.join("a"), &stopped);
        assert!(new.is_empty() && problem.is_some() && !folder.join("a/a").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_was_moved_goes_back_and_nothing_is_lost_on_the_way() {
        let folder = folder();
        std::fs::write(folder.join("to/c.txt"), "other").unwrap();
        let (moved, problem) = carry_all(&[folder.join("a/b/c.txt")], &folder.join("to"));
        assert!(moved.is_empty() && problem.unwrap().contains("there already"));
        assert!(carry(&folder.join("a"), &folder.join("a/b/a")).is_err());
        let (moved, problem) = carry_all(&[folder.join("a"), folder.join("to")], &folder.join("to"));
        assert!(moved.len() == 1 && problem.is_some());
        let step = Step::Moved(moved);
        assert_eq!(step.says(), "Undo moving “a”");
        step.undo().unwrap();
        assert!(folder.join("a/b/c.txt").is_file() && !folder.join("to/a").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
