//! Pages from the folder of a project, for the browser of Tive, which takes no files: a page
//! there gets an address on this computer, with all it needs from beside it.
//!
//! Each project has a port of its own, as pages of one site can read each other. Only who was
//! given the address gets in: it has a secret, which becomes a cookie, so that neither another
//! app nor a website finds anything here. Nothing outside the project is given, and nothing
//! hidden (`.env`, `.git`), unless a page was opened from in there. A port and its secret are
//! remembered, so that a tab still loads after the bridge was started again.

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, ensure};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use crate::connection::{Request, read_request};

/// Remembered; the one that was used longest ago goes first.
const MOST: usize = 20;
const PLAIN: &AsciiSet = &NON_ALPHANUMERIC.remove(b'.').remove(b'-').remove(b'_').remove(b'/');

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Site {
    root: PathBuf,
    port: u16,
    secret: String,
    /// Hidden folders that a page was opened from.
    shown: Vec<PathBuf>,
}

pub struct Sites {
    file: PathBuf,
    all: Vec<Site>,
    serving: HashMap<PathBuf, (Arc<Mutex<Site>>, JoinHandle<()>)>,
}

impl Drop for Sites {
    fn drop(&mut self) {
        self.serving.values().for_each(|(_, serving)| serving.abort());
    }
}

impl Sites {
    pub fn load(state: &Path) -> Self {
        let file = state.join("sites.json");
        let all: Vec<Site> =
            std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        let mut sites = Self { file, all: Vec::new(), serving: HashMap::new() };
        for site in all {
            // Whoever has the port by now keeps it.
            if site.root.is_dir() && sites.serve(site.clone(), false).is_ok() {
                sites.all.push(site);
            }
        }
        sites
    }

    fn serve(&mut self, mut site: Site, any: bool) -> anyhow::Result<Site> {
        let bind = |port| std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port));
        let listener = if any { bind(site.port).or_else(|_| bind(0)) } else { bind(site.port) }?;
        listener.set_nonblocking(true)?;
        site.port = listener.local_addr()?.port();
        let listener = TcpListener::from_std(listener)?;
        let shared = Arc::new(Mutex::new(site.clone()));
        let of = shared.clone();
        let serving = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    // Out of files, say; not to be asked again at once.
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    continue;
                };
                let site = of.lock().unwrap().clone();
                tokio::spawn(async move { answer(stream, site).await.ok() });
            }
        });
        self.serving.insert(site.root.clone(), (shared, serving));
        Ok(site)
    }

    /// Where the browser finds a file of a project.
    pub fn address(&mut self, project: &Path, file: &Path) -> anyhow::Result<String> {
        let project = crate::config::real(project)?;
        let mut file = crate::config::real(file).with_context(|| format!("no file {}", file.display()))?;
        if file.is_dir() {
            file = file.join("index.html");
            ensure!(file.is_file(), "that folder has no index.html");
        }
        ensure!(
            file.starts_with(&project),
            "{} is not in the project {}; the browser gets no other files. To show it: tive open FILE",
            file.display(),
            project.display()
        );
        // A chat without a project may be in the home folder: a page there is not to read all of it.
        let home = std::env::home_dir().and_then(|home| crate::config::real(&home).ok());
        let is_wide = home.is_some_and(|home| home.starts_with(&project));
        let beside = file.parent().context("no folder")?.to_owned();
        let root = if is_wide { beside.clone() } else { project };

        let known = self.all.iter().position(|site| site.root == root).map(|at| self.all.remove(at));
        let mut site = known.unwrap_or_else(|| Site {
            root: root.clone(),
            port: 0,
            secret: uuid::Uuid::new_v4().simple().to_string(),
            shown: Vec::new(),
        });
        if is_hidden(&site, &file) {
            site.shown.push(beside);
        }
        match self.serving.get(&root) {
            Some((shared, _)) => *shared.lock().unwrap() = site.clone(),
            None => site = self.serve(site, true)?,
        }
        let within = file.strip_prefix(&root)?.to_string_lossy().replace('\\', "/");
        let address =
            format!("http://localhost:{}/{}?tive={}", site.port, utf8_percent_encode(&within, PLAIN), site.secret);
        self.all.push(site);
        while self.all.len() > MOST {
            let old = self.all.remove(0);
            if let Some((_, serving)) = self.serving.remove(&old.root) {
                serving.abort();
            }
        }
        // Without it, a tab only has to be opened again after a restart.
        crate::config::write_private(&self.file, &serde_json::to_vec(&self.all)?).ok();
        Ok(address)
    }
}

/// Whether something on the way to it is hidden, and none of that was opened.
fn is_hidden(site: &Site, file: &Path) -> bool {
    let from = site.shown.iter().filter(|folder| file.starts_with(folder)).max_by_key(|f| f.components().count());
    let within = file.strip_prefix(from.unwrap_or(&site.root)).unwrap_or(file);
    within.components().any(|part| part.as_os_str().to_string_lossy().starts_with('.'))
}

