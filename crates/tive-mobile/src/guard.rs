//! Who may use the ports of the computer that are open here for the browser.
//!
//! A port of this phone can be reached by every app on it and by every page in
//! the browser, also with a WebSocket or from a service worker, which the web
//! view does not tell us about. So it is decided here, where all of them arrive,
//! and for each request: only the browser gets in, and in it only pages of the
//! computer, what the user opened, and websites the user agreed to.
//!
//! Android's browser is part of the app, whose connections can be told apart. That
//! of iOS is a process of the system, so there each request has to carry a key in
//! its `User-Agent`, which the app gives to the browser for pages of the computer.

use std::collections::HashSet;
use std::io::{Error, Result};
use std::mem::ManuallyDrop;
use std::net::SocketAddr;
use std::os::fd::FromRawFd as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::json;
use tive_core::remote::Way;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::sync::watch;

use crate::Told;

/// Cookies can be long.
const LONGEST_HEAD: usize = 256 << 10;
const MOST_QUESTIONS: usize = 3;

struct Question {
    id: u64,
    site: String,
    port: u16,
    answer: watch::Sender<Option<bool>>,
}

#[derive(Default)]
struct State {
    /// Ports of this phone that lead to the computer.
    open: HashSet<u16>,
    allowed: HashSet<(String, u16)>,
    /// Whoever was told no does not ask again, for any port.
    refused: HashSet<String>,
    questions: Vec<Question>,
    asked: u64,
}

pub struct Guard {
    told: Told,
    /// What the browser says to be let in, where nothing else tells who it is.
    key: Option<String>,
    state: Mutex<State>,
}

#[derive(Debug, PartialEq)]
enum Verdict {
    Pass,
    /// Up to the user. Empty if the site does not say which it is.
    Ask(String),
    Refuse,
}

/// The start of a request.
#[derive(Debug, Default)]
struct Head {
    /// Without `Connection`, as it is passed on.
    lines: Vec<String>,
    host: String,
    origin: Option<String>,
    referer: Option<String>,
    /// `Sec-Fetch-Site`, which pages cannot set: how whoever asks is related to
    /// the server, with all redirects on the way.
    site: Option<String>,
    /// For the page itself, not for something in one.
    is_page: bool,
    upgrades: bool,
    length: u64,
}

impl Head {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let mut lines = std::str::from_utf8(bytes).ok()?.trim_end().split("\r\n");
        let first = lines.next()?;
        if !first.ends_with(" HTTP/1.1") {
            return None;
        }
        let mut head = Self { lines: vec![first.to_owned()], ..Self::default() };
        for line in lines {
            let (name, value) = line.split_once(':')?;
            let value = value.trim();
            match name.to_ascii_lowercase().as_str() {
                "connection" | "keep-alive" | "proxy-connection" => continue,
                // Browsers send none, and where the request ends has to be known.
                "transfer-encoding" => return None,
                "host" => head.host = value.to_ascii_lowercase(),
                "origin" => head.origin = Some(value.to_ascii_lowercase()),
                "referer" => head.referer = origin(value),
                "sec-fetch-site" => head.site = Some(value.to_owned()),
                "sec-fetch-dest" => head.is_page = value == "document",
                "upgrade" => head.upgrades = value.eq_ignore_ascii_case("websocket"),
                "content-length" => head.length = value.parse().ok()?,
                _ => {}
            }
            head.lines.push(line.to_owned());
        }
        Some(head)
    }

    /// Whether whoever asks has the key, which goes no further than here.
    fn shows(&mut self, key: &str) -> bool {
        let said = format!(" Tive/{key}");
        let agent = self
            .lines
            .iter_mut()
            .find(|line| line.split_once(':').is_some_and(|(name, _)| name.eq_ignore_ascii_case("user-agent")));
        let Some(agent) = agent.filter(|agent| agent.ends_with(&said)) else { return false };
        agent.truncate(agent.len() - said.len());
        true
    }

    /// As it goes on to the computer. The next request has to be looked at too,
    /// so each gets a connection of its own.
    fn passed_on(&self) -> String {
        let connection = if self.upgrades { "Upgrade" } else { "close" };
        format!("{}\r\nConnection: {connection}\r\n\r\n", self.lines.join("\r\n"))
    }

    /// `here` is the port it arrived at, `open` all those that lead to the computer.
    fn judge(&self, here: u16, open: &HashSet<u16>) -> Verdict {
        // Another name for this phone would make a website the same as the server.
        let server = format!("http://{}", self.host);
        let Some((host, port)) = local(&server).filter(|(_, port)| *port == here) else {
            return Verdict::Refuse;
        };
        let site = self.site.as_deref();
        match site {
            Some("none" | "same-origin") => return Verdict::Pass,
            None if self.origin.is_none() => {
                // Downloads of iOS say no more than which page they are from, which no page can make up.
                let page = self.referer.as_deref().and_then(local);
                return if page.is_some_and(|(_, port)| open.contains(&port)) {
                    Verdict::Pass
                } else {
                    Verdict::Refuse
                };
            }
            _ => {}
        }
        let from = self.origin.as_ref().or(self.referer.as_ref()).filter(|from| *from != "null");
        let unknown = if self.is_page { Verdict::Ask(String::new()) } else { Verdict::Refuse };
        let Some(from) = from else {
            // From another port of the same name, and nowhere else in between.
            return if site == Some("same-site") && self.origin.is_none() { Verdict::Pass } else { unknown };
        };
        let Some((from_host, from_port)) = local(from) else {
            let is_web = from.starts_with("https://") || from.starts_with("http://");
            return if is_web { Verdict::Ask(from.clone()) } else { unknown };
        };
        if !open.contains(&from_port) {
            // A page of another app on this phone.
            return Verdict::Refuse;
        }
        // A page of the computer asked a website, which sent the request here. Back to
        // where it came from is how logins end.
        let by_others = site == Some("cross-site") && self.origin.is_none() && from_host == host;
        if by_others && !(self.is_page && from_port == port) { unknown } else { Verdict::Pass }
    }
}

