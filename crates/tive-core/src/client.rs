//! Keeps one connection to a bridge alive.

use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{Instant, timeout};
use tokio_tungstenite::connect_async_with_config;
use tokio_tungstenite::tungstenite::Message;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const PING_EVERY: Duration = Duration::from_secs(8);
const DEAD_AFTER: Duration = Duration::from_secs(20);
const RETRY: (Duration, Duration) = (Duration::from_millis(300), Duration::from_secs(15));

#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    /// `ws://127.0.0.1:8787/ws` for a bridge on this machine.
    pub url: String,
    pub token: String,
}

pub enum Event {
    Connected,
    Disconnected(String),
    /// The bridge does not let us in, and trying again will not help.
    Refused(String),
    Frame(Value),
}

pub struct Client {
    pub commands: UnboundedSender<Value>,
    pub events: UnboundedReceiver<Event>,
}

/// Connects, and keeps reconnecting, until `commands` is dropped. Must be
/// called within a tokio runtime.
pub fn connect(endpoint: Endpoint) -> Client {
    let (commands, mut outgoing) = unbounded_channel();
    let (events, incoming) = unbounded_channel();
    tokio::spawn(async move {
        let mut wait = RETRY.0;
        loop {
            let mut was_good = false;
            let ended = session(&endpoint, &mut outgoing, &events, &mut was_good).await;
            let Some(reason) = ended else { return };
            if events.send(Event::Disconnected(reason)).is_err() {
                return;
            }
            // Where something was heard, it is worth trying again at once.
            if was_good {
                wait = RETRY.0;
            }
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(RETRY.1);
            // Written for the connection that is gone.
            while outgoing.try_recv().is_ok() {}
        }
    });
    Client { commands, events: incoming }
}

/// Runs one connection. Returns why it ended, or `None` if we are finished.
async fn session(
    endpoint: &Endpoint,
    outgoing: &mut UnboundedReceiver<Value>,
    events: &UnboundedSender<Event>,
    was_good: &mut bool,
) -> Option<String> {
    let url = format!("{}?token={}", endpoint.url, utf8_percent_encode(&endpoint.token, NON_ALPHANUMERIC));
    // Sent at once: a key typed in a terminal must not wait for the one before
    // to be confirmed.
    let connecting = connect_async_with_config(url, None, true);
    let mut socket = match timeout(CONNECT_TIMEOUT, connecting).await {
        Ok(Ok((socket, _))) => socket,
        Ok(Err(error)) => return Some(error.to_string()),
        Err(_) => return Some("timed out".into()),
    };
    events.send(Event::Connected).ok()?;
    let mut ping = tokio::time::interval(PING_EVERY);
    let mut heard = Instant::now();
    loop {
        tokio::select! {
            command = outgoing.recv() => {
                if let Err(error) = socket.send(Message::text(command?.to_string())).await {
                    return Some(error.to_string());
                }
            }
            message = socket.next() => {
                heard = Instant::now();
                match message {
                    Some(Ok(Message::Text(text))) => {
                        *was_good = true;
                        if let Ok(frame) = serde_json::from_str(&text) {
                            events.send(Event::Frame(frame)).ok()?;
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(error)) => return Some(error.to_string()),
                    None => return Some("connection closed".into()),
                }
            }
            _ = ping.tick() => {
                if heard.elapsed() > DEAD_AFTER {
                    return Some("no answer".into());
                }
                if let Err(error) = socket.send(Message::Ping(Default::default())).await {
                    return Some(error.to_string());
                }
            }
        }
    }
}
