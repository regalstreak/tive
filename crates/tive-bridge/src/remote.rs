//! Phones, over iroh: a direct encrypted connection where there is one, and a
//! relay that cannot read it where not.
//!
//! Nothing here runs until somebody pairs a phone. A phone proves itself with
//! its own key; the code it is paired with works once, for a few minutes.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use iroh::endpoint::{Connection, presets};
use iroh::{Endpoint, RelayConfig, RelayMode, RelayUrl, SecretKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tive_core::mux::Pair;
use tive_proto::link::{self, ALPN, Link};
use tive_proto::seal;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

use crate::config::{same_token, write_private};
use crate::connection::Frame;
use crate::guests::{Guest, Rights};
use crate::hub::{Hub, Msg};
use crate::{log, now_ms, short};

const CODE_LASTS: Duration = Duration::from_secs(5 * 60);
/// Wrong codes before the right one stops working too.
const MOST_WRONG: u32 = 5;
const HELLO_TIMEOUT: Duration = Duration::from_secs(15);
/// Of the first message, from someone we do not know yet.
const HELLO_LARGEST: usize = 4096;
/// Connections that have not said who they are.
const MOST_UNKNOWN: usize = 32;
/// Of one computer, besides its own.
const MOST_KEYS: usize = 16;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    /// Its public key.
    pub id: String,
    pub name: String,
    pub paired_at: i64,
    #[serde(default)]
    pub seen_at: i64,
    /// `computer`, or nothing for a phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// What it may do, if not everything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rights: Option<Rights>,
    /// Other keys of the same computer, for its commands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// How to wake it, if it wants that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<Push>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Push {
    token: String,
    /// Only the phone and this machine have it.
    key: String,
}

struct Offer {
    code: String,
    until: Instant,
    wrong: u32,
}

#[derive(Default)]
struct State {
    devices: Vec<Device>,
    offer: Option<Offer>,
    /// Open connections, to end those of a phone that is removed.
    open: Vec<(String, Connection)>,
}

/// Cheap to clone; all of them are the same.
#[derive(Clone)]
pub struct Remote {
    folder: PathBuf,
    push: String,
    relays: String,
    /// Where the bridge itself listens, which no tunnel leads to.
    own_port: u16,
    unknown: Arc<tokio::sync::Semaphore>,
    hub: Hub,
    state: Arc<Mutex<State>>,
    endpoint: Arc<tokio::sync::OnceCell<Endpoint>>,
}

