//! Newer versions of Tive: looking for one, getting it, putting it in place of this
//! one, and going back. A list (`latest.json`, or `latest-preview.json`) says what
//! there is; it counts only with a signature by a key that this build knows.
//!
//! Only a build that was given an address (`TIVE_UPDATES`) and keys
//! (`TIVE_UPDATE_KEYS`) looks at all. There are several keys, so that one can be
//! replaced: a version signed by the old one brings the new one along.

use std::path::{Path, PathBuf};
use std::process::Command;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use sha2::Digest as _;

/// Which versions one gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    /// What is to become the next one, for those who want to try it.
    Preview,
}

/// How much happens without asking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    /// Nothing is looked for.
    Never,
    /// Only says that there is one.
    Tells,
    /// Gets it, and puts it in place once nothing is busy.
    #[default]
    Itself,
}

/// Where the list is, and who may sign it.
#[derive(Clone, Debug)]
pub struct Feed {
    pub address: String,
    pub keys: Vec<iroh::PublicKey>,
}

impl Feed {
    /// That of this build. None if it was given none.
    pub fn ours() -> Option<Self> {
        // To try it. Never in what others get: there, only the keys built in count.
        #[cfg(debug_assertions)]
        if let (Ok(address), Ok(keys)) = (std::env::var("TIVE_UPDATES"), std::env::var("TIVE_UPDATE_KEYS")) {
            return Self::of(&address, &keys);
        }
        Self::of(option_env!("TIVE_UPDATES")?, option_env!("TIVE_UPDATE_KEYS")?)
    }

    pub fn of(address: &str, keys: &str) -> Option<Self> {
        let keys: Vec<_> = keys.split([',', ' ']).filter_map(|key| key.trim().parse().ok()).collect();
        let address = address.trim_end_matches("latest.json").trim_end_matches('/');
        (!keys.is_empty() && !address.is_empty()).then(|| Self { address: address.to_owned(), keys })
    }

    fn list(&self, channel: Channel) -> String {
        let name = if channel == Channel::Preview { "latest-preview.json" } else { "latest.json" };
        format!("{}/{name}", self.address)
    }
}

