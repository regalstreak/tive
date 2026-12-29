//! The side of a phone, or of another computer, of the connection to a bridge
//! somewhere else.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use futures_util::StreamExt as _;
use iroh::endpoint::{Connection, RecvStream, SendStream, presets};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey, TransportAddr};
use serde_json::{Value, json};
use tive_proto::link::{self, ALPN};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{Instant, timeout};

use crate::client::{Client, Event};
use crate::mux::{Mux, Pair};

/// An attempt to connect can hang where a new one gets through at once, so the
/// first is short. Bad networks need the longer ones.
const CONNECT: (Duration, Duration) = (Duration::from_secs(6), Duration::from_secs(20));
const RETRY: (Duration, Duration) = (Duration::from_millis(500), Duration::from_secs(20));
/// One that could not be reached for the first of these is most likely off, and each attempt
/// costs a phone some 50 KB: from then on the second lies between them.
const GIVES_UP: (Duration, Duration) = (Duration::from_secs(3 * 60), Duration::from_secs(60));
/// Older than this, an attempt to connect starts over when the phone wakes.
const HANGS_AFTER: Duration = Duration::from_secs(1);
/// What was on its way while the phone slept has arrived after this.
const SETTLES: Duration = Duration::from_millis(300);
/// Quiet for this long after that, and the connection is gone.
const QUIET: Duration = Duration::from_millis(1200);

/// Both sides give a sign of life every 5 seconds. Without any for this long,
/// it is worth asking.
const SILENT: Duration = Duration::from_secs(6);
/// Whatever is sent is confirmed at once. Without that for so long, it is too.
const UNCONFIRMED: Duration = Duration::from_secs(2);
/// How often to look whether anything arrived. Costs no traffic.
const LOOK: Duration = Duration::from_secs(1);

/// Where a bridge is and who asks.
#[derive(Clone, Debug)]
pub struct Bridge {
    /// Its public key.
    pub id: String,
    /// A server it was once met at. It is looked up as well.
    pub relay: Option<String>,
    /// This phone's secret key, 32 bytes.
    pub key: [u8; 32],
    /// What the bridge calls this phone.
    pub name: String,
    /// The code that was scanned, until it has worked once.
    pub code: Option<String>,
    /// It is a computer that asks, and no phone.
    pub from_computer: bool,
    /// Names of other keys that are of the same computer, to be let in as well.
    pub also: Vec<String>,
}

/// The way to the network, for all connections of an app that has several. Each
/// with its own would push the others out of the relay, as they have one name.
#[derive(Clone, Default)]
pub struct Shared(Arc<tokio::sync::OnceCell<Endpoint>>);

async fn bind(key: &[u8; 32]) -> Result<Endpoint, String> {
    let key = SecretKey::from_bytes(key);
    Endpoint::builder(presets::N0).secret_key(key).bind().await.map_err(|error| error.to_string())
}

/// Enough of a bridge's key to compare by eye. None if it is not a key.
pub fn fingerprint(id: &str) -> Option<String> {
    let key = id.parse::<EndpointId>().ok()?.to_string();
    let parts: Vec<_> = key.as_bytes().chunks(4).take(4).map(String::from_utf8_lossy).collect();
    Some(parts.join(" "))
}

/// A new key for this phone. It is its name to every bridge, so it is kept.
pub fn new_key() -> [u8; 32] {
    SecretKey::generate().to_bytes()
}

/// The name that a key has for others.
pub fn public(key: &[u8; 32]) -> String {
    SecretKey::from_bytes(key).public().to_string()
}

