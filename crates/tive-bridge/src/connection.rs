//! Client sockets: the HTTP head, authentication, and the WebSocket after it.

use std::collections::HashMap;
use std::io;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use base64::Engine as _;
use futures_util::{SinkExt as _, StreamExt as _};
use percent_encoding::percent_decode_str;
use serde_json::{Value, json};
use sha1::{Digest as _, Sha1};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Message, Utf8Bytes};

use crate::config::Config;
use crate::guests::Guest;
use crate::hands::Hands;
use crate::hub::{Hub, Msg};

const HEAD_LIMIT: usize = 64 * 1024;
const HEAD_TIMEOUT: Duration = Duration::from_secs(15);
const PING_EVERY: Duration = Duration::from_secs(30);
/// Prompts carry base64 images.
const MESSAGE_LIMIT: usize = 100 << 20;

pub type Frame = Utf8Bytes;

/// What `/health` reports, kept current by the hub.
#[derive(Clone, Default)]
pub struct Health {
    pub held: bool,
    pub owner: Value,
    pub processes: usize,
    pub instance: String,
}

#[derive(Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    /// Bytes that arrived behind the head.
    pub rest: Vec<u8>,
}

impl Request {
    /// Another host is a site whose name was made to lead to this computer.
    fn is_for_us(&self, port: u16) -> bool {
        let ours = ["127.0.0.1", "localhost", "[::1]"].map(|host| format!("{host}:{port}"));
        self.headers.get("host").is_some_and(|host| ours.contains(&host.to_lowercase()))
    }

    pub fn field(&self, name: &str) -> &str {
        self.query.get(name).map_or("", String::as_str)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    fn is_upgrade(&self) -> bool {
        self.header("upgrade").is_some_and(|to| to.eq_ignore_ascii_case("websocket"))
    }

    fn token(&self) -> &str {
        self.query.get("token").or_else(|| self.headers.get("x-pi-token")).map_or("", String::as_str)
    }
}

/// Reads up to the blank line ending an HTTP head, returning it and the rest.
async fn read_head<S: AsyncRead + Unpin>(stream: &mut S) -> io::Result<(String, Vec<u8>)> {
    let mut buffer = Vec::new();
    let read = async {
        loop {
            if let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                let rest = buffer.split_off(end + 4);
                return Ok((String::from_utf8_lossy(&buffer[..end]).into_owned(), rest));
            }
            if buffer.len() > HEAD_LIMIT {
                return Err(io::Error::other("header too large"));
            }
            if stream.read_buf(&mut buffer).await? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
    };
    tokio::time::timeout(HEAD_TIMEOUT, read).await?
}

pub async fn read_request<S: AsyncRead + Unpin>(stream: &mut S) -> io::Result<Request> {
    let (head, rest) = read_head(stream).await?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ').map(str::to_owned);
    let (method, target) = (first.next().unwrap_or_default(), first.next().unwrap_or_else(|| "/".into()));
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let decode = |s: &str| percent_decode_str(&s.replace('+', " ")).decode_utf8_lossy().into_owned();
    Ok(Request {
        method,
        path: format!("/{}", path.trim_matches('/')),
        query: query.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (decode(k), decode(v))).collect(),
        headers: lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_owned()))
            .collect(),
        rest,
    })
}

async fn respond<S: AsyncWrite + Unpin>(stream: &mut S, status: &str, body: &Value) {
    let body = body.to_string();
    let head = format!(
        "HTTP/1.1 {status}\r\nconnection: close\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
        body.len()
    );
    stream.write_all(format!("{head}{body}").as_bytes()).await.ok();
    stream.shutdown().await.ok();
}

