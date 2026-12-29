//! Files and folders from one computer to another, as one stream: a `tar`, and
//! after it a word that says that it is all of it.
//!
//! `GET /copy?path=` gives what is at a path, `PUT /copy?path=` puts it there, as
//! `cp` would: into a folder that is there, or under a new name. Nothing that is
//! there is replaced unless `over` says so, and nobody ever sees half of it.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::sync::mpsc;

use crate::connection::Request;
use crate::failure::{Code, Failure};
use crate::media::{head, place, say};

const END: &[u8; 8] = b"TIVE-END";
const PIECE: usize = 256 << 10;
/// Pieces that wait for the slower side.
const WAITING: usize = 8;

/// What is to be copied, looked at before anything is sent.
pub struct Load {
    root: PathBuf,
    /// Its own name, and those of all in it.
    files: Vec<(PathBuf, PathBuf)>,
    pub size: u64,
    /// Pipes and the like, which cannot be copied.
    pub skipped: usize,
}

impl Load {
    pub fn of(path: &Path) -> Result<Self> {
        let nothing = || Failure::new(Code::NotFound, format!("there is no {}", path.display()));
        path.symlink_metadata().map_err(|_| nothing())?;
        // The one that was named is meant, not a link to it.
        let root = crate::config::real(path).map_err(|_| nothing())?;
        let name = path.file_name().or(root.file_name()).context("a whole disk cannot be copied")?;
        let mut load = Self { files: Vec::new(), size: 0, skipped: 0, root: root.clone() };
        load.look(&root, Path::new(name))?;
        ensure!(!load.files.is_empty(), "{} is no file or folder", path.display());
        Ok(load)
    }

    fn look(&mut self, path: &Path, name: &Path) -> Result<()> {
        let unreadable = || format!("cannot read {}", path.display());
        let about = path.symlink_metadata().with_context(unreadable)?;
        let kind = about.file_type();
        if !(kind.is_file() || kind.is_dir() || kind.is_symlink()) {
            self.skipped += 1;
            return Ok(());
        }
        if kind.is_file() {
            // Better said now than in the middle of it.
            std::fs::File::open(path).with_context(unreadable)?;
            self.size += about.len();
        }
        self.files.push((path.to_owned(), name.to_owned()));
        if kind.is_dir() {
            let mut inside: Vec<_> = std::fs::read_dir(path).with_context(unreadable)?.collect::<Result<_, _>>()?;
            inside.sort_by_key(std::fs::DirEntry::file_name);
            for entry in inside {
                self.look(&entry.path(), &name.join(entry.file_name()))?;
            }
        }
        Ok(())
    }

    pub fn count(&self) -> usize {
        self.files.len()
    }

    pub fn write(&self, to: impl Write) -> Result<()> {
        let mut tar = tar::Builder::new(to);
        tar.follow_symlinks(false);
        for (path, name) in &self.files {
            tar.append_path_with_name(path, name).with_context(|| format!("cannot read {}", path.display()))?;
        }
        let mut to = tar.into_inner()?;
        to.write_all(END)?;
        Ok(to.flush()?)
    }

    pub fn holds(&self, path: &Path) -> bool {
        crate::config::real(path).is_ok_and(|path| path.starts_with(&self.root))
    }
}

/// Holds back the last bytes, which say whether it is all of it.
struct Whole<R> {
    from: R,
    held: Vec<u8>,
    is_over: bool,
}

impl<R: Read> Read for Whole<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while !self.is_over && self.held.len() <= END.len() {
            let mut piece = vec![0; PIECE];
            let count = self.from.read(&mut piece)?;
            self.is_over = count == 0;
            self.held.extend_from_slice(&piece[..count]);
        }
        let count = self.held.len().saturating_sub(END.len()).min(out.len());
        out[..count].copy_from_slice(&self.held[..count]);
        self.held.drain(..count);
        Ok(count)
    }
}