enum Ended {
    /// Nobody wants the connection any more.
    Finished,
    /// The bridge does not let this phone in; asking again is no use.
    Refused(String),
    Lost(String),
    /// Found dead when the phone woke: worth trying again at once.
    Stale(&'static str),
}

/// Connects, and keeps reconnecting, until `commands` is dropped. Sending on
/// `wake` is for when the phone is back in someone's hand: it tries again at
/// once, or asks an open connection whether it still is one. That is answered
/// with the frame `pong`, or with `Disconnected` and a new connection.
pub fn connect(bridge: Bridge) -> (Client, UnboundedSender<()>, Tunnels) {
    connect_from(bridge, None, None)
}

/// The same, over a way to the network that others use as well. They have to
/// have the same key.
pub fn connect_sharing(bridge: Bridge, shared: &Shared) -> (Client, UnboundedSender<()>, Tunnels) {
    connect_from(bridge, None, Some(shared.clone()))
}

fn connect_from(
    bridge: Bridge,
    mut endpoint: Option<Endpoint>,
    shared: Option<Shared>,
) -> (Client, UnboundedSender<()>, Tunnels) {
    let (commands, mut outgoing) = unbounded_channel();
    let (events, incoming) = unbounded_channel();
    let (wake, mut woken) = unbounded_channel::<()>();
    let tunnels = Tunnels::default();
    let current = tunnels.0.clone();
    tokio::spawn(async move {
        let mut bridge = bridge;
        let mut wait = RETRY.0;
        let mut limit = CONNECT.0;
        let mut unreached = Instant::now();
        // Where it was met without a relay. The endpoint forgets that after a
        // minute, and to find out again takes seconds.
        let mut direct = Vec::new();
        loop {
            let started = Instant::now();
            if let Some(shared) = shared.as_ref().filter(|_| endpoint.is_none()) {
                endpoint = shared.0.get_or_try_init(|| bind(&bridge.key)).await.ok().cloned();
            }
            let ended =
                session(&mut bridge, &mut endpoint, &mut direct, limit, &mut outgoing, &mut woken, &events, &current)
                    .await;
            let was_connected = current.send_replace(None).is_some();
            limit = if was_connected { CONNECT.0 } else { (limit * 2).min(CONNECT.1) };
            let at_once = matches!(ended, Ended::Stale(_));
            match ended {
                Ended::Finished => break,
                Ended::Refused(why) => {
                    events.send(Event::Refused(why)).ok();
                    break;
                }
                Ended::Lost(why) => {
                    if events.send(Event::Disconnected(why)).is_err() {
                        break;
                    }
                }
                Ended::Stale(why) => {
                    if events.send(Event::Disconnected(why.into())).is_err() {
                        break;
                    }
                }
            }
            if at_once {
                wait = RETRY.0;
                while outgoing.try_recv().is_ok() {}
                continue;
            }
            // An attempt that failed can take as long as that too.
            if was_connected && started.elapsed() > RETRY.1 {
                wait = RETRY.0;
            }
            if was_connected {
                unreached = Instant::now();
            }
            let most = if unreached.elapsed() > GIVES_UP.0 { GIVES_UP.1 } else { RETRY.1 };
            tokio::select! {
                () = tokio::time::sleep(wait) => wait = (wait * 2).min(most),
                Some(()) = woken.recv() => {
                    wait = RETRY.0;
                    unreached = Instant::now();
                    if let Some(endpoint) = &endpoint {
                        endpoint.network_change().await;
                    }
                }
            }
            while outgoing.try_recv().is_ok() {}
        }
        if let Some(endpoint) = endpoint.filter(|_| shared.is_none()) {
            Endpoint::close(&endpoint).await;
        }
    });
    (Client { commands, events: incoming }, wake, tunnels)
}

type Streams = (Connection, SendStream, RecvStream, Value);

/// Connects and is let in. Returns the first frame as well.
async fn enter(
    bridge: &Bridge,
    endpoint: &mut Option<Endpoint>,
    direct: &[SocketAddr],
    limit: Duration,
) -> Result<Streams, Ended> {
    let lost = |error: &dyn std::fmt::Display| Ended::Lost(error.to_string());
    let id = bridge.id.parse::<EndpointId>().map_err(|_| Ended::Refused("the code is damaged".into()))?;
    let endpoint = match endpoint {
        Some(endpoint) => endpoint,
        None => endpoint.insert(bind(&bridge.key).await.map_err(Ended::Lost)?),
    };
    let mut address = EndpointAddr::new(id);
    if let Some(relay) = bridge.relay.as_ref().and_then(|relay| relay.parse().ok()) {
        address = address.with_relay_url(relay);
    }
    for known in direct {
        address = address.with_ip_addr(*known);
    }
    let late = |_| lost(&"the computer does not answer");
    let connecting = timeout(limit, endpoint.connect(address, ALPN));
    let connection = connecting.await.map_err(late)?.map_err(|error| lost(&error))?;
    let (mut send, mut receive) = connection.open_bi().await.map_err(|error| lost(&error))?;
    let mut hello = json!({"name": bridge.name, "code": bridge.code});
    if bridge.from_computer {
        hello["kind"] = "computer".into();
    }
    write(&mut send, &hello).await.map_err(|error| lost(&error))?;
    let first = timeout(limit, read(&mut receive)).await.map_err(late)?.map_err(|error| lost(&error))?;
    if first["type"] == "refused" {
        return Err(Ended::Refused(first["message"].as_str().unwrap_or("not allowed").to_owned()));
    }
    Ok((connection, send, receive, first))
}

#[allow(clippy::too_many_arguments)]
async fn session(
    bridge: &mut Bridge,
    endpoint: &mut Option<Endpoint>,
    direct: &mut Vec<SocketAddr>,
    limit: Duration,
    outgoing: &mut UnboundedReceiver<Value>,
    woken: &mut UnboundedReceiver<()>,
    events: &UnboundedSender<Event>,
    current: &watch::Sender<Option<Line>>,
) -> Ended {
    // Unlike `Instant`, this goes on while the phone sleeps.
    let started = SystemTime::now();
    let entered = {
        let entering = enter(bridge, endpoint, direct, limit);
        tokio::pin!(entering);
        loop {
            tokio::select! {
                entered = &mut entering => break Some(entered),
                Some(()) = woken.recv() => {
                    if started.elapsed().is_ok_and(|age| age < HANGS_AFTER) {
                        continue;
                    }
                    break None;
                }
            }
        }
    };
    let (connection, mut send, mut receive, first) = match entered {
        Some(Ok(streams)) => streams,
        Some(Err(ended)) => return ended,
        None => {
            if let Some(endpoint) = endpoint {
                endpoint.network_change().await;
            }
            return Ended::Stale("connecting took too long");
        }
    };
    bridge.code = None;
    current.send_replace(Some(Line::Direct(connection.clone())));
    let knows_also = first["also"] == true;
    if events.send(Event::Connected).is_err() || events.send(Event::Frame(first)).is_err() {
        return Ended::Finished;
    }
    let (answered, mut answers) = watch::channel(());
    let (ask, mut asked) = unbounded_channel();
    if !bridge.also.is_empty() && knows_also {
        ask.send(json!({"type": "also", "keys": bridge.also})).ok();
    }
    // Reading must not be cut short by something to write, or the next message
    // would start in the middle of this one.
    let events = events.clone();
    let reading = async move {
        loop {
            match read(&mut receive).await {
                Ok(frame) => {
                    if frame["type"] == "pong" {
                        answered.send_replace(());
                    }
                    if events.send(Event::Frame(frame)).is_err() {
                        return Ended::Finished;
                    }
                }
                Err(error) => return Ended::Lost(error.to_string()),
            }
        }
    };
    let (sent, mut unconfirmed) = watch::channel(());
    let writing = async {
        loop {
            let command = tokio::select! {
                command = outgoing.recv() => command,
                Some(ping) = asked.recv() => Some(ping),
            };
            let Some(command) = command else { return Ended::Finished };
            if let Err(error) = write(&mut send, &command).await {
                return Ended::Lost(error.to_string());
            }
            sent.send_replace(());
        }
    };
    // A connection that died while the phone slept, or with the bridge, does not
    // say so itself for half a minute.
    let checking = async {
        let arrived = || connection.stats().udp_rx.datagrams;
        let mut heard = (arrived(), Instant::now());
        // Since when something is sent that nobody confirmed.
        let mut waits: Option<Instant> = None;
        loop {
            tokio::select! {
                Some(()) = woken.recv() => {
                    while woken.try_recv().is_ok() {}
                    if let Some(endpoint) = endpoint.as_ref() {
                        endpoint.network_change().await;
                    }
                }
                Ok(()) = unconfirmed.changed() => {
                    waits.get_or_insert_with(Instant::now);
                    continue;
                }
                () = tokio::time::sleep(LOOK) => {
                    let count = arrived();
                    if count != heard.0 {
                        heard = (count, Instant::now());
                        waits = None;
                        continue;
                    }
                    // Far away, or with a bad signal, everything takes longer.
                    let patience = UNCONFIRMED.max(round_trip(&connection) * 4);
                    let is_quiet = heard.1.elapsed() > SILENT || waits.is_some_and(|since| since.elapsed() > patience);
                    if !is_quiet {
                        continue;
                    }
                }
            }
            answers.mark_unchanged();
            ask.send(json!({"type": "ping"})).ok();
            let quiet = QUIET.max(round_trip(&connection) * 2);
            if !answers_in_time(&mut answers, quiet, arrived).await {
                return Ended::Stale("the connection was gone");
            }
            heard = (arrived(), Instant::now());
            waits = None;
            // The question itself is confirmed by its answer.
            unconfirmed.mark_unchanged();
        }
    };
    let remembering = async {
        let mut paths = connection.paths_stream();
        while let Some(paths) = paths.next().await {
            let met = paths.iter().filter_map(|path| match path.remote_addr() {
                TransportAddr::Ip(address) => Some(*address),
                _ => None,
            });
            let met: Vec<_> = met.collect();
            if !met.is_empty() {
                *direct = met;
            }
        }
        std::future::pending().await
    };
    let ended = tokio::select! {
        ended = remembering => ended,
        ended = reading => ended,
        ended = writing => ended,
        ended = checking => ended,
    };
    connection.close(0u32.into(), b"");
    ended
}

/// How long something takes there and back, on the way that is in use.
fn round_trip(connection: &Connection) -> Duration {
    let paths = connection.paths();
    paths.iter().filter(|path| path.is_selected()).map(|path| path.rtt()).max().unwrap_or_default()
}

/// Waits for the answer as long as anything at all arrives: it can be behind
/// something large.
async fn answers_in_time(answers: &mut watch::Receiver<()>, quiet: Duration, arrived: impl Fn() -> u64) -> bool {
    loop {
        // What was sent before proves nothing, and is all here soon.
        if let Ok(answer) = timeout(SETTLES, answers.changed()).await {
            return answer.is_ok();
        }
        let before = arrived();
        if let Ok(answer) = timeout(quiet, answers.changed()).await {
            return answer.is_ok();
        }
        if arrived() == before {
            return false;
        }
    }
}

/// What carries the streams to another computer.
#[derive(Clone)]
pub enum Line {
    /// Between two keys, wherever they are.
    Direct(Connection),
    /// Over the pipes of a program that got there, such as `ssh`.
    Through(Mux),
}

impl Line {
    /// A stream that starts with what it is for.
    pub async fn open(&self, what: &Value) -> std::io::Result<Pair> {
        let (receive, mut send): Pair = match self {
            Line::Direct(connection) => {
                let (send, receive) = connection.open_bi().await.map_err(std::io::Error::other)?;
                (Box::new(receive), Box::new(send))
            }
            Line::Through(mux) => mux.open().await?,
        };
        write(&mut send, what).await?;
        Ok((receive, send))
    }
}

/// Ways to the servers on the machine of the bridge.
#[derive(Clone, Default)]
pub struct Tunnels(pub(crate) watch::Sender<Option<Line>>);

impl Tunnels {
    /// Whether it leads straight there, and not by way of a relay. None without a connection.
    pub fn is_direct(&self) -> Option<bool> {
        let Line::Direct(connection) = self.0.borrow().clone()? else { return Some(true) };
        let paths = connection.paths();
        Some(paths.iter().any(|path| path.is_selected() && matches!(path.remote_addr(), TransportAddr::Ip(_))))
    }