/// The loopback listener: health checks, local apps and tests.
pub async fn listen(config: Arc<Config>, hub: Hub, health: watch::Receiver<Health>) -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, config.port)).await?;
    crate::log!(
        "listening on 127.0.0.1:{} (cwd: {}, sessions: {})",
        config.port,
        config.cwd.display(),
        config.sessions_dir.display()
    );
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, peer)) = listener.accept().await else { continue };
            stream.set_nodelay(true).ok();
            let (config, hub, health) = (config.clone(), hub.clone(), health.clone());
            tokio::spawn(async move {
                let Ok(request) = read_request(&mut stream).await else { return };
                // Browsers say which site asks. None has any business here, but for those that
                // the user let in, each with a key of its own.
                let from = request.header("origin");
                // One for a single project may come by a tunnel of the user, so under any name.
                if request.path == "/mcp" && from.is_none() && health.borrow().held {
                    return by_mcp(stream, &request, &config).await;
                }
                let guest = crate::guests::admit(&config.state_dir, request.token(), from);
                let guest = guest.filter(|guest| guest.folder.is_none());
                if !request.is_for_us(config.port) || (from.is_some() && guest.is_none()) {
                    return respond(&mut stream, "403 Forbidden", &json!({"error": "not for websites"})).await;
                }
                let state = health.borrow().clone();
                let allowed = config.allows(request.token());
                if let Some(guest) = guest.filter(|_| state.held && request.is_upgrade()) {
                    upgrade(stream, request, hub, Some(guest), None).await.ok();
                    return;
                }
                let upgrading = request.is_upgrade();
                if !upgrading && matches!(&*request.path, "/" | "/health") {
                    let status = if state.held { "200 OK" } else { "409 Conflict" };
                    if !allowed {
                        return respond(&mut stream, status, &json!({"ok": state.held})).await;
                    }
                    let body = json!({
                        "ok": state.held, "protocol": 2, "procs": state.processes, "instanceId": state.instance,
                        "pid": std::process::id(), "lockHeld": state.held, "owner": state.owner,
                    });
                    return respond(&mut stream, status, &body).await;
                }
                // Its secret stands for one schedule, and lets nobody in to anything else.
                if let Some(secret) = request.path.strip_prefix("/hook/")
                    && state.held
                {
                    return hooked(stream, &request, secret, &hub).await;
                }
                // A token is far too long to be guessed, so nobody is ever locked out:
                // any program here could do that to the user.
                if !allowed {
                    return respond(&mut stream, "401 Unauthorized", &json!({"error": "unauthorized"})).await;
                }
                if request.path == "/reach" && state.held {
                    let head = "HTTP/1.1 101 Switching Protocols\r\nupgrade: tive\r\nconnection: upgrade\r\n\r\n";
                    if stream.write_all(head.as_bytes()).await.is_ok() {
                        crate::reach::serve(stream, request.rest, hub, &config, peer.port()).await;
                    }
                    return;
                }
                if upgrading && !state.held {
                    let body = json!({"error": "standby: another bridge holds the lock", "owner": state.owner});
                    return respond(&mut stream, "409 Conflict", &body).await;
                }
                if !upgrading && request.path == "/file" && state.held {
                    crate::media::answer(&mut stream, request, config.state_dir.clone()).await.ok();
                    stream.shutdown().await.ok();
                    return;
                }
                if !upgrading {
                    return respond(&mut stream, "404 Not Found", &json!({"error": "not found"})).await;
                }
                let from = Peer { port: peer.port(), ours: config.port, state: config.state_dir.clone() };
                upgrade(stream, request, hub, None, Some(from)).await.ok();
            });
        }
    });
    Ok(())
}

/// Reads the body of a request. None if it is more than that, or does not come.
async fn body<S: AsyncRead + Unpin>(stream: &mut S, request: &Request, most: usize) -> Option<Vec<u8>> {
    let length = request.header("content-length").and_then(|length| length.parse::<usize>().ok()).unwrap_or(0);
    if length > most {
        return None;
    }
    let mut body = request.rest.clone();
    let read = async {
        while body.len() < length && stream.read_buf(&mut body).await? > 0 {}
        io::Result::Ok(())
    };
    tokio::time::timeout(HEAD_TIMEOUT, read).await.ok()?.ok()?;
    body.truncate(length);
    Some(body)
}

