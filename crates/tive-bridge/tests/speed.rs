//! How fast files come over each kind of way. Only for looking: `--ignored --nocapture`.
mod support;
use serde_json::json;
use std::time::{Duration, Instant};
use support::{Bridge, http, text};
use tive_core::client::Event;
use tive_core::gate::{Gate, Way};
use tive_core::remote::{self, Bridge as Place};
use tive_proto::link::Link;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "only measures"]
async fn speed() {
    let bridge = Bridge::start();
    let mut app = bridge.connect();
    let from = app.mark();
    app.send(json!({"type": "pair"}));
    let link = Link::parse(text(&app.wait_type(from, "pairing"), "link")).unwrap();
    println!("relay {:?}", link.relay);
    let place = Place {
        relay: link.relay.clone(),
        id: link.bridge.clone(),
        key: remote::new_key(),
        name: "x".into(),
        code: Some(link.code.clone()),
        from_computer: true,
        also: Vec::new(),
    };
    let (mut phone, _wake, tunnels) = remote::connect(place);
    while !matches!(phone.events.recv().await, Some(Event::Connected)) {}
    let began = Instant::now();
    let film = std::env::temp_dir().join("tive-speed.bin");
    std::fs::write(&film, vec![7_u8; 20_000_000]).unwrap();
    let gate = Gate::open(Way::There(tunnels.clone())).await.unwrap();
    for _ in 0..40 {
        if tunnels.is_direct() == Some(true) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    println!("direct {:?} after {:?}", tunnels.is_direct(), began.elapsed());
    for size in [1, 200_000, 5_000_000, 20_000_000] {
        for _ in 0..2 {
            let start = Instant::now();
            let (_, body) = http(
                &gate.address(&film.to_string_lossy(), &[]),
                "GET",
                &format!("Range: bytes=0-{}\r\n", size - 1),
                b"",
            )
            .await;
            println!("{:>9} bytes in {:?} after {:?}", body.len(), start.elapsed(), began.elapsed());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