    /// How long something takes there and back. None if nobody measured it.
    pub fn round_trip(&self) -> Option<Duration> {
        let Line::Direct(connection) = self.0.borrow().clone()? else { return None };
        Some(round_trip(&connection)).filter(|time| !time.is_zero())
    }

    /// Until there is a connection.
    pub async fn ready(&self) {
        self.0.subscribe().wait_for(Option::is_some).await.ok();
    }

    /// A stream that starts with what it is for.
    pub async fn stream(&self, what: &Value) -> std::io::Result<Pair> {
        let line = self.0.borrow().clone();
        line.ok_or_else(|| std::io::Error::other("not connected"))?.open(what).await
    }

    /// A stream on which the bridge answers one request about a file.
    pub async fn files(&self) -> std::io::Result<Pair> {
        self.stream(&json!({"http": true})).await
    }

    /// Makes a port of that machine a port of this one: the same if it is free,
    /// as pages link to themselves with it. Closed when the task is aborted.
    /// Whoever finds the port can use it; see [`Tunnels::open_for`].
    pub async fn open(&self, port: u16) -> std::io::Result<(u16, JoinHandle<()>)> {
        self.open_as(port, port).await
    }

    /// The same, on another port of this one if that is free.
    pub async fn open_as(&self, port: u16, here: u16) -> std::io::Result<(u16, JoinHandle<()>)> {
        let serve = |stream, way: Way| async move { crate::mux::join(way.open().await?, stream).await };
        self.listen(port, here, serve).await
    }