impl Remote {
    pub fn load(config: &crate::config::Config, hub: Hub) -> Self {
        let folder = &config.state_dir;
        let devices = std::fs::read(folder.join("devices.json")).ok();
        let devices = devices.and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        let state = State { devices, ..State::default() };
        let remote = Self {
            folder: folder.to_owned(),
            push: config.push.clone(),
            relays: config.relays.clone(),
            own_port: config.port,
            unknown: Arc::new(tokio::sync::Semaphore::new(MOST_UNKNOWN)),
            hub,
            state: Arc::new(Mutex::new(state)),
            endpoint: Arc::default(),
        };
        if !remote.devices().is_empty() {
            let remote = remote.clone();
            tokio::spawn(async move {
                if let Err(error) = remote.listen().await {
                    log!("phones cannot connect: {error}");
                }
            });
        }
        remote
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn devices(&self) -> Vec<Device> {
        self.lock().devices.clone()
    }

    fn save(&self, devices: &[Device]) {
        let body = serde_json::to_vec(devices).unwrap_or_default();
        if let Err(error) = write_private(&self.folder.join("devices.json"), &body) {
            log!("could not save paired phones: {error}");
        }
    }

    pub fn wire(&self) -> Value {
        let state = self.lock();
        let online = |device: &Device| state.open.iter().any(|(id, _)| *id == device.id);
        let devices = state.devices.iter().map(|device| {
            let mut wire = json!(device);
            wire["online"] = online(device).into();
            wire.as_object_mut().map(|wire| (wire.remove("push"), wire.remove("also")));
            wire
        });
        json!({"type": "devices", "devices": devices.collect::<Vec<_>>()})
    }

    /// Starts to be reachable, if need be, and returns a link for one phone.
    pub async fn offer(&self) -> anyhow::Result<String> {
        let endpoint = self.listen().await?;
        let code = uuid::Uuid::new_v4().simple().to_string();
        self.lock().offer = Some(Offer { code: code.clone(), until: Instant::now() + CODE_LASTS, wrong: 0 });
        let name = crate::config::hostname();
        let name = name.strip_suffix(".local").or(name.strip_suffix(".lan")).unwrap_or(&name).replace('-', " ");
        // Not worth failing for: without it, the phone looks the bridge up.
        tokio::time::timeout(Duration::from_secs(5), endpoint.online()).await.ok();
        let relay = endpoint.addr().relay_urls().next().map(ToString::to_string);
        Ok(Link { bridge: endpoint.id().to_string(), code, name, relay }.to_string())
    }

    pub fn withdraw(&self) {
        self.lock().offer = None;
    }

    pub fn remove(&self, id: &str) {
        let mut state = self.lock();
        state.devices.retain(|device| device.id != id);
        for (_, connection) in state.open.iter().filter(|(device, _)| device == id) {
            connection.close(1u32.into(), b"removed");
        }
        self.save(&state.devices);
    }

    /// It holds at once: the device is cut off, and comes back with these.
    pub fn set_rights(&self, id: &str, rights: Option<Rights>) -> Result<(), &'static str> {
        let mut state = self.lock();
        let device = state.devices.iter_mut().find(|device| device.id == id).ok_or("there is no such device")?;
        if device.rights == rights {
            return Ok(());
        }
        device.rights = rights;
        for (_, connection) in state.open.iter().filter(|(device, _)| device == id) {
            connection.close(0u32.into(), b"changed");
        }
        self.save(&state.devices);
        Ok(())
    }

    /// The rights of a connected one, unless it may do everything. None if it is gone meanwhile.
    fn limits(&self, id: &str) -> Option<Option<Guest>> {
        let state = self.lock();
        let device = state.devices.iter().find(|device| device.id == id)?;
        Some(device.rights.map(|rights| Guest::of_device(&device.id, &device.name, rights)))
    }

    /// A phone says how to wake it, or that it no longer wants to be.
    fn register(&self, id: &str, command: &Value) {
        let read = |key: &str| command[key].as_str().filter(|text| !text.is_empty() && text.len() < 1000);
        let push = read("token").zip(read("key").filter(|key| seal::read_key(key).is_some()));
        let push = push.map(|(token, key)| Push { token: token.into(), key: key.into() });
        let mut state = self.lock();
        let Some(device) = state.devices.iter_mut().find(|device| device.id == id) else { return };
        if device.push != push {
            device.push = push;
            self.save(&state.devices);
        }
    }

    /// What a computer calls itself when it runs commands. Only it can say so, over
    /// its own connection, and they go when it is removed.
    fn also(&self, id: &str, command: &Value) {
        let keys = command["keys"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let keys = keys.filter(|key| key.parse::<iroh::EndpointId>().is_ok()).take(MOST_KEYS).map(str::to_owned);
        let keys: Vec<_> = keys.collect();
        let mut state = self.lock();
        // Never one that is a device of its own, which could then not be removed.
        let is_known = |key: &String| state.devices.iter().any(|device| device.id == *key);
        let keys: Vec<_> = keys.into_iter().filter(|key| !is_known(key)).collect();
        let Some(device) = state.devices.iter_mut().find(|device| device.id == id) else { return };
        if device.also != keys {
            device.also = keys;
            self.save(&state.devices);
        }
    }

    /// Tells phones something, also those that are not connected.
    pub fn notify(&self, notice: &Value) {
        let wanting = self.devices().into_iter().filter_map(|device| device.push);
        for push in wanting {
            let Some(sealed) = seal::read_key(&push.key).and_then(|key| seal::seal(&key, &notice.to_string())) else {
                continue;
            };
            let remote = self.clone();
            tokio::spawn(async move { remote.wake(&push.token, &sealed).await });
        }
    }

    async fn wake(&self, token: &str, sealed: &str) {
        let Ok(http) = crate::speech::http() else { return log!("cannot wake phones: no HTTP") };
        // The network may just be coming back, as after sleep.
        for wait in [0, 5, 30] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let asked = http.post(format!("{}/send", self.push)).json(&json!({"token": token, "sealed": sealed}));
            let asked = asked.timeout(Duration::from_secs(20));
            match asked.send().await.map(|answer| answer.status().as_u16()) {
                Ok(204) => return,
                Ok(410) => {
                    let mut state = self.lock();
                    for device in &mut state.devices {
                        device.push.take_if(|push| push.token == token);
                    }
                    return self.save(&state.devices);
                }
                Ok(status @ 400..500) => return log!("phone not woken: {status}"),
                Ok(status) => log!("phone not woken: {status}"),
                Err(error) => log!("phone not woken: {error}"),
            }
        }
    }