/// What the list says, as text that is signed.
#[derive(Debug, Serialize, Deserialize)]
struct Signed {
    /// [`Latest`] as JSON.
    latest: String,
    /// By any of the keys, in base64.
    signatures: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Latest {
    pub version: String,
    /// In a few words, for people.
    pub news: String,
    /// By what it is for: `macos-aarch64`, `linux-x86_64-bridge`.
    pub files: std::collections::BTreeMap<String, File>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct File {
    pub file: String,
    pub sha256: String,
}

/// A version to get.
#[derive(Clone, Debug, PartialEq)]
pub struct Newer {
    pub version: String,
    pub news: String,
    pub address: String,
    sha256: String,
}

type Outcome<T> = Result<T, String>;

/// Numbers compare as numbers. `1.2.0-3` is before `1.2.0`, and after `1.2.0-2`.
pub fn is_newer(version: &str, than: &str) -> bool {
    let parts = |version: &str| {
        let (numbers, step) = version.split_once('-').map_or((version, None), |(numbers, step)| (numbers, Some(step)));
        let mut numbers: Vec<u32> = numbers.split('.').map(|part| part.parse().unwrap_or(0)).collect();
        numbers.resize(4, 0);
        (numbers, step.map_or(u32::MAX, |step| step.parse().unwrap_or(0)))
    };
    parts(version) > parts(than)
}

/// What this build is called in the list: the app, or the bridge alone.
pub fn kind(bridge: bool) -> String {
    let end = if bridge { "-bridge" } else { "" };
    format!("{}-{}{end}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Signs what is to be the list.
pub fn sign(latest: &Latest, keys: &[[u8; 32]]) -> String {
    let latest = serde_json::to_string(latest).unwrap_or_default();
    let sign =
        |key: &[u8; 32]| BASE64_STANDARD.encode(iroh::SecretKey::from_bytes(key).sign(latest.as_bytes()).to_bytes());
    let signatures = keys.iter().map(sign).collect();
    serde_json::to_string(&Signed { latest, signatures }).unwrap_or_default()
}

fn read(list: &[u8], keys: &[iroh::PublicKey]) -> Outcome<Latest> {
    let signed: Signed = serde_json::from_slice(list).map_err(|_| "that is no list of versions")?;
    let is_ours = signed.signatures.iter().any(|signature| {
        let bytes = BASE64_STANDARD.decode(signature).ok().and_then(|bytes| <[u8; 64]>::try_from(bytes).ok());
        let signature = bytes.map(|bytes| iroh::Signature::from_bytes(&bytes));
        signature
            .is_some_and(|signature| keys.iter().any(|key| key.verify(signed.latest.as_bytes(), &signature).is_ok()))
    });
    if !is_ours {
        return Err("the list of versions is not signed by a key that is known here".into());
    }
    serde_json::from_str(&signed.latest).map_err(|error| error.to_string())
}

fn curl(args: &[&str]) -> Outcome<Vec<u8>> {
    let mut command = Command::new("curl");
    command.args(["-fsSL", "--proto", "=https,http", "--proto-redir", "=https"]).args(args);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let ran = command.output().map_err(|error| format!("curl does not start: {error}"))?;
    match ran.status.success() {
        true => Ok(ran.stdout),
        false => Err(String::from_utf8_lossy(&ran.stderr).trim().to_owned()),
    }
}

/// What there is that is newer than `current`, for whatever `kind` says it is for.
pub fn look(feed: &Feed, channel: Channel, kind: &str, current: &str) -> Outcome<Option<Newer>> {
    let list = curl(&["--max-time", "15", "--max-filesize", "1000000", &feed.list(channel)])?;
    let latest = read(&list, &feed.keys)?;
    let mut latest = Some(latest);
    // Whoever tries the next one also gets the one after it that is for all.
    if channel == Channel::Preview
        && let Ok(stable) = curl(&["--max-time", "15", "--max-filesize", "1000000", &feed.list(Channel::Stable)])
        && let Ok(stable) = read(&stable, &feed.keys)
        && latest.as_ref().is_some_and(|preview| is_newer(&stable.version, &preview.version))
    {
        latest = Some(stable);
    }
    let latest = latest.filter(|latest| is_newer(&latest.version, current));
    let newer = latest.and_then(|latest| {
        let File { file, sha256 } = latest.files.get(kind)?.clone();
        // Nothing but a name beside the list.
        let is_name = !file.is_empty() && file.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
        is_name.then(|| Newer {
            version: latest.version,
            news: latest.news,
            address: format!("{}/{file}", feed.address),
            sha256,
        })
    });
    Ok(newer)
}

/// Gets it into a folder, if it is not there yet. Returns the file, which is the one
/// that was meant.
pub fn get(newer: &Newer, folder: &Path) -> Outcome<PathBuf> {
    let failed = |error: std::io::Error| error.to_string();
    let name = newer.address.rsplit('/').next().unwrap_or("tive");
    let file = folder.join(name);
    if is_it(&file, &newer.sha256) {
        return Ok(file);
    }
    std::fs::create_dir_all(folder).map_err(failed)?;
    // Only the last one is worth the room.
    for old in std::fs::read_dir(folder).map_err(failed)?.flatten().filter(|old| old.path().is_file()) {
        std::fs::remove_file(old.path()).ok();
    }
    let partial = folder.join(format!("{name}.part"));
    curl(&["--max-time", "1800", "-o", &partial.to_string_lossy(), &newer.address])?;
    if !is_it(&partial, &newer.sha256) {
        std::fs::remove_file(&partial).ok();
        return Err("what came is not what the list says, so it was thrown away".into());
    }
    std::fs::rename(&partial, &file).map_err(failed)?;
    Ok(file)
}

fn is_it(file: &Path, sha256: &str) -> bool {
    let Ok(mut file) = std::fs::File::open(file) else { return false };
    let mut sum = sha2::Sha256::new();
    if std::io::copy(&mut file, &mut sum).is_err() {
        return false;
    }
    let sum: String = sum.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    sum.eq_ignore_ascii_case(sha256)
}

/// Puts a program, or a folder that is one, in the place of another, which is kept.
/// If anything fails, all is as it was.
pub fn replace(new: &Path, place: &Path, before: &Path) -> Outcome<()> {
    let failed = |error: std::io::Error| error.to_string();
    let remove = |path: &Path| if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    before.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(failed)?;
    // Beside its place first: from another disk it could not be put there in one step.
    let name = place.file_name().ok_or("no place for it")?.to_string_lossy().into_owned();
    let ready = place.with_file_name(format!(".{name}.new"));
    let old = place.with_file_name(format!(".{name}.old"));
    if ready.exists() {
        remove(&ready).map_err(failed)?;
    }
    if old.exists() {
        // It was cut off in the middle.
        if place.exists() { remove(&old).map_err(failed)? } else { std::fs::rename(&old, place).map_err(failed)? }
    }
    copy(new, &ready)?;
    std::fs::rename(place, &old).map_err(failed)?;
    if let Err(error) = std::fs::rename(&ready, place) {
        std::fs::rename(&old, place).ok();
        return Err(error.to_string());
    }
    // From here on the new one is there; that the old one is kept is a kindness.
    if before.exists() {
        remove(before).ok();
    }
    if std::fs::rename(&old, before).is_err() {
        copy(&old, before).ok();
        remove(&old).ok();
    }
    Ok(())
}

/// The one before takes the place back, and the other way round, so that one can
/// change one's mind again.
pub fn go_back(place: &Path, before: &Path) -> Outcome<()> {
    if !before.exists() {
        return Err("the version before this one was not kept".into());
    }
    let away = before.with_extension("going-back");
    std::fs::rename(before, &away).map_err(|error| error.to_string())?;
    let done = replace(&away, place, before);
    match (&done, away.is_dir()) {
        (Err(_), _) => std::fs::rename(&away, before).ok(),
        (_, true) => std::fs::remove_dir_all(&away).ok(),
        (_, false) => std::fs::remove_file(&away).ok(),
    };
    done
}

/// With all that a program is, such as links in the folder of a Mac app.
fn copy(from: &Path, to: &Path) -> Outcome<()> {
    if !from.is_dir() {
        return std::fs::copy(from, to).map(drop).map_err(|error| error.to_string());
    }
    let program = if cfg!(target_os = "macos") { "ditto" } else { "cp" };
    let mut command = Command::new(program);
    if program == "cp" {
        command.arg("-a");
    }
    let ran = command.arg(from).arg(to).output().map_err(|error| error.to_string())?;
    if ran.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&ran.stderr).trim().to_owned()) }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn scratch() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("tive-update-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Gives what is in a folder to whoever asks, as a server for downloads.
    fn serve(folder: PathBuf) -> String {
        use std::io::{BufRead as _, Write as _};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                let mut line = String::new();
                std::io::BufReader::new(&stream).read_line(&mut line).unwrap();
                let name = line.split(' ').nth(1).unwrap().trim_start_matches('/').to_owned();
                let (status, body) = match std::fs::read(folder.join(name)) {
                    Ok(body) => ("200 OK", body),
                    Err(_) => ("404 Not Found", Vec::new()),
                };
                write!(stream, "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).ok();
                stream.write_all(&body).ok();
            }
        });
        address
    }