    /// The same, but `serve` decides what becomes of each connection.
    pub async fn open_for<F>(
        &self,
        port: u16,
        serve: impl Fn(TcpStream, Way) -> F + Send + 'static,
    ) -> std::io::Result<(u16, JoinHandle<()>)>
    where
        F: Future<Output = std::io::Result<()>> + Send + 'static,
    {
        self.listen(port, port, serve).await
    }

    async fn listen<F>(
        &self,
        port: u16,
        here: u16,
        serve: impl Fn(TcpStream, Way) -> F + Send + 'static,
    ) -> std::io::Result<(u16, JoinHandle<()>)>
    where
        F: Future<Output = std::io::Result<()>> + Send + 'static,
    {
        let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, here)).await {
            Ok(listener) => listener,
            Err(_) => TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?,
        };
        let here = listener.local_addr()?.port();
        let way = Way { tunnels: self.clone(), port };
        let serving = tokio::spawn(async move {
            // With it, all that goes through ends.
            let mut open = JoinSet::new();
            loop {
                tokio::select! {
                    Ok((stream, _)) = listener.accept() => {
                        // What goes wrong is told by the browser's own error page.
                        open.spawn(serve(stream, way.clone()));
                    }
                    Some(_) = open.join_next() => {}
                }
            }
        });
        Ok((here, serving))
    }
}

