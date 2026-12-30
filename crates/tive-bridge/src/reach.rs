//! Whoever got to this computer by `ssh`, or by any other program with two pipes:
//! `tive reach` joins them with the bridge, starting that if it does not run, and
//! the bridge finds many streams in them. Each says first what it is for: an app
//! or a `tive` (`hello`), a port, or a file.

use std::net::Ipv4Addr;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context as _, ensure};
use serde_json::json;
use tive_core::mux::{Mux, Side};
use tive_core::ssh::READY;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

use crate::config::Config;
use crate::connection::{Frame, Peer};
use crate::hands::Hands;
use crate::hub::{Hub, Msg};
use crate::remote::{exchange, first, next_connection, serve_stream};

/// Who started a bridge that is only there while someone needs it.
pub const OWNER: &str = "reach";
/// How long a bridge may take to start.
const STARTS: Duration = Duration::from_secs(20);

/// The bridge's side of the pipes.
pub async fn serve(stream: TcpStream, rest: Vec<u8>, hub: Hub, config: &Config, port: u16) {
    let peer = Peer { port, ours: config.port, state: config.state_dir.clone() };
    // Somebody at another computer, unless an agent of this one started it.
    let hands = match peer.hands().await {
        Hands::Person => Hands::App,
        other => other,
    };
    let (from, to) = stream.into_split();
    let (_mux, mut streams) = Mux::start(tokio::io::join(std::io::Cursor::new(rest).chain(from), to), Side::Server);
    while let Some(mut stream) = streams.recv().await {
        let (hub, own_port, state, hands) = (hub.clone(), config.port, config.state_dir.clone(), hands.clone());
        tokio::spawn(async move {
            let Ok(wanted) = first(&mut stream.0).await else { return };
            if wanted["hello"] != true {
                serve_stream(&wanted, stream, own_port, state).await.ok();
                return;
            }
            let id = next_connection();
            let (sender, frames) = mpsc::unbounded_channel::<Frame>();
            // A command typed there is what `ssh HOST tive ..` would be. An app shows
            // another computer, and does not stand for this one.
            hub.send(Msg::Connected { id, sender, local: wanted["kind"] == "tive" });
            hub.send(Msg::Hands { conn: id, hands });
            exchange(&hub, id, stream, frames, |_| {}).await;
            hub.send(Msg::Disconnected { conn: id });
        });
    }
}

/// `tive reach`: joins its own pipes with the bridge.
pub async fn run() -> anyhow::Result<()> {
    let state = crate::cli::state();
    let mut stream = match connect(&state).await {
        Ok(stream) => stream,
        // It runs, but does not let us in: another one would not either.
        Err(why) if is_up(&state).await => return Err(why),
        Err(_) => {
            ensure(&state).await?;
            connect(&state).await?
        }
    };
    let (mut input, mut output) = (tokio::io::stdin(), tokio::io::stdout());
    let about = json!({"version": env!("CARGO_PKG_VERSION"), "name": crate::config::hostname(),
        "system": std::env::consts::OS, "home": std::env::home_dir()});
    output.write_all(format!("\n{READY}{about}\n").as_bytes()).await?;
    output.flush().await?;
    let (mut from, mut to) = stream.split();
    // Whichever ends first: the other has nobody to talk to then.
    tokio::select! {
        done = tokio::io::copy(&mut input, &mut to) => drop(done?),
        done = tokio::io::copy(&mut from, &mut output) => drop(done?),
    }
    Ok(())
}

/// Starts the bridge for someone who needs it now. It ends by itself when nobody does any more.
pub async fn ensure(state: &Path) -> anyhow::Result<()> {
    start(state)?;
    let until = tokio::time::Instant::now() + STARTS;
    while !is_up(state).await {
        ensure!(tokio::time::Instant::now() < until, "Tive does not start; see {}", state.join("bridge.log").display());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

async fn is_up(state: &Path) -> bool {
    let Ok((port, _)) = crate::cli::known(state) else { return false };
    TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.is_ok()
}

/// Gets into the bridge, up to where the pipes can be joined with it.
async fn connect(state: &Path) -> anyhow::Result<TcpStream> {
    let (port, token) = crate::cli::known(state)?;
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
    stream.set_nodelay(true)?;
    let ask = format!(
        "GET /reach?token={token} HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\nupgrade: tive\r\nconnection: upgrade\r\n\r\n"
    );
    stream.write_all(ask.as_bytes()).await?;
    let mut answer = Vec::new();
    while !answer.ends_with(b"\r\n\r\n") {
        ensure!(answer.len() < 4096, "that is not Tive");
        answer.push(stream.read_u8().await?);
    }
    let answer = String::from_utf8_lossy(&answer);
    ensure!(
        answer.starts_with("HTTP/1.1 101"),
        "Tive there does not know how to be reached this way: it has to be updated ({})",
        answer.lines().next().unwrap_or_default()
    );
    Ok(stream)
}

/// Starts the bridge, to go on when whoever needed it is gone.
fn start(state: &Path) -> anyhow::Result<()> {
    crate::config::private_folder(state)?;
    if !state.join("config.json").exists() {
        // Another user of this computer may have the usual port.
        let is_free = |port| std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok();
        let port = is_free(8787).or_else(|| is_free(0)).context("no port is free")?.local_addr()?.port();
        let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        let config = json!({"version": 1, "port": port, "token": token, "cwd": std::env::home_dir()});
        crate::config::write_private(&state.join("config.json"), &serde_json::to_vec_pretty(&config)?)?;
    }
    let (port, _) = crate::cli::known(state)?;
    let program = program()?;
    let log = std::fs::OpenOptions::new().create(true).append(true).open(state.join("bridge.log"))?;
    let mut command = std::process::Command::new(program);
    command
        .env("PORT", port.to_string())
        .env("PATH", tive_core::service::login_path())
        .env("TIVECODE_STATE_DIR", state)
        .env("TIVECODE_OWNER", OWNER)
        .env("PI_CWD", std::env::home_dir().unwrap_or_default())
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    for name in ["TIVE_CHAT", "TIVE_HOME", "SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY", "PI_TOKEN"] {
        command.env_remove(name);
    }
    // Out of the session of the ssh, which would take it along when it ends.
    #[cfg(unix)]
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(&mut command, || {
            libc::setsid();
            Ok(())
        });
    }
    #[cfg(windows)]
    {
        crate::windows::keep_pipes();
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0000_0008 | 0x0000_0200);
    }
    command.spawn().map(drop).context("Tive does not start")
}

/// The bridge, of which `tive` is another name.
fn program() -> anyhow::Result<std::path::PathBuf> {
    let ours = std::env::current_exe()?;
    let ours = crate::config::real(&ours).unwrap_or(ours);
    let bridge = ours.with_file_name(if cfg!(windows) { "tive-bridge.exe" } else { "tive-bridge" });
    let is_named = ours.file_stem().is_some_and(|name| name == "tive");
    ensure!(!is_named || bridge.is_file(), "the bridge is not beside {}", ours.display());
    Ok(if is_named { bridge } else { ours })
}
