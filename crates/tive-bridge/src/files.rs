//! The files of a project: finding, listing, reading and saving them.

use std::collections::HashSet;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::UNIX_EPOCH;

use anyhow::{Context as _, Result, ensure};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

const LARGEST_TEXT: u64 = 2 << 20;
const LARGEST_PICTURE: u64 = 20 << 20;
const PART: u64 = 1 << 20;

const MOST: usize = 40;
/// Files looked at in a folder without git.
const WALKED: usize = 20_000;

/// Paths that fit `query`, best first, relative to `folder`.
/// Git is only asked in a folder that is trusted.
pub fn find(folder: &Path, query: &str, trusted: bool) -> Vec<String> {
    let query = query.to_lowercase();
    let mut found: Vec<_> =
        all(folder, trusted).into_iter().filter_map(|path| Some((rank(&path, &query)?, path))).collect();
    found.sort();
    found.truncate(MOST);
    found.into_iter().map(|(_, path)| path).collect()
}

/// Every file of a project, as far as it was looked at.
pub fn all(folder: &Path, trusted: bool) -> Vec<String> {
    if trusted { list(folder) } else { walk(folder) }
}

/// Where something is: in the project, or anywhere if the path says so itself.
/// Whoever asks is the user, who can look at anything in a terminal as well; but
/// what looks like a file of the project must be one.
fn find_place(folder: &Path, path: &str) -> Result<PathBuf> {
    match Path::new(path).is_absolute() || path.starts_with("~/") {
        true => crate::config::real(&crate::media::place(path)?).context("it is not there any more"),
        false => inside(folder, path),
    }
}

/// A path below `folder`, wherever links in it lead.
fn inside(folder: &Path, path: &str) -> Result<PathBuf> {
    let folder = crate::config::real(&folder)?;
    let path = crate::config::real(&folder.join(path)).context("it is not there any more")?;
    ensure!(path.starts_with(&folder), "it is outside of the project");
    Ok(path)
}

fn modified(path: &Path) -> Result<u64> {
    Ok(path.metadata()?.modified()?.duration_since(UNIX_EPOCH)?.as_millis() as u64)
}

/// What is in one folder of a project: folders first, then by name.
pub fn entries(folder: &Path, path: &str, trusted: bool) -> Result<Value> {
    let at = inside(folder, path)?;
    let mut entries: Vec<_> = std::fs::read_dir(&at)?
        .flatten()
        .map(|entry| (!entry.path().is_dir(), entry.file_name().to_string_lossy().into_owned()))
        .filter(|(_, name)| name != ".git" && name != ".DS_Store")
        .collect();
    entries.sort_by_key(|(is_file, name)| (*is_file, name.to_lowercase()));
    let ignored = match trusted {
        true => ignored(folder, Path::new(path), entries.iter().map(|(_, name)| &**name)),
        false => HashSet::new(),
    };
    let entries = entries
        .iter()
        .map(|(is_file, name)| json!({"name": name, "isDir": !is_file, "ignored": ignored.contains(name)}));
    Ok(json!({"path": path, "entries": entries.collect::<Vec<_>>()}))
}

/// Asked from the project: a folder further down may only look like a repository.
fn ignored<'a>(project: &Path, at: &Path, names: impl Iterator<Item = &'a str>) -> HashSet<String> {
    let names = names.map(|name| at.join(name).to_string_lossy().into_owned()).collect::<Vec<_>>().join("\0");
    let asked = || -> std::io::Result<Vec<u8>> {
        let mut git = crate::git::git(project);
        // It knows no other kind of pattern than plain paths.
        git.env_remove("GIT_LITERAL_PATHSPECS").args(["check-ignore", "-z", "--stdin"]);
        let mut git = git.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        // On a thread, or both sides could wait for each other.
        let mut input = git.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
        let writing = std::thread::spawn(move || input.write_all(names.as_bytes()));
        let output = git.wait_with_output()?;
        writing.join().ok();
        Ok(output.stdout)
    };
    let output = asked().unwrap_or_default();
    let output = String::from_utf8_lossy(&output);
    let names = output.split('\0').filter_map(|path| Path::new(path).file_name());
    names.map(|name| name.to_string_lossy().into_owned()).collect()
}

