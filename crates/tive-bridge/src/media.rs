//! Files for looking at, playing and saving, over HTTP: players and downloads of
//! every system know that, down to the parts of a film they ask for.
//!
//! `GET /file?path=`, with `entry` for one in an archive and `thumb` for a small
//! picture of it; `PUT /file?path=` saves one, never over another. Who asks was
//! let in before: with the token on this computer, or as a paired device.

use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};
use sha2::Digest as _;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt as _};

use crate::connection::Request;

/// Of a file in an archive, which is unpacked into memory.
const MOST_UNPACKED: u64 = 256 << 20;
/// Of an SVG.
const MOST_DRAWN: u64 = 32 << 20;
/// Between two pieces that go out.
const PIECE: usize = 128 << 10;
/// Whoever they were for has copied them long before.
const DROPS_KEPT: Duration = Duration::from_secs(24 * 3600);
const THUMBS_KEPT: Duration = Duration::from_secs(14 * 24 * 3600);

/// What programs call the kind of a file, by its name.
pub fn mime(name: &str) -> &'static str {
    let ending =
        name.rsplit('/').next().and_then(|name| name.rsplit_once('.')).map(|(_, ending)| ending.to_lowercase());
    match ending.as_deref().unwrap_or_default() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "tif" | "tiff" => "image/tiff",
        "heic" | "heif" => "image/heic",
        "avif" => "image/avif",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" | "opus" | "oga" => "audio/ogg",
        "aiff" | "aif" => "audio/aiff",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "apk" => "application/vnd.android.package-archive",
        "json" => "application/json",
        "html" | "htm" => "text/html; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "txt" | "log" | "md" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// `~` is the home folder. Only whole paths: nobody here knows of a folder to start from.
pub fn place(path: &str) -> Result<PathBuf> {
    let home = || std::env::home_dir().context("no home folder");
    let path = match path.strip_prefix("~/") {
        Some(rest) => home()?.join(rest),
        None if path == "~" => home()?,
        None => PathBuf::from(path),
    };
    ensure!(path.is_absolute(), "the path has to be a whole one");
    Ok(path)
}

/// Something that can be sent, from any place in it.
enum Body {
    File(std::fs::File, u64),
    Bytes(Vec<u8>),
}

struct Found {
    body: Body,
    mime: &'static str,
    tag: String,
}

impl Found {
    fn size(&self) -> u64 {
        match &self.body {
            Body::File(_, size) => *size,
            Body::Bytes(bytes) => bytes.len() as u64,
        }
    }
}

/// A file as it was in git: `at` is `HEAD` or a commit, with `^` for the one before it.
fn before(path: &Path, at: &str) -> Result<Vec<u8>> {
    let commit = at.strip_suffix('^').unwrap_or(at);
    let is_commit = (7..=64).contains(&commit.len()) && commit.bytes().all(|c| c.is_ascii_hexdigit());
    ensure!(commit == "HEAD" || is_commit, "that is no commit");
    // Its own folder may be gone as well.
    let folder = path.ancestors().skip(1).find(|folder| folder.is_dir()).context("it has no folder")?;
    let name = format!("{at}:./{}", path.strip_prefix(folder)?.to_string_lossy().replace('\\', "/"));
    let ask = |words: &[&str]| -> Result<Vec<u8>> {
        let said = crate::git::git(folder).args(words).arg(&name).output()?;
        ensure!(said.status.success(), "git does not have it there");
        Ok(said.stdout)
    };
    let size: u64 = String::from_utf8_lossy(&ask(&["cat-file", "-s"])?).trim().parse()?;
    ensure!(size <= MOST_UNPACKED as u64, "it is too large");
    ask(&["cat-file", "blob"])
}