    async fn listen(&self) -> anyhow::Result<&Endpoint> {
        self.endpoint
            .get_or_try_init(|| async {
                let key = self.key()?;
                let builder = Endpoint::builder(presets::N0).secret_key(key).alpns(vec![ALPN.to_vec()]);
                let builder = builder.relay_mode(relay_mode(&self.relays));
                let endpoint = builder.bind().await.map_err(|error| anyhow::anyhow!("{error}"))?;
                log!("phones can connect to {}", short(&endpoint.id().to_string()));
                let remote = self.clone();
                let accepting = endpoint.clone();
                tokio::spawn(async move {
                    while let Some(incoming) = accepting.accept().await {
                        let remote = remote.clone();
                        // The oldest give up by themselves after a while.
                        let Ok(place) = remote.unknown.clone().try_acquire_owned() else {
                            incoming.refuse();
                            continue;
                        };
                        tokio::spawn(async move {
                            let Ok(connection) = incoming.await else { return };
                            if let Err(error) = remote.serve(connection, place).await {
                                log!("phone: {error}");
                            }
                        });
                    }
                });
                Ok(endpoint)
            })
            .await
    }

    /// The key that is this bridge's name to phones.
    fn key(&self) -> anyhow::Result<SecretKey> {
        let path = self.folder.join("remote.key");
        if let Ok(stored) = std::fs::read(&path)
            && let Ok(bytes) = <[u8; 32]>::try_from(stored)
        {
            return Ok(SecretKey::from_bytes(&bytes));
        }
        let key = SecretKey::generate();
        write_private(&path, &key.to_bytes())?;
        Ok(key)
    }

