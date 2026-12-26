//! What is in an archive, without unpacking it anywhere.
//!
//! Nothing in one is believed: sizes are measured, not read, names are only
//! names, and nobody gets more out of one than they asked for.

use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};
use flate2::read::MultiGzDecoder;

/// More are not listed.
pub const MOST: usize = 50_000;
/// To find out what is in a packed `tar`, all of it has to be unpacked.
const MOST_UNPACKED: u64 = 4 << 30;
/// An archive in an archive has to fit into memory.
const MOST_NESTED: u64 = 256 << 20;
/// Between the names of an archive and of what is in it.
pub const INSIDE: &str = "!/";

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Zip,
    Tar,
    PackedTar,
    /// One file, packed.
    Gzip,
}

/// By its name, as `docx` and `jar` are zips as well but nobody means that.
fn kind(name: &str) -> Option<Kind> {
    let name = name.to_lowercase();
    let ends = |endings: &[&str]| endings.iter().any(|ending| name.ends_with(ending));
    Some(match () {
        () if ends(&[".tar.gz", ".tgz"]) => Kind::PackedTar,
        () if ends(&[".tar"]) => Kind::Tar,
        () if ends(&[".gz"]) => Kind::Gzip,
        () if ends(&[".zip", ".jar", ".apk", ".ipa", ".aab", ".docx", ".xlsx", ".pptx", ".epub", ".whl", ".vsix"]) => {
            Kind::Zip
        }
        () => return None,
    })
}

pub fn is_archive(name: &str) -> bool {
    kind(name).is_some()
}

trait Source: Read + Seek {}
impl<T: Read + Seek> Source for T {}

/// Folders above `/` or up from where one is do not exist for us.
fn tidy(path: &str) -> String {
    let parts = path.split(['/', '\\']).filter(|part| !matches!(*part, "" | "." | ".."));
    parts.collect::<Vec<_>>().join("/")
}

/// The name of what a `.gz` holds.
fn unpacked(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    name.strip_suffix(".gz").or(name.strip_suffix(".GZ")).unwrap_or(name).to_owned()
}

fn entries(source: Box<dyn Source + '_>, name: &str) -> Result<Vec<Entry>> {
    let mut all = Vec::new();
    match kind(name).context("it is no archive that can be read here")? {
        Kind::Zip => {
            let mut zip = zip::ZipArchive::new(source).context("the archive is damaged")?;
            for at in 0..zip.len().min(MOST) {
                let Ok(file) = zip.by_index_raw(at) else { continue };
                all.push(Entry { path: tidy(file.name()), is_dir: file.is_dir(), size: file.size() });
            }
        }
        kind @ (Kind::Tar | Kind::PackedTar) => {
            let unpacked: Box<dyn Read> =
                if kind == Kind::Tar { Box::new(source) } else { Box::new(MultiGzDecoder::new(source)) };
            let mut tar = tar::Archive::new(unpacked.take(MOST_UNPACKED));
            for entry in tar.entries().context("the archive is damaged")?.take(MOST) {
                // One that was cut off still shows what it has.
                let Ok(entry) = entry else { break };
                let path = tidy(&String::from_utf8_lossy(&entry.path_bytes()));
                all.push(Entry { path, is_dir: entry.header().entry_type().is_dir(), size: entry.size() });
            }
            ensure!(!all.is_empty(), "the archive is empty or damaged");
        }
        Kind::Gzip => all.push(Entry { path: unpacked(name), is_dir: false, size: 0 }),
    }
    all.retain(|entry| !entry.path.is_empty());
    Ok(all)
}

/// At most so many bytes of one, and whether that is all of it.
fn extract(source: Box<dyn Source + '_>, name: &str, wanted: &str, most: u64) -> Result<(Vec<u8>, bool)> {
    let read = |from: &mut dyn Read| -> Result<(Vec<u8>, bool)> {
        let mut bytes = Vec::new();
        from.take(most + 1).read_to_end(&mut bytes).context("it is damaged")?;
        let is_all = bytes.len() as u64 <= most;
        bytes.truncate(most as usize);
        Ok((bytes, is_all))
    };
    match kind(name).context("it is no archive that can be read here")? {
        Kind::Zip => {
            let mut zip = zip::ZipArchive::new(source).context("the archive is damaged")?;
            let at = (0..zip.len()).find(|at| zip.by_index_raw(*at).is_ok_and(|file| tidy(file.name()) == wanted));
            let mut file = zip.by_index(at.context("it is not in there")?).context("it is locked or damaged")?;
            read(&mut file)
        }
        kind @ (Kind::Tar | Kind::PackedTar) => {
            let unpacked: Box<dyn Read> =
                if kind == Kind::Tar { Box::new(source) } else { Box::new(MultiGzDecoder::new(source)) };
            let mut tar = tar::Archive::new(unpacked.take(MOST_UNPACKED));
            for entry in tar.entries()? {
                let mut entry = entry.context("the archive is damaged")?;
                if tidy(&String::from_utf8_lossy(&entry.path_bytes())) == wanted {
                    return read(&mut entry);
                }
            }
            bail!("it is not in there")
        }
        Kind::Gzip => read(&mut MultiGzDecoder::new(source)),
    }
}

/// The archive that `within` leads to, which can be one in another, and its name.
fn enter<'a>(path: &Path, within: &'a [&'a str]) -> Result<(Box<dyn Source>, String)> {
    let mut source: Box<dyn Source> = Box::new(std::io::BufReader::new(File::open(path)?));
    let mut name = path.to_string_lossy().into_owned();
    for inner in within {
        let (bytes, is_all) = extract(source, &name, inner, MOST_NESTED)?;
        ensure!(is_all, "the archive in it is too large to look into");
        (source, name) = (Box::new(Cursor::new(bytes)), (*inner).to_owned());
    }
    Ok((source, name))
}