/// Unpacks it to where it is to be, and says where that is.
pub fn unpack(mut from: impl Read, wanted: &Path, over: bool) -> Result<PathBuf> {
    let folder = if wanted.is_dir() { wanted } else { wanted.parent().unwrap_or(wanted) };
    let folder = crate::config::real(folder)
        .map_err(|_| Failure::new(Code::NotFound, format!("there is no folder {}", folder.display())))?;
    // Its name comes first, and with it whether there is room for it, before gigabytes follow.
    let mut start = Vec::new();
    from.by_ref().take(512).read_to_end(&mut start)?;
    let name = <&[u8; 512]>::try_from(&start[..]).ok().map(|start| tar::Header::from_byte_slice(start).path_bytes());
    let name = name.map(|name| String::from_utf8_lossy(&name).trim_end_matches('/').to_owned());
    let name = name.filter(|name| !name.is_empty() && !name.contains(['/', '\\']));
    let target = if wanted.is_dir() { name.map(|name| folder.join(name)) } else { Some(wanted.to_owned()) };
    if let Some(target) = target.filter(|target| !over && target.symlink_metadata().is_ok()) {
        return Err(taken(&target));
    }
    let from = Read::chain(std::io::Cursor::new(start), from);
    // On the same disk, so that putting it in place is one step.
    let partial = folder.join(format!(".tive-{}.part", uuid::Uuid::new_v4().simple()));
    crate::config::private_folder(&partial).with_context(|| format!("cannot write to {}", folder.display()))?;
    let placed = (|| {
        let mut whole = Whole { from, held: Vec::new(), is_over: false };
        let mut tar = tar::Archive::new(&mut whole);
        // Nothing in it is put, or leads, outside of the folder it is unpacked to.
        tar.unpack(&partial).context("it could not be written")?;
        std::io::copy(&mut whole, &mut std::io::sink())?;
        ensure!(whole.held == END, "it broke off");
        let made = std::fs::read_dir(&partial)?.next().context("there was nothing in it")??;
        let target = match wanted.is_dir() {
            true => folder.join(made.file_name()),
            false => folder.join(wanted.file_name().context("it needs a name")?),
        };
        settle(&made.path(), &target, over)?;
        Ok(target)
    })();
    std::fs::remove_dir_all(&partial).ok();
    placed
}

fn taken(target: &Path) -> anyhow::Error {
    let why = Failure::new(Code::Conflict, format!("{} is there already", target.display()));
    why.with_next("another name, or --over to replace it").into()
}

/// Puts it in place. A folder over one that is there adds to it.
fn settle(made: &Path, target: &Path, over: bool) -> Result<()> {
    let Ok(there) = target.symlink_metadata() else { return Ok(std::fs::rename(made, target)?) };
    if !over {
        return Err(taken(target));
    }
    let is_folder = made.symlink_metadata()?.is_dir();
    if is_folder != there.is_dir() {
        bail!(Failure::new(Code::Conflict, format!("one is a folder and the other is not: {}", target.display())));
    }
    if !is_folder {
        #[cfg(windows)]
        std::fs::remove_file(target).ok();
        return Ok(std::fs::rename(made, target)?);
    }
    for entry in std::fs::read_dir(made)? {
        let entry = entry?;
        settle(&entry.path(), &target.join(entry.file_name()), true)?;
    }
    Ok(())
}

// --- between tasks that wait and threads that work ---

pub struct Out(mpsc::Sender<Vec<u8>>, Vec<u8>);

impl Write for Out {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.1.extend_from_slice(bytes);
        if self.1.len() >= PIECE {
            self.flush()?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let piece = std::mem::take(&mut self.1);
        if piece.is_empty() {
            return Ok(());
        }
        self.0.blocking_send(piece).map_err(|_| std::io::ErrorKind::BrokenPipe.into())
    }
}

pub struct In(mpsc::Receiver<Vec<u8>>, std::io::Cursor<Vec<u8>>);

impl Read for In {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let count = Read::read(&mut self.1, out)?;
            if count > 0 {
                return Ok(count);
            }
            match self.0.blocking_recv() {
                Some(piece) => self.1 = std::io::Cursor::new(piece),
                None => return Ok(0),
            }
        }
    }
}

pub fn pipe() -> (Out, In) {
    let (sender, receiver) = mpsc::channel(WAITING);
    (Out(sender, Vec::new()), In(receiver, std::io::Cursor::default()))
}

/// Writes all of it to a stream, and tells how much went out so far.
pub async fn send(load: Load, to: &mut (impl AsyncWrite + Unpin), mut told: impl FnMut(u64)) -> Result<()> {
    let (mut out, mut pieces) = pipe();
    let packing = tokio::task::spawn_blocking(move || load.write(&mut out));
    let mut sent = 0;
    while let Some(piece) = pieces.0.recv().await {
        to.write_all(&piece).await?;
        sent += piece.len() as u64;
        told(sent);
    }
    packing.await??;
    Ok(to.flush().await?)
}

/// Unpacks what comes from a stream.
pub async fn receive(
    from: &mut (impl AsyncRead + Unpin),
    wanted: PathBuf,
    over: bool,
    mut told: impl FnMut(u64),
) -> Result<PathBuf> {
    let (out, pieces) = pipe();
    let mut unpacking = tokio::task::spawn_blocking(move || unpack(pieces, &wanted, over));
    let mut got = 0;
    let reading = async {
        loop {
            let mut piece = Vec::with_capacity(PIECE);
            // A minute without anything, and nobody is there any more.
            let read = tokio::time::timeout(Duration::from_secs(60), from.read_buf(&mut piece)).await;
            if !matches!(read, Ok(Ok(1..))) {
                break;
            }
            got += piece.len() as u64;
            told(got);
            if out.0.send(piece).await.is_err() {
                break;
            }
        }
        drop(out);
        std::future::pending::<()>().await;
    };
    tokio::select! {
        () = reading => unreachable!("it waits for the other"),
        done = &mut unpacking => done?,
    }
}

