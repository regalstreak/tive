//! A line that breaks at any byte, and a bridge that is killed at any moment. Whoever
//! uses the app must not notice: nothing said is lost, and nothing is there twice.

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use support::{Bridge, TOKEN};
use tive_core::client::{self, Client, Endpoint};
use tive_core::replica::Replica;
use tive_proto::Role;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

/// The same numbers in each run, so that what fails fails again.
struct Dice(AtomicU64);

impl Dice {
    fn throw(&self, below: u64) -> u64 {
        let now = self.0.load(Ordering::Relaxed);
        let next = now.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0.store(next, Ordering::Relaxed);
        (now >> 33) % below
    }
}

/// Passes bytes on, late and in odd pieces, and lets go of both sides after some of them.
async fn bad_line(to: u16, dice: Arc<Dice>, cuts: Arc<AtomicUsize>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut app, _)) = listener.accept().await {
            let (dice, cuts) = (dice.clone(), cuts.clone());
            tokio::spawn(async move {
                let Ok(mut bridge) = TcpStream::connect(("127.0.0.1", to)).await else { return };
                let (mut from_app, mut from_bridge) = (vec![0; 1500], vec![0; 1500]);
                let mut left =
                    if cuts.load(Ordering::Relaxed) == 0 { usize::MAX } else { 8_000 + dice.throw(60_000) as usize };
                loop {
                    let (part, there) = tokio::select! {
                        read = app.read(&mut from_app) => (&from_app[..read.unwrap_or(0)], &mut bridge),
                        read = bridge.read(&mut from_bridge) => (&from_bridge[..read.unwrap_or(0)], &mut app),
                    };
                    if part.is_empty() {
                        return;
                    }
                    if dice.throw(8) == 0 {
                        tokio::time::sleep(Duration::from_millis(dice.throw(40))).await;
                    }
                    let part = &part[..part.len().min(left)];
                    // The bridge is only for those who came to its own address.
                    let named =
                        String::from_utf8_lossy(part).replace(&format!("127.0.0.1:{port}"), &format!("127.0.0.1:{to}"));
                    let named = if part.starts_with(b"GET ") { named.into_bytes() } else { part.to_vec() };
                    if there.write_all(&named).await.is_err() {
                        return;
                    }
                    left -= part.len();
                    if left == 0 {
                        cuts.store(cuts.load(Ordering::Relaxed).saturating_sub(1), Ordering::Relaxed);
                        return;
                    }
                }
            });
        }
    });
    port
}

/// Takes whoever comes at once, and passes them on as soon as the bridge is there, as where the system itself goes on trying.
/// What an app says while it is `deaf` is lost.
async fn patient_line(to: u16, deaf: Arc<AtomicBool>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut app, _)) = listener.accept().await {
            let deaf = deaf.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let Ok(byte) = app.read_u8().await else { return };
                    head.push(byte);
                }
                let head =
                    String::from_utf8_lossy(&head).replace(&format!("127.0.0.1:{port}"), &format!("127.0.0.1:{to}"));
                let mut bridge = loop {
                    match TcpStream::connect(("127.0.0.1", to)).await {
                        Ok(bridge) => break bridge,
                        Err(_) => tokio::time::sleep(Duration::from_millis(5)).await,
                    }
                };
                bridge.write_all(head.as_bytes()).await.ok();
                let ((mut from_app, mut to_app), (mut from_bridge, mut to_bridge)) = (app.split(), bridge.split());
                let up = async {
                    let mut piece = vec![0; 4096];
                    while let Ok(count @ 1..) = from_app.read(&mut piece).await {
                        if !deaf.load(Ordering::Relaxed) && to_bridge.write_all(&piece[..count]).await.is_err() {
                            return;
                        }
                    }
                };
                tokio::select! {
                    () = up => {}
                    _ = tokio::io::copy(&mut from_bridge, &mut to_app) => {}
                }
            });
        }
    });
    port
}

/// An app, without its window.
struct Phone {
    client: Client,
    replica: Replica,
}

impl Phone {
    fn new(port: u16) -> Self {
        let endpoint = Endpoint { url: format!("ws://127.0.0.1:{port}/ws"), token: TOKEN.into() };
        Self { client: client::connect(endpoint), replica: Replica::default() }
    }

    async fn until(&mut self, what: &str, is_so: impl Fn(&Replica) -> bool) {
        let waiting = async {
            loop {
                for command in self.replica.take_outbox() {
                    self.client.commands.send(command).ok();
                }
                if is_so(&self.replica) {
                    return;
                }
                let event = self.client.events.recv().await.expect("the client goes on by itself");
                self.replica.hear(event);
            }
        };
        let waited = tokio::time::timeout(Duration::from_secs(90), waiting).await;
        assert!(
            waited.is_ok(),
            "waited in vain for {}; there is {:.2000?}",
            &what[..what.len().min(40)],
            said(&self.replica)
        );
    }

