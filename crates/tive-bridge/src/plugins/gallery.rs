//! Blocks of others: getting one from a git address, a folder or an archive, knowing whether there
//! is something newer, taking that over and going back, and packing one up for others.
//!
//! Nothing that is fetched here runs: not a hook of its repository, not an install script. It is
//! only files, until the user has read what it may do and allows it.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use super::manifest::{Manifest, is_id};

/// Where it came from lies in its folder. The dot keeps it from counting as a change.
const SOURCE: &str = ".tive-source.json";
/// In place of an address: it came with Tive.
pub const OURS: &str = "tive";
const MOST_FILES: usize = 2000;
const MOST_BYTES: u64 = 50 << 20;
/// How deep blocks are looked for in a repository that has several.
const DEEPEST: usize = 3;
const PATIENCE: Duration = Duration::from_secs(120);
/// What is made on a computer and not meant for others.
const ASIDE: [&str; 4] = ["node_modules", "__pycache__", "target", "data"];

/// Somewhere a block can be got.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Address {
    /// `https://github.com/ada/blocks`, or a folder or an archive of this computer.
    pub from: String,
    /// A branch, a tag or a commit. Empty is what the repository shows first.
    #[serde(rename = "ref")]
    pub reference: String,
    /// The folder in it.
    pub path: String,
}

/// What lies beside a block that was got.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Source {
    #[serde(flatten)]
    pub address: Address,
    pub commit: String,
    /// The prints of its files as they came.
    pub files: BTreeMap<String, String>,
}

/// One line of a list of blocks that somebody keeps.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub by: String,
    pub version: String,
    #[serde(flatten)]
    pub address: Address,
    /// Exactly this is got, whatever its author does later.
    pub commit: String,
}

fn is_git(from: &str) -> bool {
    ["https://", "ssh://", "git@"].iter().any(|start| from.starts_with(start))
}

