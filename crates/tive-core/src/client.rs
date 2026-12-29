//! Keeps one connection to a bridge alive.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;
use tokio::sync::mpsc::error::{SendError, TryRecvError};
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
    pub commands: Commands,
    pub events: Events,
}

/// What an app says. Each command is for the connection that the app last heard of. If that is
/// gone, the command is as well, even if there is a new one already: once the app hears of
/// it, it says again what nobody confirmed. Otherwise something newer could get there first.
#[derive(Clone)]
pub struct Commands {
    sender: UnboundedSender<(u64, Value)>,
    heard: Arc<AtomicU64>,
}

impl Commands {
    pub fn send(&self, command: Value) -> Result<(), SendError<Value>> {
        let said = (self.heard.load(Ordering::Acquire), command);
        self.sender.send(said).map_err(|error| SendError(error.0.1))
    }
}

/// What an app hears. By taking `Connected` out of here it knows of that connection, so
/// whoever shares `Commands` between threads has to take and handle it in one go.
pub struct Events {
    receiver: UnboundedReceiver<Event>,
    /// It is there, but was not taken.
    next: Option<Event>,
    heard: Arc<AtomicU64>,
}

impl Events {
    fn taken(&self, event: Event) -> Event {
        if matches!(event, Event::Connected) {
            self.heard.fetch_add(1, Ordering::AcqRel);
        }
        event
    }

    pub async fn recv(&mut self) -> Option<Event> {
        std::future::poll_fn(|cx| self.poll_recv(cx)).await
    }

    pub fn poll_recv(&mut self, cx: &mut Context) -> Poll<Option<Event>> {
        match self.next.take() {
            Some(event) => Poll::Ready(Some(self.taken(event))),
            None => self.receiver.poll_recv(cx).map(|event| event.map(|event| self.taken(event))),
        }
    }

    pub fn try_recv(&mut self) -> Result<Event, TryRecvError> {
        let event = self.next.take().map_or_else(|| self.receiver.try_recv(), Ok)?;
        Ok(self.taken(event))
    }

    /// Waits until there is something to take. False once nothing will come any more.
    pub async fn ready(&mut self) -> bool {
        if self.next.is_none() {
            self.next = self.receiver.recv().await;
        }
        self.next.is_some()
    }
}

/// What is to be sent, on the side of the connections.
pub(crate) struct Outgoing {
    receiver: UnboundedReceiver<(u64, Value)>,
    /// How many connections there were.
    connection: u64,
}

impl Outgoing {
    /// There is a new connection. Has to come right before the app is told so.
    pub(crate) fn connected(&mut self) {
        self.connection += 1;
    }

    /// The next one for this connection.
    pub(crate) async fn recv(&mut self) -> Option<Value> {
        loop {
            let (heard, command) = self.receiver.recv().await?;
            // Before the first one there was none that it could have been for instead.
            if heard == self.connection || self.connection == 1 {
                return Some(command);
            }
        }
    }

    /// Written for a connection that is gone.
    pub(crate) fn forget(&mut self) {
        while self.receiver.try_recv().is_ok() {}
    }

    #[cfg(feature = "ssh")]
    pub(crate) fn is_closed(&self) -> bool {
        self.receiver.is_closed()
    }
}

/// Both sides of a `Client`.
pub(crate) fn sides() -> (Client, Outgoing, UnboundedSender<Event>) {
    let (sender, outgoing) = unbounded_channel();
    let (events, receiver) = unbounded_channel();
    let heard = Arc::<AtomicU64>::default();
    let client =
        Client { commands: Commands { sender, heard: heard.clone() }, events: Events { receiver, next: None, heard } };
    (client, Outgoing { receiver: outgoing, connection: 0 }, events)
}

/// Connects, and keeps reconnecting, until `commands` is dropped. Must be
/// called within a tokio runtime.
pub fn connect(endpoint: Endpoint) -> Client {
    let (client, mut outgoing, events) = sides();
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
            outgoing.forget();
        }
    });
    client
}

/// Runs one connection. Returns why it ended, or `None` if we are finished.
async fn session(
    endpoint: &Endpoint,
    outgoing: &mut Outgoing,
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
    outgoing.connected();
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

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio::net::TcpListener;

    use super::*;

    /// The app was busy while the connection was lost and made again, and has not heard of
    /// either yet. What it says now was meant for the one that is gone: it says it once more
    /// when it hears of the new one, after what it said before that.
    #[tokio::test]
    async fn what_was_said_for_a_lost_connection_does_not_go_out_on_the_next() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/ws", listener.local_addr().unwrap());
        let mut app = connect(Endpoint { url, token: "t".into() });
        let first = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await.unwrap();
        assert!(matches!(app.events.recv().await, Some(Event::Connected)));
        drop(first);
        let mut next = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await.unwrap();
        app.commands.send(json!("late")).unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(matches!(app.events.recv().await, Some(Event::Disconnected(_))));
        app.commands.send(json!("later")).unwrap();
        assert!(matches!(app.events.recv().await, Some(Event::Connected)));
        app.commands.send(json!("first")).unwrap();
        let heard = loop {
            if let Message::Text(text) = next.next().await.unwrap().unwrap() {
                break text;
            }
        };
        assert_eq!(heard.as_str(), "\"first\"");
    }
}