fn find(state: &Path, asked: &Request) -> Result<Found> {
    let path = place(asked.field("path"))?;
    if !asked.field("was").is_empty() {
        let mut bytes = before(&path, asked.field("was"))?;
        let mut mime = mime(&path.to_string_lossy());
        if let Ok(side) = asked.field("thumb").parse::<u32>() {
            bytes = small_of(&path.to_string_lossy(), bytes, side.clamp(16, 4096))?;
            mime = if bytes.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" };
        }
        let tag = sha2::Sha256::digest(&bytes).iter().take(16).map(|byte| format!("{byte:02x}")).collect();
        return Ok(Found { body: Body::Bytes(bytes), mime, tag });
    }
    let about = path.metadata().context("it is not there any more")?;
    // Opening a pipe would wait for ever.
    ensure!(about.is_file(), "it is not a file");
    let changed = about.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    let changed = changed.map_or(0, |since| since.as_millis());
    let entry = asked.field("entry");
    let tag = |more: &str| {
        let sum = sha2::Sha256::digest(format!("{}\n{entry}\n{changed}\n{}\n{more}", path.display(), about.len()));
        sum.iter().take(16).map(|byte| format!("{byte:02x}")).collect::<String>()
    };
    if let Ok(side) = asked.field("thumb").parse::<u32>() {
        let side = side.clamp(16, 4096);
        let tag = tag(&side.to_string());
        let bytes = thumb(state, &path, entry, side, &tag)?;
        let mime = if bytes.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" };
        return Ok(Found { body: Body::Bytes(bytes), mime, tag });
    }
    if !entry.is_empty() {
        let (bytes, is_all) = crate::archive::read(&path, entry, MOST_UNPACKED)?;
        ensure!(is_all, "it is too large to be shown from the archive");
        return Ok(Found { body: Body::Bytes(bytes), mime: mime(entry), tag: tag("") });
    }
    let file = std::fs::File::open(&path)?;
    Ok(Found { body: Body::File(file, about.len()), mime: mime(&path.to_string_lossy()), tag: tag("") })
}

/// A picture of a file with sides of at most so many pixels. Made once, and kept for a while.
fn thumb(state: &Path, path: &Path, entry: &str, side: u32, tag: &str) -> Result<Vec<u8>> {
    let folder = state.join("thumbs");
    let kept = folder.join(tag);
    if let Ok(bytes) = std::fs::read(&kept) {
        return Ok(bytes);
    }
    let bytes = match entry {
        "" => small(path, side).or_else(|why| by_system(path, side).ok_or(why))?,
        entry => {
            let (bytes, is_all) = crate::archive::read(path, entry, MOST_UNPACKED)?;
            ensure!(is_all, "it is too large to be shown from the archive");
            small_of(entry, bytes, side)?
        }
    };
    crate::config::private_folder(&folder)?;
    forget_old(&folder, THUMBS_KEPT);
    crate::config::write_private(&kept, &bytes).ok();
    Ok(bytes)
}

fn forget_old(folder: &Path, kept: Duration) {
    for old in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let age = old.metadata().and_then(|about| about.modified()).ok().and_then(|then| then.elapsed().ok());
        if age.is_some_and(|age| age > kept) {
            std::fs::remove_file(old.path()).ok();
        }
    }
}

fn is_svg(name: &str) -> bool {
    mime(name) == "image/svg+xml"
}

/// A small picture of what was read already.
fn small_of(name: &str, bytes: Vec<u8>, side: u32) -> Result<Vec<u8>> {
    if is_svg(name) { drawn(&bytes, side) } else { shrink(std::io::Cursor::new(bytes), side) }
}

/// An SVG as a picture whose longer side is that long. What is clear in it stays clear.
fn drawn(svg: &[u8], side: u32) -> Result<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    static FONTS: std::sync::LazyLock<std::sync::Arc<usvg::fontdb::Database>> = std::sync::LazyLock::new(|| {
        let mut fonts = usvg::fontdb::Database::new();
        fonts.load_system_fonts();
        fonts.into()
    });
    let mut options = usvg::Options { fontdb: FONTS.clone(), ..usvg::Options::default() };
    // It may name other files, which whoever made it may not be allowed to read.
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let tree = usvg::Tree::from_data(svg, &options)?;
    let (wide, high) = (tree.size().width(), tree.size().height());
    let scale = side as f32 / wide.max(high);
    let pixels = |length: f32| ((length * scale).round() as u32).clamp(1, side);
    let mut picture = tiny_skia::Pixmap::new(pixels(wide), pixels(high)).context("it has no size")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut picture.as_mut());
    let (wide, high) = (picture.width(), picture.height());
    let picture = image::RgbaImage::from_raw(wide, high, picture.take_demultiplied()).context("it has no size")?;
    let mut out = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