fn is_commit(name: &str) -> bool {
    name.len() == 40 && name.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Address {
    /// As people write it or copy it from a browser.
    pub fn parse(said: &str) -> Result<Self> {
        let said = said.trim();
        ensure!(!said.is_empty() && !said.contains(char::is_control), "say where it is: an address, or a folder");
        ensure!(!said.starts_with("http://"), "only over https, or anyone on the way could change it");
        let (said, reference) = said.split_once('#').unwrap_or((said, ""));
        let mut address = Self { from: said.into(), reference: reference.into(), path: String::new() };
        if said.starts_with('~') || Path::new(said).is_absolute() {
            address.from = crate::media::place(said)?.to_string_lossy().into_owned();
            return Ok(address);
        }
        if !is_git(said) {
            // `ada/blocks`, as GitHub calls it.
            let words: Vec<_> = said.trim_start_matches("github.com/").trim_end_matches('/').split('/').collect();
            let is_word = |word: &&str| {
                !word.is_empty()
                    && !word.starts_with(['.', '-'])
                    && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            };
            ensure!(
                words.len() >= 2 && words.iter().all(is_word),
                "“{said}” is no address of a repository, and no whole path of a folder"
            );
            address.from = format!("https://github.com/{}/{}", words[0], words[1]);
            address.path = words[2..].join("/");
            // Copied with what a browser shows of a folder.
            if let Some(("tree" | "blob", rest)) = address.path.clone().split_once('/') {
                let (reference, path) = rest.split_once('/').unwrap_or((rest, ""));
                (address.reference, address.path) = (reference.into(), path.into());
            }
        } else if let Some(rest) = said.strip_prefix("https://github.com/") {
            return Ok(Self {
                reference: if reference.is_empty() { Self::parse(rest)?.reference } else { reference.into() },
                ..Self::parse(rest)?
            });
        }
        address.path = address.path.trim_end_matches("/plugin.json").trim_matches('/').to_owned();
        if address.path == "plugin.json" {
            address.path.clear();
        }
        address.check()?;
        Ok(address)
    }

    fn check(&self) -> Result<()> {
        let is_plain = |text: &str| !text.starts_with('-') && !text.contains(|c: char| c.is_control() || c == ' ');
        ensure!(is_plain(&self.reference) && (!is_git(&self.from) || is_plain(&self.from)), "that address is odd");
        let inside = Path::new(&self.path).components().all(|part| matches!(part, Component::Normal(_)));
        ensure!(inside, "the folder has to be inside of it");
        Ok(())
    }

    pub fn is_git(&self) -> bool {
        is_git(&self.from)
    }

    /// For people.
    pub fn says(&self) -> String {
        let from = self.from.trim_start_matches("https://").trim_end_matches(".git");
        if self.path.is_empty() { from.to_owned() } else { format!("{from}/{}", self.path) }
    }

    /// The newest commit there, without getting anything.
    pub fn newest(&self) -> Result<String> {
        if is_commit(&self.reference) {
            return Ok(self.reference.clone());
        }
        let wanted = if self.reference.is_empty() { "HEAD" } else { &self.reference };
        let said = git(&std::env::temp_dir(), &["ls-remote", "--", &self.from, wanted, &format!("{wanted}^{{}}")])?;
        let last = said.lines().last().and_then(|line| line.split_whitespace().next()).map(str::to_owned);
        last.filter(|commit| is_commit(commit)).with_context(|| format!("there is no “{wanted}” at {}", self.says()))
    }
}

/// Without anything that a repository, or the settings of the user, could make it run.
fn git(folder: &Path, words: &[&str]) -> Result<String> {
    let mut git = Command::new("git");
    git.current_dir(folder).args(["-c", "core.hooksPath=/dev/null", "-c", "core.symlinks=false"]);
    git.args(["-c", "core.fsmonitor=false", "-c", "submodule.recurse=false", "-c", "protocol.ext.allow=never"]);
    git.args(words).env("GIT_TERMINAL_PROMPT", "0").env("GIT_LFS_SKIP_SMUDGE", "1").stdin(std::process::Stdio::null());
    git.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for name in crate::config::SECRETS {
        git.env_remove(name);
    }
    let mut child = git.spawn().context("it needs git, which is not installed")?;
    let (mut out, mut wrong) = (child.stdout.take().context("no output")?, child.stderr.take().context("no output")?);
    let read = std::thread::spawn(move || {
        let mut text = String::new();
        out.by_ref().take(1 << 20).read_to_string(&mut text).ok();
        text
    });
    let wrong = std::thread::spawn(move || {
        let mut text = Vec::new();
        wrong.by_ref().take(1 << 16).read_to_end(&mut text).ok();
        String::from_utf8_lossy(&text).into_owned()
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > PATIENCE {
            child.kill().ok();
            child.wait().ok();
            bail!("it takes too long; is there a connection?");
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    if !status.success() {
        let why = wrong.join().unwrap_or_default();
        let line = why.lines().rev().find(|line| line.starts_with("fatal:") || line.starts_with("error:"));
        bail!("git says: {}", line.or(why.lines().last()).unwrap_or("it did not work").trim());
    }
    Ok(read.join().unwrap_or_default())
}

/// Files that were got, in a folder that goes away again.
pub struct Got {
    room: PathBuf,
    /// Where the block is in it.
    pub place: PathBuf,
    pub source: Source,
    pub manifest: Manifest,
    /// What to call it, unless the user says so.
    pub id: String,
}

impl Drop for Got {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.room).ok();
    }
}

fn slug(name: &str) -> String {
    let name: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    name.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-")
}

/// Gets a block, and looks whether it is one. `commit` is what a list says it has to be.
pub fn get(address: &Address, commit: Option<&str>) -> Result<Got> {
    address.check()?;
    let room = std::env::temp_dir().join(format!("tive-got-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&room)?;
    // From here on, whatever goes wrong, the folder goes.
    let mut got = Got {
        place: room.clone(),
        room,
        source: Source { address: address.clone(), ..Source::default() },
        manifest: Manifest::default(),
        id: String::new(),
    };
    let (all, own) = (got.room.join("all"), got.room.join("own"));
    std::fs::create_dir_all(&all)?;
    let from = Path::new(&address.from);
    if address.is_git() {
        let wanted = commit.unwrap_or(if address.reference.is_empty() { "HEAD" } else { &address.reference });
        git(&all, &["init", "-q", "--template="])?;
        git(&all, &["fetch", "-q", "--depth", "1", "--no-tags", "--", &address.from, wanted])?;
        got.source.commit = git(&all, &["rev-parse", "FETCH_HEAD^{commit}"])?.trim().to_owned();
        if let Some(commit) = commit {
            ensure!(got.source.commit.eq_ignore_ascii_case(commit), "it is not what the list says it is");
        }
        git(&all, &["checkout", "-q", "--detach", "FETCH_HEAD"])?;
    } else if from.is_dir() {
        carry(from, &all, &mut Room::default())?;
    } else if from.is_file() {
        unpack(from, &all)?;
    } else {
        bail!("{} is not there", address.from);
    }

    let inner = match address.path.is_empty() {
        false => PathBuf::from(&address.path),
        true => {
            let mut found = Vec::new();
            look(&all, Path::new(""), 0, &mut found);
            match &found[..] {
                [] => bail!("there is no plugin.json in it, so it is no block of Tive"),
                [one] => one.clone(),
                several => {
                    let names: Vec<_> = several.iter().map(|path| path.to_string_lossy().replace('\\', "/")).collect();
                    bail!(
                        "it has several: {}. Add one of them to the address, as in ada/blocks/clock",
                        names.join(", ")
                    );
                }
            }
        }
    };
    got.source.address.path = inner.to_string_lossy().replace('\\', "/");
    ensure!(all.join(&inner).join("plugin.json").is_file(), "there is no plugin.json in {}", inner.display());
    carry(&all.join(&inner), &own, &mut Room::default())?;
    got.manifest = Manifest::read(&own)?;
    got.source.files = prints(&own)?;
    let named = inner.file_name().or(from.file_stem()).map(|name| name.to_string_lossy().into_owned());
    let named = slug(&named.unwrap_or_default());
    got.id = ["tive-block-", "tive-"].iter().find_map(|start| named.strip_prefix(start)).unwrap_or(&named).to_owned();
    got.place = own;
    Ok(got)
}

/// What Tive has with it, as if it was got.
pub fn ours(id: &str, files: &[(&str, &str)]) -> Result<Got> {
    let room = std::env::temp_dir().join(format!("tive-got-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&room)?;
    let source = Source { address: Address { from: OURS.into(), ..Address::default() }, ..Source::default() };
    let mut got = Got { place: room.clone(), room, source, manifest: Manifest::default(), id: id.into() };
    for (name, text) in files {
        std::fs::write(got.place.join(name), text)?;
    }
    got.manifest = Manifest::read(&got.place)?;
    got.source.files = prints(&got.place)?;
    Ok(got)
}

/// Folders in it with a `plugin.json`, but none within another.
fn look(root: &Path, at: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    if root.join(at).join("plugin.json").is_file() {
        return found.push(at.to_owned());
    }
    let mut entries: Vec<_> = std::fs::read_dir(root.join(at)).into_iter().flatten().flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries.into_iter().filter(|_| depth < DEEPEST) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) && !name.starts_with('.') && !ASIDE.contains(&&*name) {
            look(root, &at.join(name), depth + 1, found);
        }
    }
}

/// What may still be taken, so that a repository does not fill the disk.
struct Room {
    files: usize,
    bytes: u64,
}

impl Default for Room {
    fn default() -> Self {
        Self { files: MOST_FILES, bytes: MOST_BYTES }
    }
}

impl Room {
    fn take(&mut self, bytes: u64) -> Result<()> {
        ensure!(self.files > 0 && self.bytes >= bytes, "it is too large for a block: 2000 files or 50 MB at most");
        (self.files, self.bytes) = (self.files - 1, self.bytes - bytes);
        Ok(())
    }
}

/// Copies files and folders, and nothing else: a link could lead anywhere.
fn carry(from: &Path, to: &Path, room: &mut Room) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)?.flatten() {
        let name = entry.file_name();
        let (kind, said) = (entry.file_type()?, name.to_string_lossy());
        if said.starts_with('.') || ASIDE.contains(&&*said) {
            continue;
        }
        if kind.is_dir() {
            carry(&entry.path(), &to.join(&name), room)?;
        } else if kind.is_file() {
            room.take(entry.metadata()?.len())?;
            std::fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}

fn unpack(archive: &Path, to: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?).context("it is no folder and no zip archive")?;
    let mut room = Room::default();
    for ix in 0..zip.len() {
        let mut entry = zip.by_index(ix)?;
        // One that leads out of the archive has no such name.
        let Some(name) = entry.enclosed_name().filter(|_| entry.is_file() && !entry.is_symlink()) else { continue };
        let place = to.join(name);
        std::fs::create_dir_all(place.parent().context("it has no place")?)?;
        let mut bytes = Vec::new();
        // What it says about its size is not believed.
        entry.by_ref().take(room.bytes + 1).read_to_end(&mut bytes)?;
        room.take(bytes.len() as u64)?;
        std::fs::write(place, bytes)?;
    }
    Ok(())
}

fn files(folder: &Path, at: &Path, all: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(folder.join(at))?.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || ASIDE.contains(&&*name) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            files(folder, &at.join(name), all)?;
        } else if kind.is_file() {
            ensure!(all.len() < MOST_FILES, "it has more than {MOST_FILES} files");
            all.push(at.join(name));
        }
    }
    Ok(())
}

pub fn print_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn prints(folder: &Path) -> Result<BTreeMap<String, String>> {
    let mut all = Vec::new();
    files(folder, Path::new(""), &mut all)?;
    let print = |path: PathBuf| {
        let bytes = std::fs::read(folder.join(&path))?;
        Ok((path.to_string_lossy().replace('\\', "/"), print_of(&bytes)))
    };
    all.into_iter().map(print).collect()
}

/// Where a block came from, if it was got here.
pub fn source(folder: &Path) -> Option<Source> {
    serde_json::from_slice(&std::fs::read(folder.join(SOURCE)).ok()?).ok()
}

pub fn write_source(folder: &Path, source: &Source) -> Result<()> {
    Ok(std::fs::write(folder.join(SOURCE), serde_json::to_vec_pretty(source)?)?)
}

/// Files that are not as they came: the user, or an agent, has worked on them.
pub fn changed(folder: &Path, source: &Source) -> Vec<String> {
    let is_as_it_came = |(name, print): &(&String, &String)| {
        std::fs::read(folder.join(name)).is_ok_and(|bytes| print_of(&bytes) == **print)
    };
    source.files.iter().filter(|one| !is_as_it_came(one)).map(|(name, _)| name.clone()).collect()
}

/// Puts it among the blocks of the user, under a name that nobody has yet.
pub fn install(got: &Got, blocks: &Path, name: Option<&str>) -> Result<String> {
    let id = name.map_or_else(|| got.id.clone(), slug);
    ensure!(is_id(&id), "it needs a name; say one with --as");
    ensure!(!blocks.join(&id).exists(), "there is a block “{id}” already; give this one another name with --as");
    ensure!(
        super::own::ALL.iter().all(|(own, _)| *own != id),
        "“{id}” is one of Tive's own; use another name with --as"
    );
    settle(got, blocks, &id)?;
    Ok(id)
}

/// All of it at once: nobody ever finds half a block.
fn settle(got: &Got, blocks: &Path, id: &str) -> Result<()> {
    write_source(&got.place, &got.source)?;
    std::fs::create_dir_all(blocks)?;
    // On the disk of the blocks first, as only there it can be moved in one step. The dot hides it.
    let near = blocks.join(format!(".{id}-{}", uuid::Uuid::new_v4().simple()));
    let moved = carry(&got.place, &near, &mut Room::default())
        .and_then(|()| Ok(std::fs::copy(got.place.join(SOURCE), near.join(SOURCE)).map(drop)?))
        .and_then(|()| Ok(std::fs::rename(&near, blocks.join(id))?));
    if moved.is_err() {
        std::fs::remove_dir_all(&near).ok();
    }
    moved
}

fn before(blocks: &Path, id: &str) -> PathBuf {
    blocks.with_file_name("plugins-before").join(id)
}

/// Takes the newer one, and keeps the one there was, to go back to.
pub fn replace(got: &Got, blocks: &Path, id: &str) -> Result<()> {
    let (place, kept) = (blocks.join(id), before(blocks, id));
    std::fs::create_dir_all(kept.parent().context("it has no place")?)?;
    std::fs::remove_dir_all(&kept).ok();
    std::fs::rename(&place, &kept)?;
    settle(got, blocks, id).inspect_err(|_| drop(std::fs::rename(&kept, &place)))
}

pub fn has_before(blocks: &Path, id: &str) -> bool {
    before(blocks, id).join("plugin.json").is_file()
}

/// Goes back to the one before. Doing it twice is where one was.
pub fn go_back(blocks: &Path, id: &str) -> Result<()> {
    let (place, kept) = (blocks.join(id), before(blocks, id));
    ensure!(has_before(blocks, id), "there is none before it");
    let aside = kept.with_file_name(format!(".{id}-aside"));
    std::fs::remove_dir_all(&aside).ok();
    std::fs::rename(&place, &aside)?;
    std::fs::rename(&kept, &place).inspect_err(|_| drop(std::fs::rename(&aside, &place)))?;
    Ok(std::fs::rename(&aside, &kept)?)
}

/// One file with all of a block, for others to add. Nothing of the user's own data is in it.
pub fn pack(folder: &Path, id: &str, to: &Path) -> Result<PathBuf> {
    Manifest::read(folder)?;
    let mut all = Vec::new();
    files(folder, Path::new(""), &mut all)?;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for path in all {
        let name = format!("{id}/{}", path.to_string_lossy().replace('\\', "/"));
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(&std::fs::read(folder.join(path))?)?;
    }
    let bytes = zip.finish()?.into_inner();
    std::fs::create_dir_all(to)?;
    let free = |n: usize| to.join(if n == 0 { format!("{id}.zip") } else { format!("{id} {}.zip", n + 1) });
    let place = (0..1000).map(free).find(|path| !path.exists()).context("there are too many of that name")?;
    std::fs::write(&place, bytes)?;
    Ok(place)
}

/// Reads a list of blocks. One that is odd is left out, and the others stay.
pub fn entries(list: &Value) -> Vec<Entry> {
    let read = |one: &Value| {
        let mut entry: Entry = serde_json::from_value(one.clone()).ok()?;
        entry.address.check().ok()?;
        for text in [&mut entry.name, &mut entry.description, &mut entry.by, &mut entry.version] {
            *text = text.chars().filter(|c| !c.is_control()).take(300).collect();
        }
        let is_whole = is_id(&entry.id) && entry.address.is_git() && is_commit(&entry.commit);
        is_whole.then_some(entry)
    };
    list["blocks"].as_array().into_iter().flatten().take(5000).filter_map(read).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("tive-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&folder).unwrap();
        folder.canonicalize().unwrap()
    }

    fn write(folder: &Path, files: &[(&str, &str)]) {
        for (name, text) in files {
            let place = folder.join(name);
            std::fs::create_dir_all(place.parent().unwrap()).unwrap();
            std::fs::write(place, text).unwrap();
        }
    }

    const CLOCK: &str = r#"{"name": "Clock", "run": "main.ts", "may": []}"#;

    #[test]
    fn addresses_as_people_write_them() {
        let read = |said: &str| Address::parse(said).map(|a| (a.from, a.reference, a.path)).ok();
        let is = |from: &str, reference: &str, path: &str| Some((from.into(), reference.into(), path.into()));
        let ada = "https://github.com/ada/blocks";
        assert_eq!(read("ada/blocks"), is(ada, "", ""));
        assert_eq!(read(ada), is(ada, "", ""));
        assert_eq!(read("github.com/ada/blocks/clock"), is(ada, "", "clock"));
        assert_eq!(read("https://github.com/ada/blocks/tree/main/a/clock/"), is(ada, "main", "a/clock"));
        assert_eq!(read("https://github.com/ada/blocks/blob/main/clock/plugin.json"), is(ada, "main", "clock"));
        assert_eq!(read("ada/blocks#v2"), is(ada, "v2", ""));
        assert_eq!(read("https://git.example/x.git#v1"), is("https://git.example/x.git", "v1", ""));
        for odd in
            ["", "clock", "http://a.b/c", "ext::sh -c id", "--upload-pack=x/y", "a/b#--x", "a/b/../c", "file:///a"]
        {
            assert_eq!(read(odd), None, "{odd}");
        }
    }

    #[test]
    fn one_is_got_changed_replaced_and_taken_back() {
        let (from, home) = (folder("from"), folder("home"));
        let blocks = home.join("plugins");
        write(
            &from,
            &[("clock/plugin.json", CLOCK), ("clock/main.ts", "one"), ("clock/.git/x", ""), ("README.md", "")],
        );
        let address = Address::parse(from.to_str().unwrap()).unwrap();
        let got = get(&address, None).unwrap();
        assert_eq!((&*got.id, &*got.source.address.path), ("clock", "clock"));
        assert_eq!(install(&got, &blocks, None).unwrap(), "clock");
        assert!(install(&got, &blocks, None).is_err() && install(&got, &blocks, Some("files")).is_err());
        assert!(!blocks.join("clock/.git").exists() && std::fs::read_dir(&blocks).unwrap().count() == 1);
        let room = got.room.clone();
        drop(got);
        assert!(!room.exists());

        let place = blocks.join("clock");
        assert!(changed(&place, &source(&place).unwrap()).is_empty());
        write(&place, &[("main.ts", "mine")]);
        assert_eq!(changed(&place, &source(&place).unwrap()), ["main.ts"]);

        write(&from, &[("clock/main.ts", "two")]);
        replace(&get(&source(&place).unwrap().address, None).unwrap(), &blocks, "clock").unwrap();
        let now = || std::fs::read_to_string(place.join("main.ts")).unwrap();
        assert_eq!(now(), "two");
        go_back(&blocks, "clock").unwrap();
        assert_eq!(now(), "mine");
        go_back(&blocks, "clock").unwrap();
        assert_eq!(now(), "two");

        // Packed up, it can be added again, by another name.
        let packed = pack(&place, "clock", &home).unwrap();
        let got = get(&Address::parse(packed.to_str().unwrap()).unwrap(), None).unwrap();
        assert_eq!(install(&got, &blocks, Some("My Clock")).unwrap(), "my-clock");

        write(&from, &[("other/plugin.json", CLOCK)]);
        let why = get(&address, None).err().unwrap().to_string();
        assert!(why.contains("clock, other"), "{why}");
        [from, home].iter().for_each(|folder| std::fs::remove_dir_all(folder).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn links_and_names_that_lead_out_are_left_out() {
        let from = folder("odd");
        write(&from, &[("plugin.json", CLOCK)]);
        std::os::unix::fs::symlink("/etc", from.join("etc")).unwrap();
        std::os::unix::fs::symlink("/etc/hosts", from.join("hosts")).unwrap();
        let got = get(&Address::parse(from.to_str().unwrap()).unwrap(), None).unwrap();
        assert_eq!(got.source.files.keys().collect::<Vec<_>>(), ["plugin.json"]);

        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for name in ["../../out.txt", "/abs.txt", "a/plugin.json"] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(CLOCK.as_bytes()).unwrap();
        }
        let archive = from.join("a.zip");
        std::fs::write(&archive, zip.finish().unwrap().into_inner()).unwrap();
        let got = get(&Address::parse(archive.to_str().unwrap()).unwrap(), None).unwrap();
        assert_eq!(got.id, "a");
        assert!(!std::env::temp_dir().join("out.txt").exists());
        std::fs::remove_dir_all(from).unwrap();
    }

    #[test]
    fn a_list_only_has_what_is_pinned() {
        let one = |id: &str, from: &str, commit: &str| json!({"id": id, "name": "A\u{1b}[2J", "from": from, "commit": commit});
        let commit = "a".repeat(40);
        let list = json!({"blocks": [one("a", "https://github.com/a/b", &commit), one("b", "https://github.com/a/b", "main"),
            one("../c", "https://github.com/a/b", &commit), one("d", "/etc", &commit), "odd"]});
        let all = entries(&list);
        assert_eq!((all.len(), &*all[0].name), (1, "A[2J"));
    }
}
