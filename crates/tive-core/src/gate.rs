//! A door on this device to the files of a computer, for players, picture views
//! and downloads, which all want an address: `http://127.0.0.1:PORT/SECRET/film.mp4?path=..`.
//!
//! Every other app here could knock as well, so an address has a secret in it.

use std::net::Ipv4Addr;
use std::sync::Arc;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

/// Nobody needs a longer start of a request than this.
const LONGEST_HEAD: usize = 32 << 10;
const PLAIN: &AsciiSet = &NON_ALPHANUMERIC.remove(b'.').remove(b'-').remove(b'_');

/// Where the bridge is.
#[derive(Clone)]
pub enum Way {
    /// On this computer: its port and token.
    Here(u16, String),
    #[cfg(feature = "remote")]
    There(crate::remote::Tunnels),
}

pub struct Gate {
    port: u16,
    secret: String,
    serving: JoinHandle<()>,
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

fn escaped(text: &str) -> String {
    utf8_percent_encode(text, PLAIN).to_string()
}

impl Gate {
    pub async fn open(way: Way) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let secret = uuid::Uuid::new_v4().simple().to_string();
        let expected: Arc<str> = secret.as_str().into();
        let serving = tokio::spawn(async move {
            let mut open = JoinSet::new();
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { continue };
                        let (way, expected) = (way.clone(), expected.clone());
                        open.spawn(async move { serve(stream, way, &expected).await.ok() });
                    }
                    Some(_) = open.join_next() => {}
                }
            }
        });
        Ok(Self { port, secret, serving })
    }

    /// The address of a file. `more` can be `thumb=300` or the `entry` of an archive.
    /// The name comes first in it, as some players go by that.
    pub fn address(&self, path: &str, more: &[(&str, &str)]) -> String {
        let last = more.iter().find(|(key, _)| *key == "entry").map_or(path, |(_, entry)| entry);
        let name = last.rsplit(['/', '\\']).next().unwrap_or_default();
        let more: String = more.iter().map(|(key, value)| format!("&{key}={}", escaped(value))).collect();
        format!("http://127.0.0.1:{}/{}/{}?path={}{more}", self.port, self.secret, escaped(name), escaped(path))
    }
}

/// All of what is at an address of a gate. Waits for it, so not for where one draws.
pub fn fetch(address: &str) -> std::io::Result<Vec<u8>> {
    use std::io::{Error, Read as _};
    let mut stream = knock(address, "GET", "")?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer)?;
    let end = answer.windows(4).position(|part| part == b"\r\n\r\n").ok_or_else(|| Error::other("no answer"))?;
    let first = String::from_utf8_lossy(&answer[..end]).lines().next().unwrap_or_default().to_owned();
    // A picture made for it can come in part, but never comes empty.
    match first.split(' ').nth(1) {
        Some("200" | "201") => Ok(answer.split_off(end + 4)),
        _ => Err(Error::other(first)),
    }
}

/// Writes what is at an address into a new file, however large it is, unless it has more than `most` bytes.
pub fn fetch_to(address: &str, file: &std::path::Path, most: u64) -> std::io::Result<()> {
    use std::io::{BufRead as _, BufReader, Error, Read as _};
    let mut stream = BufReader::new(knock(address, "GET", "")?);
    let (mut first, mut size) = (String::new(), None);
    stream.read_line(&mut first)?;
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line)? == 0 {
            return Err(Error::other("no answer"));
        }
        let Some((name, value)) = line.split_once(':') else { break };
        if name.eq_ignore_ascii_case("content-length") {
            size = value.trim().parse::<u64>().ok();
        }
    }
    if first.split(' ').nth(1) != Some("200") {
        return Err(Error::other(first.trim().to_owned()));
    }
    let size = size.ok_or_else(|| Error::other("it does not say how large it is"))?;
    if size > most {
        return Err(Error::other("it is too large for that"));
    }
    let written = std::fs::File::create_new(file).and_then(|mut to| std::io::copy(&mut stream.take(size), &mut to));
    match written {
        Ok(count) if count == size => Ok(()),
        ended => {
            std::fs::remove_file(file).ok();
            Err(ended.err().unwrap_or_else(|| Error::other("it broke off")))
        }
    }
}

/// Puts a file where an address says, and says what it is called there.
pub fn send(address: &str, file: &std::path::Path) -> std::io::Result<String> {
    use std::io::{Error, Read as _};
    let mut from = std::fs::File::open(file)?;
    let about = from.metadata()?;
    if !about.is_file() {
        return Err(Error::other(format!("{} is a folder; only files can be sent", file.display())));
    }
    let mut stream = knock(address, "PUT", &format!("content-length: {}\r\n", about.len()))?;
    std::io::copy(&mut from, &mut stream)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    let said = answer.split_once("\r\n\r\n").map_or("", |(_, said)| said);
    let said: serde_json::Value = serde_json::from_str(said).unwrap_or_default();
    match said["path"].as_str() {
        Some(path) => Ok(path.to_owned()),
        None => Err(Error::other(said["error"].as_str().unwrap_or("the other computer does not answer").to_owned())),
    }
}