    /// Lets a known phone in, or one with the code on screen. Returns the device it is.
    fn admit(&self, id: &str, hello: &Value) -> Result<String, &'static str> {
        let mut state = self.lock();
        let name: String = hello["name"].as_str().unwrap_or("Phone").chars().take(40).collect();
        if let Some(device) =
            state.devices.iter_mut().find(|device| device.id == id || device.also.iter().any(|key| key == id))
        {
            device.seen_at = now_ms();
            let id = device.id.clone();
            self.save(&state.devices);
            return Ok(id);
        }
        let Some(code) = hello["code"].as_str() else { return Err("this device is not paired with it") };
        let offer = state.offer.as_mut().filter(|offer| offer.until > Instant::now());
        let Some(offer) = offer else { return Err("the code is no longer valid; show a new one") };
        if !same_token(&offer.code, code) {
            offer.wrong += 1;
            if offer.wrong >= MOST_WRONG {
                state.offer = None;
            }
            return Err("wrong code");
        }
        state.offer = None;
        let kind = hello["kind"].as_str().filter(|kind| *kind == "computer").map(str::to_owned);
        let now = now_ms();
        state.devices.push(Device {
            id: id.to_owned(),
            name,
            paired_at: now,
            seen_at: now,
            kind,
            rights: None,
            also: Vec::new(),
            push: None,
        });
        self.save(&state.devices);
        Ok(id.to_owned())
    }

    async fn serve(&self, connection: Connection, place: tokio::sync::OwnedSemaphorePermit) -> anyhow::Result<()> {
        let device = connection.remote_id().to_string();
        let (mut send, mut receive) = tokio::time::timeout(HELLO_TIMEOUT, connection.accept_bi()).await??;
        let hello = tokio::time::timeout(HELLO_TIMEOUT, read_first(&mut receive)).await??;
        let hello: Value = serde_json::from_slice(&hello)?;
        let who = self.admit(&device, &hello);
        if let Err(why) = who {
            write(&mut send, json!({"type": "refused", "message": why}).to_string().as_bytes()).await?;
            send.finish()?;
            // Closing at once would cut the message off.
            tokio::time::timeout(Duration::from_secs(3), connection.closed()).await.ok();
            anyhow::bail!("{} refused: {why}", short(&device));
        }
        drop(place);
        // For a command, the computer it is run on.
        let (is_command, device) = who.map_or((false, device.clone()), |who| (who != device, who));
        let id = next_connection();
        self.lock().open.push((device.clone(), connection.clone()));
        // Read only now that a change of them would close the connection.
        let Some(limits) = self.limits(&device) else {
            self.lock().open.retain(|(_, other)| other.stable_id() != connection.stable_id());
            return Ok(connection.close(1u32.into(), b"removed"));
        };
        self.hub.send(Msg::Devices);
        let (sender, frames) = mpsc::unbounded_channel::<Frame>();
        self.hub.send(Msg::Connected { id, sender, local: false });
        if let Some(guest) = limits.clone() {
            self.hub.send(Msg::Guest { conn: id, guest });
        }
        let limited = limits.map(|_| self.hub.clone());
        // Every further stream leads to a server on this machine, for the
        // browser of the phone.
        let tunnels = connection.clone();
        let (own_port, state) = (self.own_port, self.folder.clone());
        let tunnels = tokio::spawn(async move {
            while let Ok((send, receive)) = tunnels.accept_bi().await {
                let (streams, state) = ((Box::new(receive) as _, Box::new(send) as _), state.clone());
                let limited = limited.clone();
                tokio::spawn(async move { tunnel(streams, own_port, state, limited).await });
            }
        });
        let register = |command: &Value| match command["type"].as_str() {
            _ if is_command => {}
            Some("also") => self.also(&device, command),
            _ => self.register(&device, command),
        };
        exchange(&self.hub, id, (Box::new(receive), Box::new(send)), frames, register).await;
        tunnels.abort();
        self.hub.send(Msg::Disconnected { conn: id });
        self.lock().open.retain(|(_, other)| other.stable_id() != connection.stable_id());
        self.hub.send(Msg::Devices);
        connection.close(0u32.into(), b"");
        Ok(())
    }
}

/// A number that no connection of this computer itself gets.
pub fn next_connection() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1 << 40);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Passes on what both say until one of them is gone.
pub async fn exchange(
    hub: &Hub,
    id: u64,
    (mut receive, mut send): Pair,
    mut frames: mpsc::UnboundedReceiver<Frame>,
    register: impl Fn(&Value),
) {
    let reading = async {
        while let Ok(message) = read(&mut receive).await {
            if let Ok(command) = serde_json::from_slice::<Value>(&message) {
                if ["register_push", "also"].iter().any(|kind| command["type"] == **kind) {
                    register(&command);
                    continue;
                }
                hub.send(Msg::Command { conn: id, command });
            }
        }
    };
    let writing = async {
        while let Some(frame) = frames.recv().await {
            if write(&mut send, frame.as_bytes()).await.is_err() {
                break;
            }
        }
    };
    tokio::select! {
        () = reading => {}
        () = writing => {}
    }
    send.shutdown().await.ok();
}

