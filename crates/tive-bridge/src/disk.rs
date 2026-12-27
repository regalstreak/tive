//! The index of session files on disk.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::Value;

use crate::transcript::{from_agent_message, string};

/// How far into a file its title is looked for the first time it is seen.
const HEAD_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub struct FileInfo {
    pub path: PathBuf,
    pub mtime: i64,
    pub cwd: Option<String>,
    pub name: Option<String>,
    pub preview: Option<String>,
    /// How much of the file `name` and the rest account for.
    scanned: u64,
}

pub type Index = HashMap<String, FileInfo>;

/// Lists every session file. Sessions are append-only, so for a file that was
/// already in `known` only the bytes added since are read.
pub fn scan(root: &Path, known: &Index) -> Index {
    let mut index = Index::new();
    let folders = read_dir(root).filter(|p| p.is_dir());
    for path in read_dir(root).chain(folders.flat_map(|dir| read_dir(&dir).collect::<Vec<_>>())) {
        if path.extension().is_none_or(|e| e != "jsonl") {
            continue;
        }
        let Ok(stat) = path.metadata().and_then(|m| Ok((m.len(), m.modified()?))) else { continue };
        let mtime = stat.1.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let sid = sid_of(&path);
        if index.get(&sid).is_some_and(|other: &FileInfo| other.mtime >= mtime) {
            continue;
        }
        let mut info = known.get(&sid).filter(|k| k.path == path && k.scanned <= stat.0).cloned().unwrap_or_default();
        if info.mtime != mtime {
            read_added(&path, stat.0, &mut info).ok();
        }
        info.path = path;
        info.mtime = mtime;
        index.insert(sid, info);
    }
    index
}

/// Looks for one session without waiting for a scan.
pub fn find(root: &Path, sid: &str) -> Option<FileInfo> {
    let folders = read_dir(root).filter(|p| p.is_dir());
    let mut files = read_dir(root).chain(folders.flat_map(|dir| read_dir(&dir).collect::<Vec<_>>()));
    let path = files.find(|p| p.extension().is_some_and(|e| e == "jsonl") && sid_of(p) == sid)?;
    let mut info = FileInfo::default();
    read_added(&path, path.metadata().ok()?.len(), &mut info).ok()?;
    info.path = path;
    Some(info)
}

fn read_dir(path: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    std::fs::read_dir(path).into_iter().flatten().flatten().map(|entry| entry.path())
}

/// `<timestamp>_<uuid>.jsonl`, or the whole name for files named by hand.
fn sid_of(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let id = stem.rsplit('_').next().unwrap_or_default();
    if uuid::Uuid::parse_str(id).is_ok() { id.to_lowercase() } else { stem.into_owned() }
}

fn read_added(path: &Path, len: u64, info: &mut FileInfo) -> std::io::Result<()> {
    let first_time = info.scanned == 0;
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(info.scanned))?;
    let mut added = Vec::new();
    file.take(if first_time { HEAD_BYTES } else { len - info.scanned }).read_to_end(&mut added)?;
    // A line still being written is left for next time.
    let complete = added.iter().rposition(|b| *b == b'\n').map_or(0, |ix| ix + 1);
    info.scanned = if first_time && len > HEAD_BYTES { len } else { info.scanned + complete as u64 };
    for line in added[..complete].split(|b| *b == b'\n') {
        let wanted = |needle: &[u8]| line.windows(needle.len()).take(200).any(|w| w == needle);
        if !(wanted(b"\"session") || (info.preview.is_none() && wanted(b"\"message\""))) {
            continue;
        }
        let Ok(entry) = serde_json::from_slice::<Value>(line) else { continue };
        match string(&entry, "type") {
            Some("session") => info.cwd = string(&entry, "cwd").map(str::to_owned).or(info.cwd.take()),
            Some("session_name" | "session_info") => {
                info.name = string(&entry, "name").map(str::to_owned).or(info.name.take());
            }
            Some("message") if string(&entry["message"], "role") == Some("user") => {
                let text = from_agent_message(&entry["message"], "").map(|m| m.text).unwrap_or_default();
                if !text.is_empty() {
                    info.preview = Some(tive_proto::typed(&text).chars().take(120).collect());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn picks_up_a_rename_appended_later() {
        let root = std::env::temp_dir().join(format!("tive-disk-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("p")).unwrap();
        let sid = uuid::Uuid::new_v4().to_string();
        let path = root.join(format!("p/2026_{sid}.jsonl"));
        let mut file = File::create(&path).unwrap();
        writeln!(file, r#"{{"type":"session","cwd":"/w"}}"#).unwrap();
        writeln!(file, r#"{{"type":"message","message":{{"role":"user","content":"hello"}}}}"#).unwrap();
        let first = scan(&root, &Index::new());
        assert_eq!(first[&sid].preview.as_deref(), Some("hello"));
        std::thread::sleep(std::time::Duration::from_millis(5));
        writeln!(file, r#"{{"type":"session_info","name":"Renamed"}}"#).unwrap();
        let second = scan(&root, &first);
        assert_eq!(second[&sid].name.as_deref(), Some("Renamed"));
        assert_eq!(second[&sid].cwd.as_deref(), Some("/w"));
        assert_eq!(find(&root, &sid).unwrap().path, path);
        std::fs::remove_dir_all(root).unwrap();
    }
}