fn picture(path: &Path) -> Option<&'static str> {
    Some(match path.extension()?.to_str()?.to_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        _ => return None,
    })
}

/// A picture anywhere on this computer: agents keep theirs in `/tmp` and such.
/// Its type and base64.
pub fn any_picture(path: &Path) -> Option<(&'static str, String)> {
    let mime = picture(path)?;
    let about = path.metadata().ok()?;
    // Opening a pipe would wait for ever.
    let fits = about.is_file() && about.len() <= LARGEST_PICTURE;
    fits.then(|| std::fs::read(path).ok())?.map(|bytes| (mime, BASE64_STANDARD.encode(bytes)))
}

/// Writes a picture down that was pasted into a terminal, and says where.
/// None is kept for longer than a week.
pub fn keep_picture(folder: &Path, command: &Value) -> Result<String> {
    const KEPT: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);
    let extension = match command["mimeType"].as_str().unwrap_or_default() {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => anyhow::bail!("use PNG, JPEG, WebP or GIF"),
    };
    let data = command["data"].as_str().unwrap_or_default();
    ensure!(data.len() as u64 <= LARGEST_PICTURE / 3 * 4 + 4, "it is too large");
    let bytes = BASE64_STANDARD.decode(data).ok().filter(|bytes| !bytes.is_empty()).context("it is damaged")?;
    crate::config::private_folder(folder)?;
    for old in std::fs::read_dir(folder)?.flatten() {
        let age = old.metadata().and_then(|about| about.modified()).ok().and_then(|then| then.elapsed().ok());
        if age.is_some_and(|age| age > KEPT) {
            std::fs::remove_file(old.path()).ok();
        }
    }
    let path = folder.join(format!("{}.{extension}", uuid::Uuid::new_v4().simple()));
    crate::config::write_private(&path, &bytes)?;
    Ok(path.to_string_lossy().into_owned())
}

/// A smaller copy of a picture, if it is large to send to a phone, with sides
/// of at most so many pixels. Type and base64, as given.
pub fn shrunk(mime: &str, data: &str, most: u32) -> Option<(String, String)> {
    use image::ImageDecoder as _;
    const FINE: usize = 400 << 10;
    // What moves would stop doing so.
    if data.len() <= FINE || mime == "image/gif" {
        return None;
    }
    let bytes = std::io::Cursor::new(BASE64_STANDARD.decode(data).ok()?);
    let mut decoder = image::ImageReader::new(bytes).with_guessed_format().ok()?.into_decoder().ok()?;
    // Cameras note which way is up instead of turning the picture.
    let turned = decoder.orientation().ok()?;
    let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(turned);
    if picture.width().max(picture.height()) > most {
        picture = picture.resize(most, most, image::imageops::FilterType::Triangle);
    }
    let is_clear = picture.color().has_alpha() && picture.to_rgba8().pixels().any(|pixel| pixel[3] < 255);
    let mut out = std::io::Cursor::new(Vec::new());
    let mime = if is_clear {
        picture.write_to(&mut out, image::ImageFormat::Png).ok()?;
        "image/png"
    } else {
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
        picture.to_rgb8().write_with_encoder(encoder).ok()?;
        "image/jpeg"
    };
    let smaller = BASE64_STANDARD.encode(out.into_inner());
    (smaller.len() < data.len()).then(|| (mime.to_owned(), smaller))
}

/// The same as part of a message.
pub fn picture_part(path: &Path) -> Option<Value> {
    let (mime, data) = any_picture(path)?;
    Some(json!({"type": "image", "mimeType": mime, "data": data}))
}

