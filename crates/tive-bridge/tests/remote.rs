//! A phone, over the internet as a real one would be. Needs a network, so:
//! `cargo test -p tive-bridge --test remote -- --ignored`

mod support;

use std::time::Duration;

use serde_json::{Value, json};
use support::{Bridge, http, text};
use tive_core::client::{Client, Event};
use tive_core::gate::{Gate, Way};
use tive_core::remote::{self, Bridge as Place};
use tive_proto::link::Link;
use tive_proto::seal;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

async fn next(phone: &mut Client, what: &str, matches: impl Fn(&Event) -> bool) -> Event {
    let waiting = async {
        loop {
            let event = phone.events.recv().await.expect("the connection goes on");
            if matches(&event) {
                return event;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(40), waiting).await.unwrap_or_else(|_| panic!("timed out: {what}"))
}

fn is(kind: &'static str) -> impl Fn(&Event) -> bool {
    move |event| matches!(event, Event::Frame(frame) if frame["type"] == kind)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "goes over the internet"]
async fn a_phone_pairs_chats_and_is_removed() {
    let pushes = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", pushes.local_addr().unwrap());
    // Judged as for the user: this program counts as the app, and phones have keys of their own.
    let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
    let hands = format!("below={};{me}", std::process::id());
    let bridge = Bridge::start_with(vec![("TIVE_PUSH_URL".into(), address), ("TIVE_HANDS".into(), hands)]);
    let mut app = bridge.connect();
    let from = app.mark();
    app.send(json!({"type": "pair"}));
    let link = Link::parse(text(&app.wait_type(from, "pairing"), "link")).unwrap();
    let key = remote::new_key();
    let place = |key: [u8; 32], code: Option<&str>| Place {
        relay: link.relay.clone(),
        id: link.bridge.clone(),
        key,
        name: "Pixel".into(),
        code: code.map(str::to_owned),
        from_computer: true,
        also: Vec::new(),
    };

    // Not without the code, nor with a wrong one.
    for code in [None, Some("nonsense")] {
        let (mut stranger, ..) = remote::connect(place(remote::new_key(), code));
        next(&mut stranger, "a refusal", |event| matches!(event, Event::Refused(_))).await;
    }

    let (mut phone, _wake, tunnels) = remote::connect(place(key, Some(&link.code)));
    next(&mut phone, "to be let in", is("hello")).await;
    let sealing = [5; 32];
    let register = json!({"type": "register_push", "token": "t", "key": seal::write_key(&sealing)});
    phone.commands.send(register).unwrap();
    let paired = app.wait(from, "the phone to be listed", |f| {
        f["type"] == "devices" && f["devices"][0]["online"] == true && f["devices"][0]["name"] == "Pixel"
    });

    phone.commands.send(json!({"type": "new", "localId": "x"})).unwrap();
    let Event::Frame(created) = next(&mut phone, "a chat", is("created")).await else { unreachable!() };
    phone.commands.send(json!({"type": "prompt", "sid": created["sid"], "text": "hello", "localId": "p"})).unwrap();
    let done =
        |event: &Event| matches!(event, Event::Frame(frame) if frame["type"] == "status" && frame["done"] == true);
    next(&mut phone, "an answer", done).await;

    // It is also told by way of others, who cannot read it.
    let pushed = async {
        let (mut stream, _) = pushes.accept().await.unwrap();
        let mut request = String::new();
        while !request.ends_with('}') {
            let mut part = [0; 4096];
            let read = stream.read(&mut part).await.unwrap();
            request.push_str(std::str::from_utf8(&part[..read]).unwrap());
        }
        stream.write_all(b"HTTP/1.1 410 Gone\r\nContent-Length: 0\r\n\r\n").await.unwrap();
        request
    };
    let pushed = tokio::time::timeout(Duration::from_secs(20), pushed).await.expect("the phone is woken");
    let (head, body) = pushed.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /send"));
    let body: Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["token"], "t");
    let notice: Value = serde_json::from_str(&seal::open(&sealing, text(&body, "sealed")).unwrap()).unwrap();
    assert_eq!((&notice["sid"], &notice["blocked"]), (&created["sid"], &json!(false)));

    // The phone opens a page of the Mac, more than once and large.
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = server.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = server.accept().await {
            tokio::spawn(async move {
                let mut asked = [0; 4];
                stream.read_exact(&mut asked).await.unwrap();
                stream.write_all(&asked).await.unwrap();
                stream.write_all(&vec![b'x'; 300_000]).await.unwrap();
            });
        }
    });
    let (here, forwarding) = tunnels.open(port).await.unwrap();
    assert_ne!(here, port, "that one is taken, as this is the same machine");
    for asked in [b"page", b"icon"] {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", here)).await.unwrap();
        stream.write_all(asked).await.unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).await.unwrap();
        assert_eq!((&answer[..4], answer.len()), (&asked[..], 300_004));
    }

    // And its files, from any place in them, as a player does; and gives it some.
    let film = std::env::temp_dir().join(format!("tive film {}.mp4", std::process::id()));
    let bytes: Vec<u8> = (0..3_000_000_u32).map(|n| (n % 251) as u8).collect();
    std::fs::write(&film, &bytes).unwrap();
    let gate = Gate::open(Way::There(tunnels.clone())).await.unwrap();
    let address = gate.address(&film.to_string_lossy(), &[]);
    let (head, body) = http(&address, "GET", "Range: bytes=2000000-\r\n", b"").await;
    assert!(head.starts_with("HTTP/1.1 206") && head.contains("content-type: video/mp4"), "{head}");
    assert_eq!(body, &bytes[2_000_000..]);
    let (head, body) = http(&address, "PUT", "Content-Length: 5\r\n", b"hello").await;
    assert!(head.starts_with("HTTP/1.1 201"), "{head}");
    let saved: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(std::fs::read(text(&saved, "path")).unwrap(), b"hello");
    assert_eq!(std::fs::read(&film).unwrap(), bytes, "never over another");
    std::fs::remove_file(text(&saved, "path")).unwrap();
    std::fs::remove_file(&film).unwrap();
    forwarding.abort();
    forwarding.await.ok();
    assert!(tokio::net::TcpStream::connect(("127.0.0.1", here)).await.is_err());

    // A phone does not get to let others in.
    phone.commands.send(json!({"type": "pair"})).unwrap();
    next(&mut phone, "to be told no", is("error")).await;

    // The code worked once. The key works on, for this phone only.
    let (mut second, ..) = remote::connect(place(remote::new_key(), Some(&link.code)));
    next(&mut second, "a used code to be refused", |event| matches!(event, Event::Refused(_))).await;
    drop(phone);
    let (mut again, ..) = remote::connect(place(key, None));
    next(&mut again, "to come back", is("hello")).await;

    // Commands of that computer have keys of their own, which it named itself, and so
    // get in beside the app.
    drop(again);
    let mut naming = place(key, None);
    naming.also = tive_core::computers::command_ids(&key);
    let (mut again, _wake, ways) = remote::connect(naming);
    next(&mut again, "to be let in", is("hello")).await;
    again.commands.send(json!({"type": "ping"})).unwrap();
    next(&mut again, "what was said before to have arrived", is("pong")).await;
    let (mut command, ..) = remote::connect(place(tive_core::computers::command_key(&key, 3), None));
    next(&mut command, "to be let in as well", is("hello")).await;

    let device: &Value = &paired["devices"][0]["id"];
    // It may do less from now on, and at once.
    drop(command);
    app.send(json!({"type": "device_rights", "device": device, "rights": "chats"}));
    next(&mut again, "to come back", is("hello")).await;
    again.commands.send(json!({"type": "terminal_new", "id": "t", "cwd": "/"})).unwrap();
    let refused =
        |event: &Event| matches!(event, Event::Frame(frame) if frame["id"] == "t" && frame["code"] == "not_allowed");
    next(&mut again, "no terminal", refused).await;
    // Nor a port, nor a file outside of projects.
    let (here, _forwarding) = ways.open(port).await.unwrap();
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", here)).await.unwrap();
    stream.write_all(b"page").await.ok();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.ok();
    assert_eq!(answer.len(), 0);
    std::fs::write(&film, "secret").unwrap();
    let narrow = Gate::open(Way::There(ways.clone())).await.unwrap();
    let mut stream =
        tokio::net::TcpStream::connect(narrow.address(&film.to_string_lossy(), &[]).split('/').nth(2).unwrap())
            .await
            .unwrap();
    let path = narrow.address(&film.to_string_lossy(), &[]);
    let path = path.splitn(4, '/').nth(3).unwrap();
    stream.write_all(format!("GET /{path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.ok();
    assert!(!String::from_utf8_lossy(&answer).contains("secret"));
    again.commands.send(json!({"type": "prompt", "sid": created["sid"], "text": "hello", "localId": "q"})).unwrap();
    let done =
        |event: &Event| matches!(event, Event::Frame(frame) if frame["type"] == "status" && frame["done"] == true);
    next(&mut again, "an answer", done).await;
    let (mut command, ..) = remote::connect(place(tive_core::computers::command_key(&key, 3), None));
    next(&mut command, "to be let in as well", is("hello")).await;
    app.send(json!({"type": "remove_device", "device": device}));
    next(&mut again, "to be thrown out", |event| matches!(event, Event::Refused(_))).await;
    next(&mut command, "to be thrown out with it", |event| matches!(event, Event::Refused(_))).await;
}