    fn sum(bytes: &[u8]) -> String {
        sha2::Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn latest(version: &str, bytes: &[u8]) -> Latest {
        let file = File { file: format!("tive-{version}"), sha256: sum(bytes) };
        Latest { version: version.into(), news: "Faster".into(), files: [("here".to_owned(), file)].into() }
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("3.10.0", "3.9.1") && !is_newer("3.0.0", "3.0.0") && !is_newer("2.9", "3.0.0"));
        assert!(is_newer("1.2.0", "1.2.0-7") && is_newer("1.2.0-10", "1.2.0-9") && is_newer("1.2.0-1", "1.1.9"));
        assert!(!is_newer("1.2", "1.2.0"));
    }

    #[test]
    fn only_what_is_signed_and_whole_is_taken() {
        let folder = scratch();
        let (key, other) = ([1; 32], [2; 32]);
        let known = crate::remote::public(&key);
        let feed = Feed::of(&serve(folder.clone()), &known).unwrap();
        let put = |name: &str, body: &str| std::fs::write(folder.join(name), body).unwrap();
        let look = |channel| look(&feed, channel, "here", "1.0.0");
        std::fs::write(folder.join("tive-1.1.0"), "new").unwrap();
        put("latest.json", &sign(&latest("1.1.0", b"new"), &[key]));
        let newer = look(Channel::Stable).unwrap().unwrap();
        assert_eq!((&*newer.version, &*newer.news), ("1.1.0", "Faster"));
        let got = get(&newer, &folder.join("got")).unwrap();
        assert_eq!(std::fs::read(&got).unwrap(), b"new");
        // Another file under its name.
        std::fs::write(folder.join("tive-1.1.0"), "evil").unwrap();
        std::fs::write(&got, "evil").unwrap();
        assert!(get(&newer, &folder.join("got")).unwrap_err().contains("not what the list says"));
        assert_eq!(std::fs::read_dir(folder.join("got")).unwrap().count(), 0);
        // A key that nobody here knows, alone and beside a known one, as when it is replaced.
        put("latest.json", &sign(&latest("1.1.0", b"new"), &[other]));
        assert!(look(Channel::Stable).unwrap_err().contains("not signed"));
        put("latest.json", &sign(&latest("1.1.0", b"new"), &[other, key]));
        assert!(look(Channel::Stable).unwrap().is_some());
        // Changed after it was signed.
        put("latest.json", &sign(&latest("1.1.0", b"new"), &[key]).replace("1.1.0", "9.1.0"));
        assert!(look(Channel::Stable).is_err());
        // Older, or for others.
        put("latest.json", &sign(&latest("0.9.0", b"new"), &[key]));
        assert_eq!(look(Channel::Stable), Ok(None));
        // Whoever tries the next one gets the later of both.
        put("latest-preview.json", &sign(&latest("1.2.0-1", b"new"), &[key]));
        assert_eq!(look(Channel::Preview).unwrap().unwrap().version, "1.2.0-1");
        put("latest.json", &sign(&latest("1.2.0", b"new"), &[key]));
        assert_eq!(look(Channel::Preview).unwrap().unwrap().version, "1.2.0");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_program_is_replaced_and_comes_back() {
        let folder = scratch();
        let make = |name: &str, says: &str| {
            let app = folder.join(name).join("Contents");
            std::fs::create_dir_all(&app).unwrap();
            std::fs::write(app.join("program"), says).unwrap();
            std::os::unix::fs::symlink("program", app.join("link")).unwrap();
            folder.join(name)
        };
        let (place, new) = (make("Tive.app", "one"), make("new/Tive.app", "two"));
        let before = folder.join("kept/before/Tive.app");
        let says = |app: &Path| std::fs::read_to_string(app.join("Contents/link")).unwrap();
        replace(&new, &place, &before).unwrap();
        assert_eq!((says(&place), says(&before)), ("two".into(), "one".into()));
        go_back(&place, &before).unwrap();
        assert_eq!((says(&place), says(&before)), ("one".into(), "two".into()));
        go_back(&place, &before).unwrap();
        assert_eq!(says(&place), "two");
        // Nothing to put there: it stays as it is.
        assert!(replace(&folder.join("nothing"), &place, &before).is_err());
        assert_eq!((says(&place), says(&before)), ("two".into(), "one".into()));
        // Cut off after the first step of the last time.
        std::fs::rename(&place, folder.join(".Tive.app.old")).unwrap();
        replace(&make("newer/Tive.app", "three"), &place, &before).unwrap();
        assert_eq!((says(&place), says(&before)), ("three".into(), "two".into()));
        let left = std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .filter(|file| file.file_name().to_string_lossy().starts_with('.'));
        assert_eq!(left.count(), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