fn knock(address: &str, method: &str, more: &str) -> std::io::Result<std::net::TcpStream> {
    use std::io::Write as _;
    let split = address.strip_prefix("http://").and_then(|rest| rest.split_once('/'));
    let (host, target) = split.ok_or_else(|| std::io::Error::other("not an address of a gate"))?;
    let mut stream = std::net::TcpStream::connect(host)?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(60)))?;
    stream.write_all(format!("{method} /{target} HTTP/1.1\r\nhost: {host}\r\n{more}\r\n").as_bytes())?;
    Ok(stream)
}

async fn serve(mut stream: TcpStream, way: Way, secret: &str) -> std::io::Result<()> {
    stream.set_nodelay(true).ok();
    let mut bytes = Vec::new();
    let end = loop {
        if stream.read_buf(&mut bytes).await? == 0 || bytes.len() > LONGEST_HEAD {
            return Ok(());
        }
        if let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
            break end;
        }
    };
    let start = String::from_utf8_lossy(&bytes[..end]).into_owned();
    let refuse = |status: &str| format!("HTTP/1.1 {status}\r\nconnection: close\r\ncontent-length: 0\r\n\r\n");
    let Some(start) = passed_on(&start, secret, &way) else {
        return stream.write_all(refuse("404 Not Found").as_bytes()).await;
    };
    let rest = bytes.split_off(end + 4);
    let away = refuse("502 Bad Gateway");
    match way {
        Way::Here(port, _) => {
            let Ok(mut bridge) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await else {
                return stream.write_all(away.as_bytes()).await;
            };
            bridge.write_all(start.as_bytes()).await?;
            bridge.write_all(&rest).await?;
            tokio::io::copy_bidirectional(&mut bridge, &mut stream).await?;
        }
        #[cfg(feature = "remote")]
        Way::There(tunnels) => {
            let Ok((mut receive, mut send)) = tunnels.files().await else {
                return stream.write_all(away.as_bytes()).await;
            };
            send.write_all(start.as_bytes()).await?;
            send.write_all(&rest).await?;
            let (mut from, mut to) = stream.split();
            // The player leaving ends it, and so does the end of the answer. What it
            // sends can end long before.
            let asking = async {
                tokio::io::copy(&mut from, &mut send).await.ok();
                send.shutdown().await.ok();
                std::future::pending::<()>().await;
            };
            tokio::select! {
                done = tokio::io::copy(&mut receive, &mut to) => drop(done?),
                () = asking => {}
            }
        }
    }
    stream.shutdown().await
}

/// The start of a request as the bridge gets it. None for whoever has no business here.
fn passed_on(start: &str, secret: &str, way: &Way) -> Option<String> {
    let mut lines = start.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target) = (first.next()?, first.next()?);
    let (path, query) = target.split_once('?')?;
    let is_known = path.trim_start_matches('/').split('/').next() == Some(secret);
    if !is_known || !matches!(method, "GET" | "HEAD" | "PUT") {
        return None;
    }
    let kept = ["range", "if-range", "if-none-match", "content-length"];
    let kept =
        lines.filter_map(|line| line.split_once(':')).filter(|(name, _)| kept.contains(&&*name.to_ascii_lowercase()));
    let kept: String = kept.map(|(name, value)| format!("{name}:{value}\r\n")).collect();
    let (host, token) = match way {
        Way::Here(port, token) => (format!("127.0.0.1:{port}"), format!("x-pi-token: {token}\r\n")),
        #[cfg(feature = "remote")]
        Way::There(_) => ("bridge".to_owned(), String::new()),
    };
    Some(format!("{method} /file?{query} HTTP/1.1\r\nhost: {host}\r\n{token}{kept}\r\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_who_knows_the_address_is_let_through() {
        let way = Way::Here(8787, "token".into());
        let ask =
            |line: &str| passed_on(&format!("{line} HTTP/1.1\r\nHost: x\r\nRange: bytes=1-\r\nCookie: a"), "abc", &way);
        let passed = ask("GET /abc/film.mp4?path=%2Fa").unwrap();
        assert_eq!(
            passed,
            "GET /file?path=%2Fa HTTP/1.1\r\nhost: 127.0.0.1:8787\r\nx-pi-token: token\r\nRange: bytes=1-\r\n\r\n"
        );
        for line in ["GET /abd/film.mp4?path=%2Fa", "GET /?path=%2Fa", "DELETE /abc/a?path=%2Fa", "GET /abc/a"] {
            assert_eq!(ask(line), None, "{line}");
        }
    }

    #[tokio::test]
    async fn addresses_say_the_name_first() {
        let gate = Gate::open(Way::Here(1, String::new())).await.unwrap();
        let address = gate.address("/a b/ü.zip", &[("entry", "x/film.mp4"), ("thumb", "30")]);
        let rest = address.split_once(&gate.secret).unwrap().1;
        assert_eq!(rest, "/film.mp4?path=%2Fa%20b%2F%C3%BC.zip&entry=x%2Ffilm.mp4&thumb=30");
    }
}
