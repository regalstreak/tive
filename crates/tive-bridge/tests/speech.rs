//! What is said becomes text, by way of services that are played here.

mod support;

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};
use support::{Bridge, text};

/// Google and OpenRouter in one. Keeps what it was asked.
fn services() -> (String, Arc<Mutex<Vec<(String, Value)>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let heard = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (mut head, mut byte) = (Vec::new(), [0]);
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) > 0 {
                head.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&head).into_owned();
            let length =
                head.lines().find_map(|line| line.to_lowercase().strip_prefix("content-length: ")?.parse().ok());
            let mut body = vec![0; length.unwrap_or(0)];
            stream.read_exact(&mut body).unwrap();
            let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let way = head.split(' ').nth(1).unwrap_or_default().to_owned();
            let allowed = head.contains("good-key") || way.ends_with("/models");
            let answer = match &*way {
                _ if !allowed => json!([{"error": {"message": "API key not valid."}}]),
                "/interactions" => {
                    json!({"steps": [{"type": "model_output", "content": [{"type": "text", "text": " 删除 the last function "}]}]})
                }
                "/audio/transcriptions" => json!({"text": "by another way"}),
                "/audio/transcriptions/models" => json!({"data": [{"id": "google/gemini-3.5-transcribe"}]}),
                _ => json!({"name": "models/gemini-transcribe-1"}),
            };
            heard.lock().unwrap().push((way, body));
            let (status, answer) = (if allowed { "200 OK" } else { "400 Bad Request" }, answer.to_string());
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                answer.len()
            );
            stream.write_all((head + &answer).as_bytes()).unwrap();
        }
    });
    (address, asked)
}

/// A second of a tone, as loud as said.
fn recording(loudness: f32) -> String {
    let mut file =
        b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\x00\x7d\0\0".to_vec();
    for n in 0..16_000 {
        file.extend((((n as f32 * 0.2).sin() * loudness * 32_000.) as i16).to_le_bytes());
    }
    BASE64_STANDARD.encode(file)
}

#[test]
fn what_is_said_becomes_text() {
    let (address, asked) = services();
    let home = std::env::temp_dir().join(format!("tive-speech-{}", std::process::id()));
    std::fs::create_dir_all(home.join(".whisper-cpp-models")).unwrap();
    // Too small to be one, so it is not offered.
    std::fs::write(home.join(".whisper-cpp-models/ggml-base.bin"), "nothing").unwrap();
    let bridge = Bridge::start_with(vec![
        ("HOME".into(), home.display().to_string()),
        ("USERPROFILE".into(), home.display().to_string()),
        ("GEMINI_API_KEY".into(), String::new()),
        ("GOOGLE_API_KEY".into(), String::new()),
        ("OPENROUTER_API_KEY".into(), "good-key".into()),
        ("TIVE_GOOGLE_URL".into(), address.clone()),
        ("TIVE_OPENROUTER_URL".into(), address),
    ]);
    let project = bridge.project("a");
    std::fs::write(project.join("useLayoutEffect.ts"), "").unwrap();
    let mut app = bridge.connect();
    app.send(json!({"type": "new", "localId": "n", "cwd": project}));
    let sid = text(&app.wait_type(0, "created"), "sid").to_owned();
    let states = |frame: &Value| {
        let models = frame["models"].as_array().unwrap().iter();
        models.map(|model| (text(model, "id").to_owned(), text(model, "state").to_owned())).collect::<Vec<_>>()
    };
    let is = |pairs: &[(&str, &str)]| pairs.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect::<Vec<_>>();

    // The best of what is here, and it is said which that is.
    app.send(json!({"type": "speech"}));
    let speech = app.wait_type(0, "speech");
    let there = is(&[("gemini", "key"), ("openrouter", "ready"), ("qwen3-asr", "absent"), ("whisper-turbo", "absent")]);
    assert_eq!((states(&speech), &speech["model"]), (there, &json!("openrouter")));
    assert!(text(&speech, "news").contains("goes to Google"), "{speech}");
    let say = |app: &mut support::Client, loudness: f32| {
        let from = app.mark();
        let data = recording(loudness);
        app.send(json!({"type": "transcribe", "id": "t", "sid": sid, "mime": "audio/wav", "data": data}));
        app.wait_type(from, "transcribed")
    };
    assert_eq!(text(&say(&mut app, 0.5), "text"), "by another way");
    // Once is enough.
    let from = app.mark();
    app.send(json!({"type": "speech_set", "told": "openrouter"}));
    let speech = app.wait_type(from, "speech");
    assert_eq!((&speech["model"], &speech["news"]), (&json!("openrouter"), &Value::Null));

    // A key that does not work is not kept.
    let from = app.mark();
    app.send(json!({"type": "speech_set", "key": "bad"}));
    assert_eq!(text(&app.wait_type(from, "error"), "message"), "Google: API key not valid.");
    let from = app.mark();
    app.send(json!({"type": "speech_set", "key": " good-key ", "model": "gemini"}));
    let speech = app.wait(from, "the choice", |frame| frame["type"] == "speech" && frame["model"] == "gemini");
    assert!(speech["models"][0]["ownKey"] == true && !speech.to_string().contains("good-key"), "{speech}");

    assert_eq!(text(&say(&mut app, 0.5), "text"), "删除 the last function");
    let (way, body) = asked.lock().unwrap().last().cloned().unwrap();
    assert_eq!(
        (&*way, &body["model"], &body["store"]),
        ("/interactions", &json!("gemini-transcribe-1"), &json!(false))
    );
    let config = &body["generation_config"]["transcription_config"];
    assert_eq!(config["mode"], "verbatim");
    assert!(config["custom_vocabulary"].as_array().unwrap().contains(&json!("useLayoutEffect.ts")), "{config}");
    assert_eq!(body["input"][0]["mime_type"], "audio/wav");

    // Silence is not sent anywhere: a model would make something up.
    let before = asked.lock().unwrap().len();
    assert_eq!(text(&say(&mut app, 0.001), "problem"), "Nothing was heard. Is the microphone on?");
    assert_eq!(asked.lock().unwrap().len(), before);

    let from = app.mark();
    app.send(json!({"type": "speech_set", "model": "openrouter", "tidy": true, "words": "Zoë, Kubernetes"}));
    app.wait(from, "the choice", |frame| frame["type"] == "speech" && frame["model"] == "openrouter");
    assert_eq!(text(&say(&mut app, 0.5), "text"), "by another way");
    assert_eq!(asked.lock().unwrap().last().unwrap().1["model"], "google/gemini-3.5-transcribe");
    let terms = asked.lock().unwrap().last().unwrap().1["keyterms"].clone();
    assert_eq!((&terms[0], &terms[1]), (&json!("Zoë"), &json!("Kubernetes")), "those of the user first: {terms}");

    // One device can have another one, but no file that was not offered.
    let mut own = |model: &str| {
        let from = app.mark();
        app.send(json!({"type": "transcribe", "id": "o", "sid": sid, "mime": "audio/wav", "data": recording(0.5), "model": model}));
        app.wait_type(from, "transcribed")
    };
    assert_eq!(text(&own("gemini"), "text"), "删除 the last function");
    assert!(own("file:/etc/passwd")["problem"].is_string());
    assert_eq!(text(&say(&mut app, 0.5), "text"), "by another way", "the others keep theirs");

    // No file but those that were offered.
    let from = app.mark();
    app.send(json!({"type": "speech_set", "model": "file:/etc/passwd"}));
    let speech = app.wait_type(from, "speech");
    assert_eq!(speech["model"], "gemini");
    std::fs::remove_dir_all(home).ok();
}