/// The bridge's side of it.
pub async fn answer<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S, request: Request) -> std::io::Result<()> {
    let refused = |why: anyhow::Error| {
        let code = crate::failure::code_for(&why);
        json!({"error": format!("{why:#}"), "code": code.word()})
    };
    let path = place(request.field("path"));
    if request.method == "PUT" {
        let received = match path {
            Ok(path) => {
                let mut from = tokio::io::AsyncReadExt::chain(&request.rest[..], &mut *stream);
                receive(&mut from, path, request.field("over") == "1", |_| {}).await
            }
            Err(why) => Err(why),
        };
        return match received {
            Ok(path) => say(stream, "201 Created", &json!({"path": path})).await,
            Err(why) => say(stream, "400 Bad Request", &refused(why)).await,
        };
    }
    let load = async { tokio::task::spawn_blocking(move || Load::of(&path?)).await? };
    let load = match load.await {
        Ok(load) => load,
        Err(why) => return say(stream, "404 Not Found", &refused(why)).await,
    };
    let lines = [
        ("x-tive-size", load.size.to_string()),
        ("x-tive-files", load.count().to_string()),
        ("x-tive-skipped", load.skipped.to_string()),
    ];
    head(stream, "200 OK", &lines).await?;
    send(load, stream, |_| {}).await.map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("tive-copy-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(folder.join("from/a/b")).unwrap();
        std::fs::create_dir_all(folder.join("to")).unwrap();
        std::fs::write(folder.join("from/a/one.txt"), "one").unwrap();
        std::fs::write(folder.join("from/a/b/two"), vec![7; 700_000]).unwrap();
        folder
    }

    fn packed(path: &Path) -> Vec<u8> {
        let mut bytes = Vec::new();
        Load::of(path).unwrap().write(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn a_folder_arrives_whole_or_not_at_all() {
        let folder = scratch();
        let (from, to) = (folder.join("from/a"), folder.join("to"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(from.join("one.txt"), std::fs::Permissions::from_mode(0o755)).unwrap();
            std::os::unix::fs::symlink("one.txt", from.join("link")).unwrap();
        }
        let bytes = packed(&from);
        assert_eq!(unpack(&bytes[..], &to, false).unwrap().file_name().unwrap(), "a");
        assert_eq!(std::fs::read(to.join("a/b/two")).unwrap(), vec![7; 700_000]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(to.join("a/one.txt")).unwrap().permissions().mode() & 0o777, 0o755);
            assert_eq!(std::fs::read_link(to.join("a/link")).unwrap(), Path::new("one.txt"));
        }
        // Under another name, and never over what is there.
        assert!(unpack(&bytes[..], &to.join("c"), false).unwrap().ends_with("to/c"));
        let why = unpack(&bytes[..], &to, false).unwrap_err();
        assert_eq!(crate::failure::code_for(&why), Code::Conflict);
        // Over it, a folder adds to what is there.
        std::fs::write(to.join("a/mine"), "mine").unwrap();
        std::fs::write(to.join("a/one.txt"), "old").unwrap();
        unpack(&bytes[..], &to, true).unwrap();
        let read = |name: &str| std::fs::read_to_string(to.join("a").join(name)).unwrap();
        assert_eq!((read("one.txt"), read("mine")), ("one".into(), "mine".into()));
        // Wherever it breaks off, nothing is left of it, also between two files.
        for end in [0, 100, 1024, bytes.len() / 2, bytes.len() - 1, bytes.len() - END.len()] {
            assert!(unpack(&bytes[..end], &to.join("d"), false).is_err(), "{end}");
        }
        assert_eq!(std::fs::read_dir(&to).unwrap().count(), 2);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nothing_gets_outside() {
        let folder = scratch();
        let mut tar = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(1);
        header.set_mode(0o644);
        // As no honest program would write it.
        header.as_gnu_mut().unwrap().name[..9].copy_from_slice(b"../../out");
        header.set_cksum();
        tar.append(&header, &b"x"[..]).unwrap();
        let mut bytes = tar.into_inner().unwrap();
        bytes.extend_from_slice(END);
        assert!(unpack(&bytes[..], &folder.join("to"), false).is_err());
        assert!(!folder.join("out").exists() && !folder.with_file_name("out").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