    async fn turn(&mut self, text: &str) {
        self.replica.send(text, Vec::new());
        self.until(text, |replica| is_answered(replica, text)).await;
    }
}

fn said(replica: &Replica) -> Vec<(Role, String)> {
    replica.messages.iter().map(|one| (one.role, one.text.clone())).collect()
}

/// It is there, something came after it, and nothing works any more.
fn is_answered(replica: &Replica, text: &str) -> bool {
    let at = replica.messages.iter().rposition(|one| one.role == Role::User && one.text == text);
    let has_answer = at.is_some_and(|at| replica.messages[at + 1..].iter().any(|one| one.role == Role::Assistant));
    replica.connected && has_answer && !replica.meta.busy
}

fn once_each(replica: &Replica, texts: &[String]) {
    let users: Vec<_> =
        said(replica).into_iter().filter(|(role, _)| *role == Role::User).map(|(_, text)| text).collect();
    assert_eq!(users, texts, "each once, and in order");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_or_doubled_on_a_line_that_breaks() {
    let bridge = Bridge::start();
    let sid = {
        let mut app = bridge.connect();
        app.new_chat(&bridge.project("a")).0
    };
    let (dice, cuts) = (Arc::new(Dice(AtomicU64::new(7))), Arc::new(AtomicUsize::new(12)));
    let port = bad_line(bridge.port(), dice, cuts.clone()).await;
    let mut phone = Phone::new(port);
    phone.until("a connection", |replica| replica.connected).await;
    phone.replica.open(&sid);
    let mut texts = Vec::new();
    for number in 0..8 {
        // Long, so that it often breaks in the middle of one.
        let text = format!("message {number} {}", "x".repeat(3000));
        phone.turn(&text).await;
        texts.push(text);
    }
    assert!(cuts.load(Ordering::Relaxed) < 9, "it broke a few times");
    once_each(&phone.replica, &texts);
    // And it is what one sees who comes new.
    let mut other = Phone::new(bridge.port());
    other.until("a connection", |replica| replica.connected).await;
    other.replica.open(&sid);
    other.until("the chat", |replica| is_answered(replica, &texts[7])).await;
    assert_eq!(said(&phone.replica), said(&other.replica));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bridge_killed_at_any_moment_keeps_every_chat_once() {
    let bridge = Bridge::start();
    let port = bridge.port();
    is_killed(bridge, port, None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nor_does_the_order_change_if_the_next_connection_is_there_before_the_app_knows() {
    let bridge = Bridge::start();
    let deaf = Arc::<AtomicBool>::default();
    let port = patient_line(bridge.port(), deaf.clone()).await;
    is_killed(bridge, port, Some(deaf)).await;
}

/// With a line that can be `deaf`, the bridge never hears of what is said last before it is killed.
async fn is_killed(mut bridge: Bridge, port: u16, deaf: Option<Arc<AtomicBool>>) {
    let sid = {
        let mut app = bridge.connect();
        let sid = app.new_chat(&bridge.project("a")).0;
        app.turn(&sid, "first", "p");
        sid
    };
    // `TIVE_DICE` tries other moments.
    let seed = std::env::var("TIVE_DICE").ok().and_then(|seed| seed.parse().ok()).unwrap_or(11);
    let dice = Dice(AtomicU64::new(seed));
    let mut phone = Phone::new(port);
    phone.until("a connection", |replica| replica.connected).await;
    phone.replica.open(&sid);
    phone.until("the chat", |replica| is_answered(replica, "first")).await;
    for number in 0..6 {
        let hears = |hears: bool| deaf.iter().for_each(|deaf| deaf.store(!hears, Ordering::Relaxed));
        hears(false);
        phone.replica.send(&format!("before {number}"), Vec::new());
        // It hears of it, or not, or has begun to answer.
        let wait = tokio::time::sleep(Duration::from_millis(dice.throw(60)));
        tokio::select! {
            () = wait => {}
            () = phone.until("nothing", |_| false) => {}
        }
        bridge.kill();
        hears(true);
        bridge.launch();
        if deaf.is_some() {
            // Not a moment to look at what comes, until there is a new connection.
            std::thread::sleep(Duration::from_millis(700));
        }
        phone.until("it to be back", |replica| replica.connected && !replica.is_loading()).await;
        phone.turn(&format!("after {number}")).await;
    }
    let users: Vec<_> =
        said(&phone.replica).into_iter().filter(|(role, _)| *role == Role::User).map(|(_, text)| text).collect();
    let mut wanted = vec!["first".to_owned()];
    wanted.extend((0..6).flat_map(|number| [format!("before {number}"), format!("after {number}")]));
    assert_eq!(users, wanted, "each once, and in order");
    assert_eq!(phone.replica.sessions.iter().filter(|row| row.sid == sid).count(), 1);
    assert_eq!(phone.replica.sessions.len(), 1, "no chat came of it");
}