/// The way to one port of the machine of the bridge.
#[derive(Clone)]
pub struct Way {
    tunnels: Tunnels,
    pub port: u16,
}

impl Way {
    pub async fn open(&self) -> std::io::Result<Pair> {
        self.tunnels.stream(&json!({"port": self.port})).await
    }
}

pub async fn read(stream: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Value> {
    let header = stream.read_u32().await?;
    let mut body = vec![0; link::length(header)?];
    stream.read_exact(&mut body).await?;
    serde_json::from_slice(&link::unpack(header, body)?).map_err(std::io::Error::other)
}

pub async fn write(stream: &mut (impl AsyncWrite + Unpin), message: &Value) -> std::io::Result<()> {
    stream.write_all(&link::pack(message.to_string().as_bytes())?).await?;
    stream.flush().await
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use iroh::address_lookup::MemoryLookup;

    use super::*;

    /// A computer on this machine that lets everyone in if it is told to, and
    /// answers pings as long as it is. And a phone that knows the way to it.
    async fn pair(lets_in: bool, answers: Arc<AtomicBool>) -> (Endpoint, Client, UnboundedSender<()>) {
        let here = || Endpoint::builder(presets::N0DisableRelay).clear_address_lookup();
        let computer = here().alpns(vec![ALPN.to_vec()]).bind().await.unwrap();
        let accepting = computer.clone();
        tokio::spawn(async move {
            while let Some(incoming) = accepting.accept().await {
                let Ok(connection) = incoming.await else { continue };
                let answers = answers.clone();
                tokio::spawn(async move {
                    let (mut send, mut receive) = connection.accept_bi().await.unwrap();
                    read(&mut receive).await.unwrap();
                    if lets_in {
                        write(&mut send, &json!({"type": "hello"})).await.unwrap();
                    }
                    while let Ok(command) = read(&mut receive).await {
                        if command["type"] == "ping" && answers.load(Ordering::SeqCst) {
                            write(&mut send, &json!({"type": "pong"})).await.unwrap();
                        }
                    }
                });
            }
        });
        let port = computer.bound_sockets().iter().find(|socket| socket.is_ipv4()).unwrap().port();
        let address = EndpointAddr::new(computer.id()).with_ip_addr((Ipv4Addr::LOCALHOST, port).into());
        let phone = here().address_lookup(MemoryLookup::from_endpoint_info([address])).bind().await.unwrap();
        let id = computer.id().to_string();
        let bridge = Bridge {
            id,
            relay: None,
            key: new_key(),
            name: "Pixel".into(),
            code: None,
            from_computer: false,
            also: Vec::new(),
        };
        let (client, wake, _) = connect_from(bridge, Some(phone), None);
        (computer, client, wake)
    }

    async fn next(client: &mut Client) -> String {
        let event = timeout(Duration::from_secs(10), client.events.recv()).await.expect("something happens");
        match event.expect("the connection goes on") {
            Event::Connected => "connected".into(),
            Event::Disconnected(why) => why,
            Event::Refused(why) => panic!("refused: {why}"),
            Event::Frame(frame) => frame["type"].as_str().unwrap_or_default().to_owned(),
        }
    }

    #[test]
    fn a_fingerprint_is_the_start_of_a_real_key() {
        let key = SecretKey::from_bytes(&[7; 32]).public().to_string();
        let shown = fingerprint(&key).unwrap();
        assert_eq!((shown.len(), shown.replace(' ', "")), (19, key[..16].to_owned()));
        assert_eq!(fingerprint("zz"), None);
    }

    #[tokio::test]
    async fn waking_checks_the_connection_and_replaces_a_dead_one() {
        let answers = Arc::new(AtomicBool::new(true));
        let (_computer, mut client, wake) = pair(true, answers.clone()).await;
        assert_eq!([next(&mut client).await, next(&mut client).await], ["connected", "hello"]);
        wake.send(()).unwrap();
        assert_eq!(next(&mut client).await, "pong");

        answers.store(false, Ordering::SeqCst);
        let asked = Instant::now();
        wake.send(()).unwrap();
        assert_eq!(next(&mut client).await, "the connection was gone");
        assert!(asked.elapsed() >= SETTLES + QUIET);
        let ended = Instant::now();
        assert_eq!([next(&mut client).await, next(&mut client).await], ["connected", "hello"]);
        assert!(ended.elapsed() < RETRY.0, "it does not wait before it connects again");
    }

    /// Who writes down today what goes over the wire cannot read it with a computer of
    /// later: the keys are agreed on in two ways at once, of which only one has to hold.
    #[tokio::test]
    async fn the_keys_hold_against_later_computers() {
        let here = || Endpoint::builder(presets::N0DisableRelay).clear_address_lookup();
        let computer = here().alpns(vec![ALPN.to_vec()]).bind().await.unwrap();
        let port = computer.bound_sockets().iter().find(|socket| socket.is_ipv4()).unwrap().port();
        let address = EndpointAddr::new(computer.id()).with_ip_addr((Ipv4Addr::LOCALHOST, port).into());
        // This one agrees to nothing else.
        let provider = rustls::crypto::CryptoProvider {
            kx_groups: vec![noq::crypto::rustls::X25519MLKEM768],
            ..rustls::crypto::ring::default_provider()
        };
        let phone = here().crypto_provider(Arc::new(provider)).bind().await.unwrap();
        let accepting = async { computer.accept().await.unwrap().await };
        let (there, connection) = tokio::join!(accepting, phone.connect(address, ALPN));
        assert!(there.is_ok() && connection.is_ok());
    }

    #[tokio::test]
    async fn waking_starts_an_attempt_over_that_hangs() {
        let (_computer, mut client, wake) = pair(false, Arc::default()).await;
        wake.send(()).unwrap();
        tokio::time::sleep(HANGS_AFTER + Duration::from_millis(200)).await;
        assert!(client.events.try_recv().is_err(), "a young attempt goes on");
        wake.send(()).unwrap();
        assert_eq!(next(&mut client).await, "connecting took too long");
    }

    #[tokio::test]
    async fn an_answer_may_be_late_as_long_as_something_arrives() {
        let (answered, mut answers) = watch::channel(());
        let started = Instant::now();
        let arriving = || started.elapsed().as_millis() as u64;
        let late = async {
            tokio::time::sleep(2 * (SETTLES + QUIET)).await;
            answered.send_replace(());
        };
        let (alive, ()) = tokio::join!(answers_in_time(&mut answers, QUIET, arriving), late);
        assert!(alive);
    }
}