fn small(path: &Path, side: u32) -> Result<Vec<u8>> {
    if is_svg(&path.to_string_lossy()) {
        ensure!(path.metadata()?.len() <= MOST_DRAWN, "it is too large");
        return drawn(&std::fs::read(path)?, side);
    }
    shrink(std::io::BufReader::new(std::fs::File::open(path)?), side)
}

fn shrink(from: impl std::io::BufRead + std::io::Seek, side: u32) -> Result<Vec<u8>> {
    use image::ImageDecoder as _;
    let mut decoder = image::ImageReader::new(from).with_guessed_format()?.into_decoder()?;
    // Cameras note which way is up instead of turning the picture.
    let turned = decoder.orientation()?;
    let mut picture = image::DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(turned);
    if picture.width().max(picture.height()) > side {
        picture = picture.resize(side, side, image::imageops::FilterType::Triangle);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    if picture.color().has_alpha() {
        picture.write_to(&mut out, image::ImageFormat::Png)?;
    } else {
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
        picture.to_rgb8().write_with_encoder(encoder)?;
    }
    Ok(out.into_inner())
}

/// macOS can draw what we cannot: photos of phones, films, PDFs, layers of Photoshop.
fn by_system(path: &Path, side: u32) -> Option<Vec<u8>> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let folder = std::env::temp_dir().join(format!("tive-thumb-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).ok()?;
    let run = |program: &str, arguments: &[&std::ffi::OsStr]| {
        let mut command = std::process::Command::new(program);
        let command = command.args(arguments).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
        command.stderr(std::process::Stdio::null()).status().is_ok_and(|status| status.success())
    };
    let (out, side) = (folder.join("a.jpg"), side.to_string());
    let given = ["-s", "format", "jpeg", "-Z", &side].map(std::ffi::OsStr::new);
    let converted = run("sips", &[&given[..], &[path.as_ref(), "--out".as_ref(), out.as_ref()]].concat());
    let mut bytes = std::fs::read(&out).ok().filter(|bytes| converted && !bytes.is_empty());
    if bytes.is_none() {
        run("qlmanage", &["-t".as_ref(), "-s".as_ref(), side.as_ref(), "-o".as_ref(), folder.as_ref(), path.as_ref()]);
        let made = std::fs::read_dir(&folder)
            .ok()?
            .flatten()
            .find(|file| file.path().extension().is_some_and(|ending| ending == "png"));
        bytes = made.and_then(|file| std::fs::read(file.path()).ok());
    }
    std::fs::remove_dir_all(folder).ok();
    bytes
}

/// What part of something a `Range` asks for. `Err` if there is no such part.
pub fn range(asked: Option<&str>, size: u64) -> std::result::Result<Option<(u64, u64)>, ()> {
    let Some(asked) = asked.and_then(|asked| asked.trim().strip_prefix("bytes=")) else { return Ok(None) };
    // Several at once are not worth it: then all of it is right as well.
    let Some((from, to)) = asked.split_once('-').filter(|_| !asked.contains(',')) else { return Ok(None) };
    let number = |text: &str| text.trim().parse::<u64>().ok();
    let (from, to) = match (number(from), number(to)) {
        (Some(from), to) => (from, to.unwrap_or(u64::MAX).min(size.saturating_sub(1))),
        (None, Some(last)) => (size.saturating_sub(last), size.saturating_sub(1)),
        (None, None) => return Ok(None),
    };
    if from >= size || from > to { Err(()) } else { Ok(Some((from, to + 1))) }
}

pub async fn head<S: AsyncWrite + Unpin>(
    stream: &mut S,
    status: &str,
    lines: &[(&str, String)],
) -> std::io::Result<()> {
    let lines: String = lines.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
    let head = format!("HTTP/1.1 {status}\r\nconnection: close\r\nx-content-type-options: nosniff\r\n{lines}\r\n");
    stream.write_all(head.as_bytes()).await
}

pub async fn say<S: AsyncWrite + Unpin>(stream: &mut S, status: &str, body: &Value) -> std::io::Result<()> {
    let body = body.to_string();
    let lines = [("content-type", "application/json".to_owned()), ("content-length", body.len().to_string())];
    head(stream, status, &lines).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.flush().await
}

/// Answers one request about a file.
pub async fn answer<S>(stream: &mut S, request: Request, state: PathBuf) -> std::io::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    if request.path == "/copy" {
        return crate::copy::answer(stream, request).await;
    }
    match &*request.method {
        "GET" | "HEAD" => give(stream, request, state).await,
        "PUT" => take(stream, request, state).await,
        _ => say(stream, "405 Method Not Allowed", &json!({"error": "GET or PUT"})).await,
    }
}

async fn give<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    request: Request,
    state: PathBuf,
) -> std::io::Result<()> {
    let asked = request.clone();
    let found = tokio::task::spawn_blocking(move || find(&state, &asked)).await.map_err(std::io::Error::other)?;
    let found = match found {
        Ok(found) => found,
        Err(why) => return say(stream, "404 Not Found", &json!({"error": why.to_string()})).await,
    };
    let (size, tag) = (found.size(), format!("\"{}\"", found.tag));
    if request.header("if-none-match") == Some(&*tag) {
        return head(stream, "304 Not Modified", &[("etag", tag)]).await;
    }
    // A download that goes on must not be glued to a file that has changed.
    let is_same = request.header("if-range").is_none_or(|wanted| wanted == tag);
    let Ok(part) = range(request.header("range").filter(|_| is_same), size) else {
        return head(stream, "416 Range Not Satisfiable", &[("content-range", format!("bytes */{size}"))]).await;
    };
    let (from, to) = part.unwrap_or((0, size));
    let mut lines = vec![
        ("content-type", found.mime.to_owned()),
        ("content-length", (to - from).to_string()),
        ("accept-ranges", "bytes".to_owned()),
        ("etag", tag),
    ];
    // Pages and drawings are to be looked at, not run. A film has nothing to run, and the page
    // that a browser makes for it would not get at the film.
    if !["video/", "audio/", "application/pdf"].iter().any(|kind| found.mime.starts_with(kind)) {
        let policy = "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:";
        lines.push(("content-security-policy", policy.to_owned()));
    }
    if part.is_some() {
        lines.push(("content-range", format!("bytes {from}-{}/{size}", to - 1)));
    }
    head(stream, if part.is_some() { "206 Partial Content" } else { "200 OK" }, &lines).await?;
    if request.method == "HEAD" {
        return stream.flush().await;
    }
    match found.body {
        Body::Bytes(bytes) => stream.write_all(&bytes[from as usize..to as usize]).await?,
        Body::File(mut file, _) => {
            file.seek(SeekFrom::Start(from))?;
            let mut left = to - from;
            while left > 0 {
                let most = left.min(PIECE as u64);
                let (back, piece) = tokio::task::spawn_blocking(move || {
                    let mut piece = Vec::with_capacity(PIECE);
                    let read = file.by_ref().take(most).read_to_end(&mut piece);
                    (file, read.map(|_| piece))
                })
                .await
                .map_err(std::io::Error::other)?;
                file = back;
                let piece = piece?;
                if piece.is_empty() {
                    // It got shorter meanwhile.
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
                left -= piece.len() as u64;
                stream.write_all(&piece).await?;
            }
        }
    }
    stream.flush().await
}

/// A name nothing has yet: `a 2.txt` beside `a.txt`.
pub fn free(path: &Path) -> PathBuf {
    if path.symlink_metadata().is_err() {
        return path.to_owned();
    }
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    // Of `a.tar.gz`, `a` is the name.
    let start = name.char_indices().skip(1).find(|(_, c)| *c == '.').map_or(name.len(), |(at, _)| at);
    let (stem, ending) = name.split_at(start);
    (2..)
        .map(|n| path.with_file_name(format!("{stem} {n}{ending}")))
        .find(|path| path.symlink_metadata().is_err())
        .unwrap_or_default()
}

async fn take<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    request: Request,
    state: PathBuf,
) -> std::io::Result<()> {
    let size = request.header("content-length").and_then(|size| size.trim().parse::<u64>().ok());
    let taken = async {
        let size = size.context("say how large it is")?;
        // Something dropped on another device, for whoever knows what to do with it.
        let wanted = match request.field("dropped") {
            "" => place(request.field("path"))?,
            name => {
                let folder = state.join("dropped");
                crate::config::private_folder(&folder)?;
                forget_old(&folder, DROPS_KEPT);
                folder.join(
                    name.rsplit(['/', '\\']).next().filter(|name| !matches!(*name, "" | "." | "..")).unwrap_or("file"),
                )
            }
        };
        ensure!(wanted.parent().is_some_and(Path::is_dir), "there is no such folder");
        ensure!(wanted.file_name().is_some(), "it needs a name");
        // Nobody sees half of it.
        let partial = wanted.with_file_name(format!(".tive-{}.part", uuid::Uuid::new_v4().simple()));
        let mut file = tokio::fs::File::create_new(&partial).await?;
        let copied = async {
            let mut from = AsyncReadExt::chain(&request.rest[..], &mut *stream).take(size);
            let copied = tokio::io::copy(&mut from, &mut file).await?;
            file.flush().await?;
            ensure!(copied == size, "it broke off");
            Ok(())
        };
        if let Err(error) = copied.await {
            tokio::fs::remove_file(&partial).await.ok();
            return Err(error);
        }
        let target = free(&wanted);
        std::fs::rename(&partial, &target).inspect_err(|_| drop(std::fs::remove_file(&partial)))?;
        Ok(target)
    };
    match taken.await {
        Ok(path) => say(stream, "201 Created", &json!({"path": path})).await,
        Err(why) => say(stream, "400 Bad Request", &json!({"error": why.to_string()})).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_of_a_file_are_what_was_asked_for() {
        assert_eq!(range(None, 10), Ok(None));
        assert_eq!(range(Some("bytes=0-"), 10), Ok(Some((0, 10))));
        assert_eq!(range(Some("bytes=2-3"), 10), Ok(Some((2, 4))));
        assert_eq!(range(Some("bytes=8-99"), 10), Ok(Some((8, 10))));
        assert_eq!(range(Some("bytes=-3"), 10), Ok(Some((7, 10))));
        assert_eq!(range(Some("bytes=10-"), 10), Err(()));
        assert_eq!(range(Some("bytes=0-1,4-5"), 10), Ok(None));
        assert_eq!(range(Some("bytes=0-0"), 0), Err(()));
    }

    #[test]
    fn what_is_clear_in_a_drawing_stays_clear() {
        let folder = std::env::temp_dir().join(format!("tive-svg-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        image::RgbaImage::from_pixel(8, 8, image::Rgba([0, 0, 255, 255])).save(folder.join("other.png")).unwrap();
        let other = folder.join("other.png").display().to_string();
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"><rect width="10" height="10" fill="#ff0000"/><image href="{other}" x="10" width="10" height="10"/></svg>"##
        );
        let file = folder.join("a.svg");
        std::fs::write(&file, svg).unwrap();
        let picture = image::load_from_memory(&small(&file, 200).unwrap()).unwrap().to_rgba8();
        assert_eq!(picture.dimensions(), (200, 100), "sharp, and in its own shape");
        assert_eq!(picture.get_pixel(20, 50).0, [255, 0, 0, 255]);
        assert_eq!(picture.get_pixel(150, 50).0, [0, 0, 0, 0], "clear, and nothing of another file");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_as_it_was() {
        let folder = std::env::temp_dir().join(format!("tive-was-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(folder.join("deep")).unwrap();
        let git = |words: &[&str]| {
            let identity = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
            assert!(crate::git::git(&folder).args(identity).args(words).output().unwrap().status.success());
        };
        let file = folder.join("deep/a.bin");
        git(&["init", "-q"]);
        for text in ["one", "two"] {
            std::fs::write(&file, text).unwrap();
            git(&["add", "-A"]);
            git(&["commit", "-qm", text]);
        }
        std::fs::remove_dir_all(folder.join("deep")).unwrap();
        assert_eq!(before(&file, "HEAD").unwrap(), b"two", "also when it is gone");
        assert_eq!(before(&file, "HEAD^").unwrap(), b"one");
        for odd in ["HEAD^^", "--all", "main", "HEAD:deep", ""] {
            assert!(before(&file, odd).is_err(), "{odd}");
        }
        assert!(before(&folder.join("b.bin"), "HEAD").is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nothing_is_written_over() {
        let folder = std::env::temp_dir().join(format!("tive-free-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a.tar.gz");
        assert_eq!(free(&path), path);
        std::fs::write(&path, "").unwrap();
        assert_eq!(free(&path), folder.join("a 2.tar.gz"));
        std::fs::write(folder.join(".env"), "").unwrap();
        assert_eq!(free(&folder.join(".env")), folder.join(".env 2"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