/// What is in an archive, or in one inside of it: `a/b.zip!/c.zip`.
pub fn list(path: &Path, within: &str) -> Result<Vec<Entry>> {
    let within: Vec<_> = within.split(INSIDE).filter(|part| !part.is_empty()).collect();
    let (source, name) = enter(path, &within)?;
    entries(source, &name)
}

/// The start of one file in an archive, and whether that is all of it.
pub fn read(path: &Path, entry: &str, most: u64) -> Result<(Vec<u8>, bool)> {
    let parts: Vec<_> = entry.split(INSIDE).filter(|part| !part.is_empty()).collect();
    let (wanted, within) = parts.split_last().context("which file?")?;
    let (source, name) = enter(path, within)?;
    extract(source, &name, wanted, most)
}

/// Of everything in one, so that nobody fills the disk of someone who only looked.
const MOST_WRITTEN: u64 = 20 << 30;

/// Puts everything into a new folder, and says how many files that were. Links stay behind, as
/// they can lead anywhere.
pub fn unpack(path: &Path, to: &Path) -> Result<usize> {
    let name = path.to_string_lossy().into_owned();
    let source: Box<dyn Source> = Box::new(std::io::BufReader::new(File::open(path)?));
    std::fs::create_dir(to).context("the folder cannot be made")?;
    let (mut count, mut left) = (0, MOST_WRITTEN);
    let mut put = |entry: &str, is_dir: bool, from: &mut dyn Read| -> Result<()> {
        let place = to.join(tidy(entry));
        if is_dir {
            return Ok(std::fs::create_dir_all(place)?);
        }
        std::fs::create_dir_all(place.parent().unwrap_or(to))?;
        let mut file = File::create_new(&place).with_context(|| format!("{entry} is in it twice"))?;
        let written = std::io::copy(&mut from.take(left), &mut file)?;
        left -= written;
        ensure!(left > 0, "there is more in it than fits here");
        count += 1;
        Ok(())
    };
    match kind(&name).context("it is no archive that can be read here")? {
        Kind::Zip => {
            let mut zip = zip::ZipArchive::new(source).context("the archive is damaged")?;
            for at in 0..zip.len() {
                let mut file = zip.by_index(at).context("something in it is locked or damaged")?;
                if !file.is_symlink() {
                    let (name, is_dir) = (file.name().to_owned(), file.is_dir());
                    put(&name, is_dir, &mut file)?;
                }
            }
        }
        kind @ (Kind::Tar | Kind::PackedTar) => {
            let unpacked: Box<dyn Read> =
                if kind == Kind::Tar { Box::new(source) } else { Box::new(MultiGzDecoder::new(source)) };
            for entry in tar::Archive::new(unpacked).entries()? {
                let mut entry = entry.context("the archive is damaged")?;
                let (name, about) =
                    (String::from_utf8_lossy(&entry.path_bytes()).into_owned(), entry.header().entry_type());
                if about.is_dir() || about.is_file() {
                    put(&name, about.is_dir(), &mut entry)?;
                }
            }
        }
        Kind::Gzip => put(&unpacked(&name), false, &mut MultiGzDecoder::new(source))?,
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn archives_are_looked_into_and_never_believed() {
        let folder = std::env::temp_dir().join(format!("tive-archive-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let inner = zipped(&[("deep.txt", b"found")]);
        let bomb = vec![0; 3 << 20];
        let path = folder.join("a.zip");
        std::fs::write(&path, zipped(&[("../../etc/x", b"no"), ("in/inner.zip", &inner), ("zeros", &bomb)])).unwrap();
        let names: Vec<_> = list(&path, "").unwrap().into_iter().map(|entry| entry.path).collect();
        assert_eq!(names, ["etc/x", "in/inner.zip", "zeros"]);
        assert_eq!(list(&path, "in/inner.zip").unwrap()[0].path, "deep.txt");
        assert_eq!(read(&path, "in/inner.zip!/deep.txt", 100).unwrap(), (b"found".to_vec(), true));
        // No more than what was asked for.
        let (start, is_all) = read(&path, "zeros", 1000).unwrap();
        assert_eq!((start.len(), is_all), (1000, false));
        let to = folder.join("out");
        assert_eq!(unpack(&path, &to).unwrap(), 3);
        assert_eq!(std::fs::read(to.join("etc/x")).unwrap(), b"no", "never above where it goes");
        assert!(unpack(&path, &to).is_err(), "never into something that is there");
        assert!(read(&path, "nothing", 10).is_err() && list(&folder.join("b.zip"), "").is_err());

        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        let mut header = tar::Header::new_gnu();
        header.set_size(5);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, "src/a.txt", &b"hello"[..]).unwrap();
        let packed = tar.into_inner().unwrap().finish().unwrap();
        let path = folder.join("b.tar.gz");
        std::fs::write(&path, &packed).unwrap();
        assert_eq!(list(&path, "").unwrap(), [Entry { path: "src/a.txt".into(), is_dir: false, size: 5 }]);
        assert_eq!(read(&path, "src/a.txt", 100).unwrap().0, b"hello");
        // Cut off in the middle.
        std::fs::write(&path, &packed[..packed.len() / 2]).unwrap();
        list(&path, "").ok();
        std::fs::remove_dir_all(folder).unwrap();
    }
}
