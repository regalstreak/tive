//! Files of the computer, by way of an address.

mod support;

use serde_json::{Value, json};
use support::{Bridge, http, text};
use tive_core::gate::{Gate, Way};

#[tokio::test(flavor = "multi_thread")]
async fn files_have_an_address() {
    let bridge = Bridge::start();
    let folder = bridge.project("a");
    let film = folder.join("a b.mov");
    let bytes: Vec<u8> = (0..500_000_u32).map(|n| (n % 251) as u8).collect();
    std::fs::write(&film, &bytes).unwrap();
    let gate = Gate::open(Way::Here(bridge.port, support::TOKEN.into())).await.unwrap();
    let address = gate.address(&film.to_string_lossy(), &[]);

    let (head, body) = http(&address, "GET", "", b"").await;
    assert!(head.starts_with("HTTP/1.1 200") && head.contains("content-type: video/quicktime"), "{head}");
    assert_eq!(body, bytes);
    let (head, body) = http(&address, "GET", "Range: bytes=-10\r\n", b"").await;
    assert!(head.contains("content-range: bytes 499990-499999/500000"), "{head}");
    assert_eq!(body, &bytes[499_990..]);
    let (head, body) = http(&address, "HEAD", "", b"").await;
    assert!(head.contains("content-length: 500000") && body.is_empty(), "{head}");
    let tag = head.lines().find_map(|line| line.strip_prefix("etag: ")).unwrap().to_owned();
    assert!(http(&address, "GET", &format!("If-None-Match: {tag}\r\n"), b"").await.0.starts_with("HTTP/1.1 304"));
    // One that changed starts over rather than being glued together.
    let lines = "Range: bytes=5-\r\nIf-Range: \"other\"\r\n";
    assert_eq!(http(&address, "GET", lines, b"").await.1.len(), bytes.len());
    assert!(http(&address, "GET", "Range: bytes=900000-\r\n", b"").await.0.starts_with("HTTP/1.1 416"));

    // A photo that a phone took lying down, small.
    let photo = folder.join("photo.png");
    image(&photo);
    let (head, body) = http(&gate.address(&photo.to_string_lossy(), &[("thumb", "50")]), "GET", "", b"").await;
    assert!(head.starts_with("HTTP/1.1 200") && body.len() < 5000, "{head}");

    // Saving never writes over anything, and half a file is none.
    let (head, body) = http(&address, "PUT", "Content-Length: 3\r\n", b"new").await;
    let saved: Value = serde_json::from_slice(&body).unwrap();
    assert!(head.starts_with("HTTP/1.1 201") && text(&saved, "path").ends_with("a b 2.mov"), "{saved}");
    assert_eq!(std::fs::read(&film).unwrap(), bytes);
    let names = || std::fs::read_dir(&folder).unwrap().count();
    let before = names();
    let nowhere = gate.address(&folder.join("no/x").to_string_lossy(), &[]);
    assert!(http(&nowhere, "PUT", "Content-Length: 1\r\n", b"x").await.0.starts_with("HTTP/1.1 400"));
    assert_eq!(names(), before);

    // Neither without the secret of the address, nor past it to anything else.
    let (start, _) = address.split_once("/a%20b.mov").unwrap();
    let port = start.rsplit(':').next().unwrap().split('/').next().unwrap();
    let guessed = format!("http://127.0.0.1:{port}/guess/a?path=%2Fetc%2Fhosts");
    assert!(http(&guessed, "GET", "", b"").await.0.starts_with("HTTP/1.1 404"));
    let direct = format!("http://127.0.0.1:{}/file?path=%2Fetc%2Fhosts", bridge.port);
    assert!(http(&direct, "GET", "", b"").await.0.starts_with("HTTP/1.1 401"));
    let with_token = format!("{direct}&token={}", support::TOKEN);
    assert!(http(&with_token, "GET", "Origin: https://evil.example\r\n", b"").await.0.starts_with("HTTP/1.1 403"));

    // The apps learn what it is without getting all of it.
    let mut app = bridge.connect();
    app.send(json!({"type": "new", "localId": "n", "cwd": folder}));
    let sid = text(&app.wait_type(0, "created"), "sid").to_owned();
    app.send(json!({"type": "read_file", "sid": sid, "path": "photo.png", "byAddress": true}));
    let about = app.wait_type(0, "file");
    assert_eq!((&about["kind"], &about["data"]), (&json!("image/png"), &Value::Null));
    assert!(text(&about, "at").ends_with("photo.png"));
}

fn image(path: &std::path::Path) {
    // 200 by 100, black, written by hand so that no test needs a library for it.
    let row = [vec![0_u8], vec![0; 200]].concat();
    let raw: Vec<u8> = row.repeat(100);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut piece = |kind: &[u8; 4], body: &[u8]| {
        png.extend((body.len() as u32).to_be_bytes());
        let start = png.len();
        png.extend(kind);
        png.extend(body);
        let sum = crc(&png[start..]);
        png.extend(sum.to_be_bytes());
    };
    piece(b"IHDR", &[0, 0, 0, 200, 0, 0, 0, 100, 8, 0, 0, 0, 0]);
    let mut packed = vec![0x78, 0x01, 1];
    packed.extend((raw.len() as u16).to_le_bytes());
    packed.extend((!(raw.len() as u16)).to_le_bytes());
    packed.extend(&raw);
    let (mut a, mut b) = (1_u32, 0_u32);
    raw.iter().for_each(|byte| {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    });
    packed.extend(((b << 16) | a).to_be_bytes());
    piece(b"IDAT", &packed);
    piece(b"IEND", &[]);
    std::fs::write(path, png).unwrap();
}

fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0_u32, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| if sum & 1 == 1 { (sum >> 1) ^ 0xedb8_8320 } else { sum >> 1 })
    })
}