/// The file at a path of the site, and nothing it may not give.
fn find(site: &Site, path: &str) -> Option<PathBuf> {
    let path = percent_decode_str(path).decode_utf8().ok()?;
    let within = Path::new(path.trim_start_matches('/'));
    let is_plain = |part| matches!(part, std::path::Component::Normal(_));
    if !within.components().all(is_plain) {
        return None;
    }
    // As it really is, so that no link leads out.
    let file = crate::config::real(&site.root.join(within)).ok()?;
    (file.starts_with(&site.root) && !is_hidden(site, &file)).then_some(file)
}

fn mime(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default().to_lowercase().as_str() {
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "xml" => "text/xml; charset=utf-8",
        "map" | "webmanifest" => "application/json",
        "wasm" => "application/wasm",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => crate::media::mime(name),
    }
}

async fn head(stream: &mut TcpStream, status: &str, lines: &str) -> std::io::Result<()> {
    let always = "connection: close\r\ncache-control: no-cache\r\nx-content-type-options: nosniff\r\nreferrer-policy: same-origin";
    stream.write_all(format!("HTTP/1.1 {status}\r\n{always}\r\n{lines}\r\n").as_bytes()).await
}

async fn say(stream: &mut TcpStream, status: &str, text: &str) -> std::io::Result<()> {
    let lines = format!("content-type: text/plain; charset=utf-8\r\ncontent-length: {}\r\n", text.len());
    head(stream, status, &lines).await?;
    stream.write_all(text.as_bytes()).await?;
    stream.shutdown().await
}

/// Whether it has the cookie, and asks by a name of this computer: any other is a website
/// whose name was made to lead here.
fn is_let_in(request: &Request, site: &Site) -> (bool, bool) {
    let ours = ["localhost", "127.0.0.1"].map(|host| format!("{host}:{}", site.port));
    let is_here = request.header("host").is_some_and(|host| ours.contains(&host.to_lowercase()));
    let cookie = format!("tive-{}={}", site.port, site.secret);
    let has_it = request.header("cookie").is_some_and(|all| all.split(';').any(|one| one.trim() == cookie));
    (is_here, has_it)
}

async fn answer(mut stream: TcpStream, site: Site) -> std::io::Result<()> {
    let request = read_request(&mut stream).await?;
    let (is_here, has_cookie) = is_let_in(&request, &site);
    if !is_here {
        return say(&mut stream, "403 Forbidden", "Not for websites").await;
    }
    if !matches!(&*request.method, "GET" | "HEAD") {
        return say(&mut stream, "405 Method Not Allowed", "These are only files").await;
    }
    if request.field("tive") == site.secret {
        // From now on without the secret in the address.
        let cookie = format!("tive-{}={}; Path=/; HttpOnly; SameSite=Strict", site.port, site.secret);
        head(
            &mut stream,
            "302 Found",
            &format!("location: {}\r\nset-cookie: {cookie}\r\ncontent-length: 0\r\n", request.path),
        )
        .await?;
        return stream.shutdown().await;
    }
    if !has_cookie {
        return say(&mut stream, "403 Forbidden", "Open this page from Tive").await;
    }
    let Some(file) = find(&site, &request.path) else { return say(&mut stream, "404 Not Found", "Not there").await };
    if file.is_dir() {
        // By its whole name, as what it links to is found from there.
        let to = format!("{}/index.html", request.path.trim_end_matches('/'));
        return match file.join("index.html").is_file() {
            true => {
                head(&mut stream, "302 Found", &format!("location: {to}\r\ncontent-length: 0\r\n")).await?;
                stream.shutdown().await
            }
            false => say(&mut stream, "404 Not Found", "This folder has no index.html").await,
        };
    }
    let Ok(mut open) = tokio::fs::File::open(&file).await else {
        return say(&mut stream, "404 Not Found", "It cannot be read").await;
    };
    let size = open.metadata().await?.len();
    let Ok(part) = crate::media::range(request.header("range"), size) else {
        return head(&mut stream, "416 Range Not Satisfiable", &format!("content-range: bytes */{size}\r\n")).await;
    };
    let (from, to) = part.unwrap_or((0, size));
    let mut lines = format!(
        "content-type: {}\r\ncontent-length: {}\r\naccept-ranges: bytes\r\n",
        mime(&file.to_string_lossy()),
        to - from
    );
    if part.is_some() {
        lines += &format!("content-range: bytes {from}-{}/{size}\r\n", to - 1);
    }
    head(&mut stream, if part.is_some() { "206 Partial Content" } else { "200 OK" }, &lines).await?;
    if request.method == "GET" {
        open.seek(std::io::SeekFrom::Start(from)).await?;
        tokio::io::copy(&mut open.take(to - from), &mut stream).await?;
    }
    stream.shutdown().await
}
