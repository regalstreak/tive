//! Terminal sessions that attach themselves over a local socket.
//!
//! A `pi` running in a terminal with the tivecode-live extension connects here
//! so it can be followed and driven remotely without a second process writing
//! the same session file. Newline-delimited JSON; see
//! docs/LIVE_PI_SESSION_ATTACH_PLAN.md. Windows has no such sockets for Node, so
//! there the file says which port of this computer it is.

use std::io;
use std::path::Path;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
#[cfg(windows)]
use tokio::net::{TcpListener as Listener, TcpStream as Stream};
#[cfg(unix)]
use tokio::net::{UnixListener as Listener, UnixStream as Stream};
use tokio::sync::mpsc;

use crate::config::{Config, same_token, write_private};
use crate::hub::{Hub, Msg};
use crate::transcript::string;

/// Dropping the sender hangs up.
pub type Terminal = mpsc::UnboundedSender<Value>;

pub fn listen(config: &Config, hub: Hub) -> io::Result<()> {
    let path = &config.live_socket;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let listener = open(path)?;
    crate::log!("live attachment socket: {}", path.display());
    let token = match &config.live_token {
        Some(token) => token.clone(),
        None => stored_token(&config.state_dir.join("live.token"))?,
    };
    tokio::spawn(async move {
        for id in 1..=u64::MAX {
            let Ok((stream, _)) = listener.accept().await else { continue };
            tokio::spawn(serve(stream, id, token.clone(), hub.clone()));
        }
    });
    Ok(())
}

#[cfg(unix)]
fn open(path: &Path) -> io::Result<Listener> {
    use std::os::unix::fs::PermissionsExt as _;
    // It gets its name only once nobody else can open it.
    let unnamed = path.with_extension(format!("{}", std::process::id()));
    std::fs::remove_file(&unnamed).ok();
    let listener = Listener::bind(&unnamed)?;
    std::fs::set_permissions(&unnamed, std::fs::Permissions::from_mode(0o600))?;
    std::fs::rename(&unnamed, path)?;
    Ok(listener)
}

#[cfg(windows)]
fn open(path: &Path) -> io::Result<Listener> {
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    write_private(path, listener.local_addr()?.port().to_string().as_bytes())?;
    Listener::from_std(listener)
}

fn stored_token(path: &Path) -> io::Result<String> {
    if let Ok(token) = std::fs::read_to_string(path) {
        return Ok(token.trim().to_owned());
    }
    let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    write_private(path, token.as_bytes())?;
    Ok(token)
}

async fn serve(stream: Stream, id: u64, token: String, hub: Hub) {
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    let (terminal, mut outgoing) = mpsc::unbounded_channel::<Value>();

    let hello: Value =
        lines.next_line().await.ok().flatten().and_then(|l| serde_json::from_str(&l).ok()).unwrap_or_default();
    let problem = if string(&hello, "type") != Some("attach") {
        Some("expected attach")
    } else if !same_token(string(&hello, "token").unwrap_or_default(), &token) {
        Some("bad token")
    } else if string(&hello, "sid").is_none_or(str::is_empty) {
        Some("missing sid")
    } else {
        None
    };
    if let Some(reason) = problem {
        let reply = json!({"type": "attach_rejected", "reason": reason});
        writer.write_all(format!("{reply}\n").as_bytes()).await.ok();
        return;
    }
    let sid = string(&hello, "sid").unwrap_or_default().to_lowercase();
    hub.send(Msg::Attach { sid: sid.clone(), id, hello, terminal });
    loop {
        tokio::select! {
            line = lines.next_line() => match line {
                Ok(Some(line)) => {
                    if let Ok(message) = serde_json::from_str(&line) {
                        hub.send(Msg::Terminal { sid: sid.clone(), id, message });
                    }
                }
                _ => break,
            },
            message = outgoing.recv() => {
                let Some(message) = message else { break };
                if writer.write_all(format!("{message}\n").as_bytes()).await.is_err() {
                    break;
                }
            }
        }
    }
    hub.send(Msg::Detached { sid, id });
}