/// The nearest of these becomes the place to be met. If ours is gone, the others
/// still do.
fn relay_mode(ours: &str) -> RelayMode {
    let (only, ours) = ours.strip_prefix("only ").map_or((false, ours), |ours| (true, ours));
    let ours = ours.split([',', ' ']).filter_map(|url| url.trim().parse::<RelayUrl>().ok());
    // No UDP gets to ours, so it does not help to find direct ways; see `vendor/iroh/TIVE.md`.
    let ours = ours.map(|url| RelayConfig::new(url, None));
    let public = RelayMode::Default.relay_map();
    let public: Vec<_> = if only { Vec::new() } else { public.relays() };
    let public = public.into_iter().map(|relay| (*relay).clone());
    RelayMode::Custom(ours.chain(public).collect())
}

/// Does what a further stream asks for with its first message. A device that may not do
/// everything gets no ports, and only looks at files of projects.
async fn tunnel(mut streams: Pair, own_port: u16, state: PathBuf, limited: Option<Hub>) -> anyhow::Result<()> {
    let wanted = first(&mut streams.0).await?;
    if let Some(hub) = limited {
        anyhow::ensure!(
            wanted["http"] == true && wanted["listen"].is_null() && !wanted["take"].is_string(),
            "not allowed"
        );
        let mut stream = tokio::io::join(streams.0, streams.1);
        let request = crate::connection::read_request(&mut stream).await?;
        let (answer, may) = tokio::sync::oneshot::channel();
        hub.send(Msg::IsOfAProject(request.field("path").to_owned(), answer));
        let is_file = request.path == "/file" && ["GET", "HEAD"].contains(&&*request.method);
        anyhow::ensure!(is_file && may.await?, "not allowed");
        crate::media::answer(&mut stream, request, state).await?;
        return Ok(stream.shutdown().await?);
    }
    serve_stream(&wanted, streams, own_port, state).await
}

/// The first message of a stream, which says what it is for.
pub async fn first(stream: &mut (impl AsyncRead + Unpin)) -> anyhow::Result<Value> {
    let first = tokio::time::timeout(HELLO_TIMEOUT, read_first(stream)).await??;
    Ok(serde_json::from_slice(&first)?)
}

/// Joins a stream with the port it names, or answers what it asks about files.
pub async fn serve_stream(wanted: &Value, streams: Pair, own_port: u16, state: PathBuf) -> anyhow::Result<()> {
    if !wanted["listen"].is_null() || wanted["take"].is_string() {
        return crate::lends::serve(wanted, streams, own_port, &state).await;
    }
    if wanted["http"] == true {
        let mut stream = tokio::io::join(streams.0, streams.1);
        let request = crate::connection::read_request(&mut stream).await?;
        crate::media::answer(&mut stream, request, state).await?;
        stream.shutdown().await?;
        return Ok(());
    }
    let port = wanted["port"].as_u64().and_then(|port| u16::try_from(port).ok()).context("no port")?;
    anyhow::ensure!(port != own_port, "that is the bridge itself");
    // Many development servers listen on only one of the two.
    let server = match TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await {
        Ok(server) => server,
        Err(_) => TcpStream::connect((Ipv6Addr::LOCALHOST, port)).await?,
    };
    tive_core::mux::join(streams, server).await?;
    Ok(())
}

/// Something short, as it is, before anything large is taken.
async fn read_first(stream: &mut (impl AsyncRead + Unpin)) -> anyhow::Result<Vec<u8>> {
    let length = stream.read_u32().await? as usize;
    anyhow::ensure!(length <= HELLO_LARGEST, "too large");
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await?;
    Ok(body)
}

async fn read(stream: &mut (impl AsyncRead + Unpin)) -> anyhow::Result<Vec<u8>> {
    let header = stream.read_u32().await?;
    let mut body = vec![0; link::length(header)?];
    stream.read_exact(&mut body).await?;
    Ok(link::unpack(header, body)?)
}

async fn write(stream: &mut (impl AsyncWrite + Unpin), message: &[u8]) -> anyhow::Result<()> {
    stream.write_all(&link::pack(message)?).await?;
    stream.flush().await?;
    Ok(())
}
