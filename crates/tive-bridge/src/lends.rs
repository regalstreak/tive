//! A port of this computer that leads to another one, which asked for it: what
//! connects here goes through there. The same for the keys of the `ssh-agent` there.
//!
//! A stream that starts with `{listen: PORT | "agent"}` answers where it listens,
//! and then `{id}` for each connection. The other side takes that with a stream of
//! its own, `{take: ID}`. All of it ends with the first stream.

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::{LazyLock, Mutex, PoisonError};

use anyhow::{Context as _, ensure};
use serde_json::{Value, json};
use tive_core::mux::{Pair, Reading, Writing, join};
use tive_core::remote::write;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite};
use tokio::net::TcpListener;

/// Of those that nobody has taken yet.
const MOST_WAITING: usize = 256;

trait Both: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Both for T {}

/// By numbers that nobody could guess.
static WAITING: LazyLock<Mutex<HashMap<String, Box<dyn Both>>>> = LazyLock::new(Mutex::default);

/// Where the keys of another computer can be used, for a terminal here.
#[cfg(unix)]
pub fn agent_socket(state: &Path) -> std::path::PathBuf {
    state.join("ssh-agent.sock")
}

pub async fn serve(wanted: &Value, streams: Pair, own_port: u16, state: &Path) -> anyhow::Result<()> {
    if let Some(id) = wanted["take"].as_str() {
        let taken = WAITING.lock().unwrap_or_else(PoisonError::into_inner).remove(id);
        return Ok(join(streams, taken.context("nobody waits there any more")?).await?);
    }
    let (reading, mut writing) = streams;
    let lent = listen(&wanted["listen"], own_port, state, reading, &mut writing).await;
    if let Err(why) = &lent {
        write(&mut writing, &json!({"problem": format!("{why:#}")})).await?;
        tokio::io::AsyncWriteExt::shutdown(&mut writing).await?;
    }
    lent
}

async fn listen(
    what: &Value,
    own_port: u16,
    state: &Path,
    mut reading: Reading,
    writing: &mut Writing,
) -> anyhow::Result<()> {
    let mut ids = Vec::new();
    let mut left = [0; 1];
    let mut keep = async |stream: Box<dyn Both>, writing: &mut Writing| {
        let id = uuid::Uuid::new_v4().simple().to_string();
        {
            let mut waiting = WAITING.lock().unwrap_or_else(PoisonError::into_inner);
            if waiting.len() >= MOST_WAITING {
                return Ok(());
            }
            waiting.insert(id.clone(), stream);
        }
        ids.push(id.clone());
        write(writing, &json!({"id": id})).await
    };
    let done: anyhow::Result<()> = if what == "agent" {
        #[cfg(unix)]
        {
            let path = agent_socket(state);
            std::fs::remove_file(&path).ok();
            let listener = tokio::net::UnixListener::bind(&path).context("no place for the keys")?;
            std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
            write(writing, &json!({"at": path})).await?;
            let done = loop {
                tokio::select! {
                    accepted = listener.accept() => match accepted {
                        Ok((stream, _)) => if keep(Box::new(stream), writing).await.is_err() { break Ok(()) },
                        Err(why) => break Err(why.into()),
                    },
                    _ = reading.read(&mut left) => break Ok(()),
                }
            };
            std::fs::remove_file(&path).ok();
            done
        }
        #[cfg(not(unix))]
        {
            let _ = state;
            anyhow::bail!("not on Windows")
        }
    } else {
        let port = what.as_u64().and_then(|port| u16::try_from(port).ok()).context("no port")?;
        ensure!(port != own_port, "that is the bridge itself");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .await
            .with_context(|| format!("port {port} cannot be used there"))?;
        write(writing, &json!({"at": listener.local_addr()?.port()})).await?;
        loop {
            tokio::select! {
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) => if keep(Box::new(stream), writing).await.is_err() { break Ok(()) },
                    Err(why) => break Err(why.into()),
                },
                // Nothing more is said, so this is the end of it.
                _ = reading.read(&mut left) => break Ok(()),
            }
        }
    };
    let mut waiting = WAITING.lock().unwrap_or_else(PoisonError::into_inner);
    for id in ids {
        waiting.remove(&id);
    }
    done
}