/// A file to look at: `text`, or `data` and `mime` of a picture, or neither.
///
/// With `by_address`, whoever asks gets pictures and all else that is no text by HTTP.
pub fn read(folder: &Path, path: &str, by_address: bool) -> Result<Value> {
    let at = find_place(folder, path)?;
    ensure!(at.is_file(), "it is not a file");
    let size = at.metadata()?.len();
    let mime = crate::media::mime(&at.to_string_lossy());
    let mut file = json!({"path": path, "at": at, "kind": mime, "size": size, "modified": modified(&at)?});
    let is_shown = ["image/", "video/", "audio/", "application/pdf"].iter().any(|kind| mime.starts_with(kind));
    if by_address && is_shown && mime != "image/svg+xml" {
        return Ok(file);
    }
    if let Some(mime) = picture(&at).filter(|_| size <= LARGEST_PICTURE) {
        file["mime"] = mime.into();
        file["data"] = BASE64_STANDARD.encode(std::fs::read(&at)?).into();
    } else if size <= LARGEST_TEXT
        && let Ok(text) = String::from_utf8(std::fs::read(&at)?)
        && !text.contains('\0')
    {
        file["text"] = text.into();
    }
    Ok(file)
}

/// One part of a file, for whoever wants all of it; the next starts where it ends.
pub fn part(folder: &Path, path: &str, from: u64) -> Result<Value> {
    let at = find_place(folder, path)?;
    ensure!(at.is_file(), "it is not a file");
    let mut file = std::fs::File::open(&at)?;
    file.seek(SeekFrom::Start(from))?;
    let mut data = Vec::new();
    file.take(PART).read_to_end(&mut data)?;
    Ok(json!({"path": path, "from": from, "size": at.metadata()?.len(), "modified": modified(&at)?,
        "data": BASE64_STANDARD.encode(data)}))
}

/// Saves a file that is as it was when read, so that nobody's work is lost.
/// Without `read_at` it goes over whatever is there, as the user said so.
pub fn write(folder: &Path, path: &str, text: &str, read_at: Option<u64>) -> Result<Value> {
    let at = find_place(folder, path)?;
    if read_at.is_some_and(|read_at| modified(&at).ok() != Some(read_at)) {
        return Ok(json!({"path": path, "changed": true, "problem": "it was changed by someone else meanwhile"}));
    }
    // In place, which keeps its permissions and links to it.
    std::fs::write(&at, text)?;
    Ok(json!({"path": path, "modified": modified(&at)?}))
}

/// What git knows of, and new files it does not ignore.
fn list(folder: &Path) -> Vec<String> {
    let listed =
        crate::git::git(folder).args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"]).output();
    match listed {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout);
            text.split('\0').filter(|path| !path.is_empty()).map(str::to_owned).collect()
        }
        _ => walk(folder),
    }
}

fn walk(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut folders = std::collections::VecDeque::from([root.to_owned()]);
    let mut seen = 0;
    while let Some(folder) = folders.pop_front() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            seen += 1;
            if seen > WALKED {
                return files;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || matches!(&*name, "node_modules" | "target" | "Library") {
                continue;
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push_back(entry.path()),
                Ok(kind) if kind.is_file() => {
                    files.extend(entry.path().strip_prefix(root).ok().map(|path| path.to_string_lossy().into_owned()));
                }
                _ => {}
            }
        }
    }
    files
}