/// `https://a.example/b` is of `https://a.example`.
fn origin(address: &str) -> Option<String> {
    let (scheme, rest) = address.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next().filter(|host| !host.is_empty())?;
    Some(format!("{scheme}://{host}").to_ascii_lowercase())
}

/// Name and port, if the origin is a server of this phone.
fn local(origin: &str) -> Option<(&str, u16)> {
    let host = origin.strip_prefix("http://")?;
    let (name, port) = host.split_once(':').unwrap_or((host, "80"));
    matches!(name, "localhost" | "127.0.0.1").then_some((name, port.parse().ok()?))
}

/// Whether the other end is in this app as well, where the browser has it.
/// Android tells nobody whose a connection is, but our own ends can be looked at.
fn is_own(stream: &TcpStream) -> bool {
    let (Ok(peer), Ok(local)) = (stream.peer_addr(), stream.local_addr()) else { return false };
    let folder = if cfg!(target_os = "android") { "/proc/self/fd" } else { "/dev/fd" };
    let same = |a: Result<SocketAddr>, b: SocketAddr| {
        a.is_ok_and(|a| (a.ip().to_canonical(), a.port()) == (b.ip().to_canonical(), b.port()))
    };
    let own = std::fs::read_dir(folder).into_iter().flatten().flatten();
    own.filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok()).any(|fd| {
        // SAFETY: It is only asked for its addresses, which fails for whatever is
        // no socket or was closed meanwhile, and is never closed here.
        let socket = ManuallyDrop::new(unsafe { std::net::TcpStream::from_raw_fd(fd) });
        same(socket.local_addr(), peer) && same(socket.peer_addr(), local)
    })
}

/// Reads up to the empty line. Returns what came after it as well.
async fn read_head(stream: &mut (impl AsyncRead + Unpin)) -> Result<Option<(Head, Vec<u8>)>> {
    let mut bytes = Vec::new();
    loop {
        let seen = bytes.len().saturating_sub(3);
        if stream.read_buf(&mut bytes).await? == 0 || !bytes[0].is_ascii_uppercase() || bytes.len() > LONGEST_HEAD {
            return Ok(None);
        }
        if let Some(end) = bytes[seen..].windows(4).position(|part| part == b"\r\n\r\n") {
            let rest = bytes.split_off(seen + end + 4);
            return Ok(Head::parse(&bytes).map(|head| (head, rest)));
        }
    }
}