/// One call of a tool, or a question about them, by a guest that has a project.
async fn by_mcp<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S, request: &Request, config: &Config) {
    // Before anything is said to it: one that still sends would not hear it.
    let Some(body) = body(&mut stream, request, 1024 * 1024).await else {
        return respond(&mut stream, "413 Content Too Large", &json!({"error": "that is too much"})).await;
    };
    let key = request.header("authorization").and_then(|line| line.split_once(' '));
    let key = key.filter(|(kind, _)| kind.eq_ignore_ascii_case("bearer")).map(|(_, key)| key.trim());
    let guest = key.and_then(|key| crate::guests::admit(&config.state_dir, key, None));
    let Some(pass) = guest.and_then(|guest| Some(crate::mcp::Pass { folder: guest.folder?, acts: guest.acts })) else {
        let why = "not let in; see: tive guest add NAME --project";
        return respond(&mut stream, "401 Unauthorized", &json!({"error": why})).await;
    };
    if request.method != "POST" {
        return respond(&mut stream, "405 Method Not Allowed", &json!({"error": "send a POST"})).await;
    }
    let Ok(asked) = serde_json::from_slice::<Value>(&body) else {
        return respond(&mut stream, "400 Bad Request", &json!({"error": "that is no JSON"})).await;
    };
    match crate::mcp::for_guest(&asked, &pass, &config.state_dir).await {
        Some(said) => respond(&mut stream, "200 OK", &said).await,
        // It only told us something.
        None => {
            stream.write_all(b"HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await.ok();
            stream.shutdown().await.ok();
        }
    }
}

/// Starts a schedule that waits for a webhook, with what was sent.
async fn hooked<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S, request: &Request, secret: &str, hub: &Hub) {
    const MOST: usize = 256 * 1024;
    if request.method != "POST" {
        return respond(&mut stream, "405 Method Not Allowed", &json!({"error": "send a POST"})).await;
    }
    let Some(body) = body(&mut stream, request, MOST).await else {
        return respond(&mut stream, "413 Content Too Large", &json!({"error": "that is too much"})).await;
    };
    let (answer, heard) = tokio::sync::oneshot::channel();
    let body = String::from_utf8_lossy(&body).into_owned();
    hub.send(Msg::Hooked { secret: secret.to_owned(), body, answer });
    let Ok((status, said)) = heard.await else { return };
    respond(&mut stream, status, &said).await;
}

/// Where a connection of a program on this computer comes from.
#[derive(Clone)]
pub struct Peer {
    pub port: u16,
    pub ours: u16,
    pub state: PathBuf,
}

impl Peer {
    /// Which program that is. It takes a moment, so it is only asked when it counts.
    pub async fn hands(self) -> Hands {
        let found = tokio::task::spawn_blocking(move || crate::hands::of(self.port, self.ours, &self.state)).await;
        found.unwrap_or(Hands::Other)
    }
}

async fn upgrade<S>(
    mut stream: S,
    request: Request,
    hub: Hub,
    guest: Option<Guest>,
    peer: Option<Peer>,
) -> io::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let Some(key) = request.headers.get("sec-websocket-key") else {
        respond(&mut stream, "400 Bad Request", &json!({"error": "expected a WebSocket"})).await;
        return Err(io::Error::other("not a WebSocket request"));
    };
    let digest = Sha1::digest(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11"));
    let accept = base64::engine::general_purpose::STANDARD.encode(digest);
    let head = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await?;
    let limits = WebSocketConfig::default().max_message_size(Some(MESSAGE_LIMIT)).max_frame_size(Some(MESSAGE_LIMIT));
    let socket = WebSocketStream::from_partially_read(stream, request.rest, Role::Server, Some(limits)).await;
    serve(socket, hub, guest, peer).await;
    Ok(())
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut socket: WebSocketStream<S>,
    hub: Hub,
    guest: Option<Guest>,
    mut peer: Option<Peer>,
) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (sender, mut frames) = mpsc::unbounded_channel::<Frame>();
    hub.send(Msg::Connected { id, sender, local: true });
    if peer.is_some() {
        // Until it is known.
        hub.send(Msg::Hands { conn: id, hands: Hands::Other });
    }
    if let Some(guest) = guest {
        hub.send(Msg::Guest { conn: id, guest });
    }
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.reset();
    let mut alive = true;
    loop {
        tokio::select! {
            frame = frames.recv() => {
                let Some(frame) = frame else { break };
                if socket.send(Message::Text(frame)).await.is_err() {
                    break;
                }
            }
            message = socket.next() => {
                let Some(Ok(message)) = message else { break };
                alive = true;
                match message {
                    Message::Close(_) => break,
                    Message::Text(_) | Message::Binary(_) => {
                        if let Ok(command) = serde_json::from_slice(&message.into_data()) {
                            if crate::hands::needs(&command).is_some() && let Some(peer) = peer.take() {
                                hub.send(Msg::Hands { conn: id, hands: peer.hands().await });
                            }
                            hub.send(Msg::Command { conn: id, command });
                        }
                    }
                    _ => {}
                }
            }
            _ = ping.tick() => {
                if !std::mem::replace(&mut alive, false) {
                    crate::log!("conn {id}: keepalive timeout");
                    break;
                }
                if socket.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
            }
        }
    }
    hub.send(Msg::Disconnected { conn: id });
}