/// Lower is better: the name starts with it, the name has it, the path has it,
/// or its letters come in this order. Among equals, short paths first.
fn rank(path: &str, query: &str) -> Option<(u8, usize)> {
    let path = path.to_lowercase();
    let name = path.rsplit('/').next().unwrap_or(&path);
    let rank = match () {
        () if name.starts_with(query) => 0,
        () if name.contains(query) => 1,
        () if path.contains(query) => 2,
        () => {
            let mut letters = path.chars();
            query.chars().all(|wanted| letters.any(|letter| letter == wanted)).then_some(3)?
        }
    };
    Some((rank, path.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_pictures_get_small_for_phones() {
        let picture = |alpha: u8| {
            let mut seed = 1u32;
            let noise = image::RgbaImage::from_fn(900, 600, |_, _| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let [a, b, c, _] = seed.to_be_bytes();
                image::Rgba([a, b, c, alpha])
            });
            let mut out = std::io::Cursor::new(Vec::new());
            noise.write_to(&mut out, image::ImageFormat::Png).unwrap();
            BASE64_STANDARD.encode(out.into_inner())
        };
        let (mime, small) = shrunk("image/png", &picture(255), 300).unwrap();
        let shown = image::load_from_memory(&BASE64_STANDARD.decode(small).unwrap()).unwrap();
        assert_eq!((&*mime, shown.width(), shown.height()), ("image/jpeg", 300, 200));
        assert_eq!(shrunk("image/png", &picture(100), 300).unwrap().0, "image/png");
        assert_eq!(shrunk("image/png", "AAAA", 300), None);
    }

    #[cfg(unix)]
    #[test]
    fn files_are_read_and_saved_only_within_the_project() {
        let root = std::env::temp_dir().join(format!("tive-files-{}", uuid::Uuid::new_v4()));
        let project = root.join("project");
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::write(root.join("secret"), "no").unwrap();
        std::fs::write(project.join("a.txt"), "one").unwrap();
        std::fs::write(project.join("b.bin"), [0, 159, 1]).unwrap();
        std::os::unix::fs::symlink(root.join("secret"), project.join("link")).unwrap();

        let listed = entries(&project, "", true).unwrap();
        assert_eq!(listed["entries"][0], json!({"name": "src", "isDir": true, "ignored": false}));
        for path in ["../secret", "link"] {
            assert!(read(&project, path, false).is_err(), "{path}");
            assert!(write(&project, path, "x", Some(0)).is_err(), "{path}");
        }
        assert!(read(&project, "b.bin", false).unwrap()["text"].is_null());
        // What says itself that it is elsewhere is meant to be.
        let elsewhere = root.join("secret").to_string_lossy().into_owned();
        assert_eq!(read(&project, &elsewhere, false).unwrap()["text"], "no");
        std::fs::write(project.join("c.png"), "x").unwrap();
        let about = read(&project, "c.png", true).unwrap();
        assert_eq!((&about["kind"], &about["data"]), (&json!("image/png"), &Value::Null));

        let large: Vec<u8> = (0..PART + 10).map(|n| n as u8).collect();
        std::fs::write(project.join("large"), &large).unwrap();
        let bytes =
            |from| BASE64_STANDARD.decode(part(&project, "large", from).unwrap()["data"].as_str().unwrap()).unwrap();
        assert_eq!([bytes(0), bytes(PART)].concat(), large);
        assert!(bytes(PART + 10).is_empty() && part(&project, "../secret", 0).is_err());
        let file = read(&project, "a.txt", false).unwrap();
        assert_eq!(file["text"], "one");
        let read_at = file["modified"].as_u64().unwrap();
        assert!(write(&project, "a.txt", "two", Some(read_at - 1)).unwrap()["changed"] == true);
        assert_eq!(std::fs::read_to_string(project.join("a.txt")).unwrap(), "one");
        write(&project, "a.txt", "two", Some(read_at)).unwrap();
        assert_eq!(std::fs::read_to_string(project.join("a.txt")).unwrap(), "two");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn names_come_before_paths_and_paths_before_scattered_letters() {
        let paths = ["src/store/index.ts", "src/restore.ts", "src/store.ts", "sat/orbit/e.ts", "README.md"];
        let mut found: Vec<_> = paths.iter().filter_map(|path| Some((rank(path, "store")?, *path))).collect();
        found.sort();
        let found: Vec<_> = found.into_iter().map(|(_, path)| path).collect();
        assert_eq!(found, ["src/store.ts", "src/restore.ts", "src/store/index.ts", "sat/orbit/e.ts"]);
        assert_eq!(rank("src/hub.rs", "shb"), Some((3, 10)));
    }
}