/// Passes one request on and its answer back, or all that a WebSocket says.
async fn exchange(
    head: &Head,
    mut rest: Vec<u8>,
    stream: &mut TcpStream,
    (mut receive, mut send): (impl AsyncRead + Unpin, impl AsyncWrite + Unpin),
) -> Result<()> {
    let (mut from, mut to) = stream.split();
    let asking = async {
        send.write_all(head.passed_on().as_bytes()).await?;
        if head.upgrades {
            send.write_all(&rest).await?;
            tokio::io::copy(&mut from, &mut send).await?;
            return Ok(());
        }
        rest.truncate(usize::try_from(head.length).unwrap_or(usize::MAX));
        send.write_all(&rest).await?;
        tokio::io::copy(&mut (&mut from).take(head.length - rest.len() as u64), &mut send).await?;
        // The browser went away, or wants more than was looked at.
        from.read_u8().await.map(drop)
    };
    let answering = async {
        tokio::io::copy(&mut receive, &mut to).await?;
        to.shutdown().await
    };
    tokio::select! {
        done = asking => done,
        done = answering => done,
    }
}

impl Guard {
    pub fn new(told: Told, key: Option<String>) -> Self {
        Self { told, key, state: Mutex::default() }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn opened(&self, here: u16) {
        self.lock().open.insert(here);
    }

    /// The browser was left. Whoever still waits is refused.
    pub fn forget(&self) {
        let before = std::mem::take(&mut *self.lock());
        // Numbers go on, so that a late answer is not one to a new question.
        self.lock().asked = before.asked;
        if !before.questions.is_empty() {
            (self.told)(json!([{"t": "reach_over"}]).to_string());
        }
    }

    pub fn answer(&self, id: u64, allow: bool) {
        let mut state = self.lock();
        let Some(at) = state.questions.iter().position(|question| question.id == id) else { return };
        let Question { site, port, answer, .. } = state.questions.remove(at);
        if !allow {
            state.refused.insert(site);
        } else if !site.is_empty() {
            state.allowed.insert((site, port));
        }
        answer.send_replace(Some(allow));
    }

    async fn ask(&self, site: String, port: u16) -> bool {
        let mut answer = {
            let mut state = self.lock();
            if state.allowed.contains(&(site.clone(), port)) {
                return true;
            }
            if state.refused.contains(&site) {
                return false;
            }
            let same = |question: &&Question| question.site == site && question.port == port;
            // Two that do not say who they are may be two.
            match state.questions.iter().find(same).filter(|_| !site.is_empty()) {
                Some(question) => question.answer.subscribe(),
                None if state.questions.len() >= MOST_QUESTIONS => return false,
                None => {
                    state.asked += 1;
                    let (answer, answered) = watch::channel(None);
                    let id = state.asked;
                    (self.told)(json!([{"t": "reach", "id": id, "site": site, "port": port}]).to_string());
                    state.questions.push(Question { id, site, port, answer });
                    answered
                }
            }
        };
        // Dropped without an answer when the browser is left.
        answer.wait_for(Option::is_some).await.is_ok_and(|answer| *answer == Some(true))
    }

    async fn allows(&self, head: &Head, here: u16, port: u16) -> bool {
        let verdict = head.judge(here, &self.lock().open);
        match verdict {
            Verdict::Pass => true,
            Verdict::Ask(site) => self.ask(site, port).await,
            Verdict::Refuse => false,
        }
    }

    /// One connection of whoever it is to a port of the computer.
    pub async fn serve(self: Arc<Self>, mut stream: TcpStream, way: Way) -> Result<()> {
        if self.key.is_none() && !is_own(&stream) {
            return Err(Error::other("another app"));
        }
        let here = stream.local_addr()?.port();
        let Some((mut head, rest)) = read_head(&mut stream).await? else { return Ok(()) };
        if self.key.as_ref().is_some_and(|key| !head.shows(key)) {
            return Err(Error::other("another app"));
        }
        if self.allows(&head, here, way.port).await {
            return exchange(&head, rest, &mut stream, way.open().await?).await;
        }
        // Without content, the browser stays at the page it has.
        let status =
            if head.is_page && head.site.is_some() { "204 No Content" } else { "403 Forbidden\r\nContent-Length: 0" };
        stream.write_all(format!("HTTP/1.1 {status}\r\nConnection: close\r\n\r\n").as_bytes()).await?;
        stream.shutdown().await
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::net::TcpListener;

    use super::*;

    const HERE: u16 = 3000;

    fn head(lines: &[&str]) -> Head {
        Head::parse(format!("GET / HTTP/1.1\r\n{}\r\n\r\n", lines.join("\r\n")).as_bytes()).unwrap()
    }

    #[test]
    fn a_download_that_only_says_its_page_is_let_in() {
        assert_eq!(judge(&["Referer: http://localhost:3000/a"]), Verdict::Pass);
        assert_eq!(judge(&["Referer: http://localhost:9999/a"]), Verdict::Refuse);
        assert_eq!(judge(&["Referer: https://a.example/"]), Verdict::Refuse);
        assert_eq!(judge(&[]), Verdict::Refuse);
    }

    #[test]
    fn the_key_is_asked_for_and_kept() {
        let mut own = head(&["Host: localhost:3000", "User-Agent: Safari Tive/abc"]);
        assert!(own.shows("abc"));
        assert!(own.passed_on().contains("User-Agent: Safari\r\n") && !own.passed_on().contains("abc"));
        for other in ["User-Agent: Safari", "User-Agent: Safari Tive/abcd", "X-Agent: Safari Tive/abc"] {
            assert!(!head(&["Host: localhost:3000", other]).shows("abc"), "{other}");
        }
    }

    fn judge(lines: &[&str]) -> Verdict {
        head(&[&["Host: localhost:3000"], lines].concat()).judge(HERE, &HashSet::from([HERE, 8000]))
    }

    fn ask(site: &str) -> Verdict {
        Verdict::Ask(site.into())
    }

    #[test]
    fn pages_of_the_computer_and_what_was_typed_pass() {
        assert_eq!(judge(&["Sec-Fetch-Site: none", "Sec-Fetch-Dest: document"]), Verdict::Pass);
        assert_eq!(judge(&["Sec-Fetch-Site: same-origin"]), Verdict::Pass);
        assert_eq!(judge(&["Sec-Fetch-Site: same-site"]), Verdict::Pass);
        assert_eq!(judge(&["Upgrade: websocket", "Origin: http://localhost:3000"]), Verdict::Pass);
        // To the browser, the two names of this phone are two sites.
        assert_eq!(judge(&["Sec-Fetch-Site: cross-site", "Origin: http://127.0.0.1:8000"]), Verdict::Pass);
        assert_eq!(judge(&["Sec-Fetch-Site: cross-site", "Referer: http://127.0.0.1:8000/a"]), Verdict::Pass);
    }

    #[test]
    fn websites_have_to_be_agreed_to() {
        assert_eq!(judge(&["Upgrade: websocket", "Origin: https://evil.example"]), ask("https://evil.example"));
        let page = ["Sec-Fetch-Site: cross-site", "Sec-Fetch-Dest: document"];
        assert_eq!(judge(&page), ask(""));
        assert_eq!(judge(&[&page[..], &["Referer: https://a.example/b?c"]].concat()), ask("https://a.example"));
        let picture = ["Sec-Fetch-Site: cross-site", "Sec-Fetch-Dest: image"];
        assert_eq!(judge(&[&picture[..], &["Referer: https://a.example/"]].concat()), ask("https://a.example"));
        // Nobody could be asked about.
        assert_eq!(judge(&picture), Verdict::Refuse);
        assert_eq!(judge(&["Sec-Fetch-Site: cross-site", "Origin: null"]), Verdict::Refuse);
        assert_eq!(judge(&["Upgrade: websocket", "Origin: null"]), Verdict::Refuse);
        assert_eq!(judge(&["Upgrade: websocket"]), Verdict::Refuse);
        assert_eq!(judge(&["Accept: */*"]), Verdict::Refuse);
    }

    #[test]
    fn detours_and_other_names_do_not_help() {
        // From a page of the computer by way of a website.
        let around = ["Sec-Fetch-Site: cross-site", "Referer: http://localhost:8000/"];
        assert_eq!(judge(&around), Verdict::Refuse);
        assert_eq!(judge(&[&around[..], &["Sec-Fetch-Dest: document"]].concat()), ask(""));
        let login = ["Sec-Fetch-Site: cross-site", "Sec-Fetch-Dest: document", "Referer: http://localhost:3000/"];
        assert_eq!(judge(&login), Verdict::Pass);
        // Served by another app on this phone.
        assert_eq!(judge(&["Upgrade: websocket", "Origin: http://localhost:7777"]), Verdict::Refuse);
        // A website whose name leads to this phone.
        for host in ["evil.example:3000", "localhost.evil.example:3000", "a.localhost:3000", "localhost:8000"] {
            let rebound = head(&[&format!("Host: {host}"), "Sec-Fetch-Site: same-origin"]);
            assert_eq!(rebound.judge(HERE, &HashSet::from([HERE, 8000])), Verdict::Refuse, "{host}");
        }
    }

    #[test]
    fn one_connection_carries_one_request() {
        let passed = head(&["Connection: keep-alive", "Host: localhost:3000"]).passed_on();
        assert_eq!(passed, "GET / HTTP/1.1\r\nHost: localhost:3000\r\nConnection: close\r\n\r\n");
        let socket = head(&["Connection: Upgrade", "Upgrade: websocket"]).passed_on();
        assert!(socket.ends_with("\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n"));
        assert!(Head::parse(b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n").is_none());
    }

    type Heard = Arc<Mutex<Vec<String>>>;

    fn guard() -> (Arc<Guard>, Heard) {
        let heard = Heard::default();
        let told = heard.clone();
        (Arc::new(Guard::new(Arc::new(move |update| told.lock().unwrap().push(update)), None)), heard)
    }

    async fn asked(guard: &Guard, count: usize) {
        while guard.lock().questions.len() < count {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[tokio::test]
    async fn an_answer_counts_until_the_browser_is_left() {
        let (guard, heard) = guard();
        let ask = |site: &str, port| {
            let (guard, site) = (guard.clone(), site.to_owned());
            tokio::spawn(async move { guard.ask(site, port).await })
        };
        let (first, second) = (ask("a", 1), ask("a", 1));
        asked(&guard, 1).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(heard.lock().unwrap().len(), 1, "both wait for one answer");
        guard.answer(1, true);
        assert!(first.await.unwrap() && second.await.unwrap());
        assert!(ask("a", 1).await.unwrap());
        // Another port is another question, and a no is for all of them.
        let other = ask("a", 2);
        asked(&guard, 1).await;
        guard.answer(2, false);
        assert!(!other.await.unwrap());
        assert!(!ask("a", 3).await.unwrap());

        let waiting: Vec<_> = (0..MOST_QUESTIONS as u16).map(|port| ask("b", port)).collect();
        asked(&guard, MOST_QUESTIONS).await;
        assert!(!ask("c", 1).await.unwrap(), "no more at once");
        guard.forget();
        for one in waiting {
            assert!(!one.await.unwrap());
        }
        let again = ask("a", 1);
        asked(&guard, 1).await;
        guard.forget();
        assert!(!again.await.unwrap());
    }

    #[tokio::test]
    async fn only_connections_of_this_app_are_its_own() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mine = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (accepted, _) = listener.accept().await.unwrap();
        assert!(is_own(&accepted));
        let port = listener.local_addr().unwrap().port().to_string();
        let mut other = std::process::Command::new("nc")
            .args(["127.0.0.1", &port])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let (accepted, _) = listener.accept().await.unwrap();
        assert!(!is_own(&accepted));
        other.kill().unwrap();
        other.wait().unwrap();
        drop(mine);
    }

    #[tokio::test]
    async fn a_second_request_on_the_same_connection_goes_nowhere() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut page = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (mut stream, _) = listener.accept().await.unwrap();
        page.write_all(b"POST / HTTP/1.1\r\nContent-Length: 4\r\n\r\nbodyGET /secret HTTP/1.1\r\n\r\n").await.unwrap();
        let (head, rest) = read_head(&mut stream).await.unwrap().unwrap();
        let (theirs, mut computer) = tokio::io::duplex(1 << 16);
        exchange(&head, rest, &mut stream, tokio::io::split(theirs)).await.unwrap();
        let mut got = String::new();
        computer.read_to_string(&mut got).await.unwrap();
        assert!(got.ends_with("\r\n\r\nbody"), "{got}");
    }
}
