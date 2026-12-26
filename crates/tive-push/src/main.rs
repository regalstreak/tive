//! Wakes phones through Google, which only the owner of the app may do. So this
//! runs once, for everybody, and holds the key; bridges ask it.
//!
//! It keeps nothing and knows nothing: what it passes on is sealed for the phone,
//! and the address of a phone, which only its bridges have, is all it takes.
//!
//! `POST /send {"token", "sealed"}` answers 204, 410 if the phone is gone for
//! good, 429 if it had too many, or 502. It speaks plain HTTP to a proxy.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context as _, anyhow};
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD, Engine as _};
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

/// Google takes 4 KB of data.
const LARGEST: usize = 6 * 1024;
const PATIENCE: Duration = Duration::from_secs(15);
/// One phone gets at most this many in that time.
const MOST: u32 = 60;
const WINDOW: Duration = Duration::from_secs(10 * 60);
const AT_ONCE: usize = 256;
/// Google's are about 160 letters long.
const LONGEST_TOKEN: usize = 512;
/// Phones counted at a time, and messages a minute for all of them together.
/// Someone who makes up phones runs into these, not into the memory or Google.
const MOST_PHONES: usize = 500_000;
const MOST_A_MINUTE: u32 = 30_000;

#[derive(Deserialize)]
struct Account {
    project_id: String,
    client_email: String,
    private_key: String,
    token_uri: String,
}

struct Push {
    account: Account,
    key: RsaKeyPair,
    /// Where messages go; another in tests.
    google: String,
    http: reqwest::Client,
    access: tokio::sync::Mutex<Option<(String, Instant)>>,
    sent: Mutex<Sent>,
}

#[derive(Default)]
struct Sent {
    /// By a hash of the phone's address.
    phones: HashMap<u64, (Instant, u32)>,
    minute: Option<Instant>,
    in_minute: u32,
    /// Its seed is random, so nobody can make two addresses meet.
    hasher: std::hash::RandomState,
}

#[derive(Deserialize)]
struct Request {
    token: String,
    sealed: String,
}

impl Push {
    fn new(account: &[u8], google: String) -> anyhow::Result<Self> {
        let account: Account = serde_json::from_slice(account).context("not a service account")?;
        let pem: String = account.private_key.lines().filter(|line| !line.starts_with("-----")).collect();
        let key = RsaKeyPair::from_pkcs8(&BASE64_STANDARD.decode(pem)?).map_err(|error| anyhow!("{error}"))?;
        #[allow(deprecated)] // The rest of Tive uses the same one.
        rustls::crypto::ring::default_provider().install_default().ok();
        let http = reqwest::Client::builder().timeout(PATIENCE).build()?;
        Ok(Self { account, key, google, http, access: Default::default(), sent: Default::default() })
    }

    /// What Google lets in for an hour, in exchange for something signed.
    async fn access(&self) -> anyhow::Result<String> {
        let mut access = self.access.lock().await;
        if let Some((token, until)) = &*access
            && *until > Instant::now()
        {
            return Ok(token.clone());
        }
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_secs();
        let claim = json!({
            "iss": self.account.client_email, "aud": self.account.token_uri, "iat": now, "exp": now + 3600,
            "scope": "https://www.googleapis.com/auth/firebase.messaging",
        });
        let encode = |value: Value| BASE64_URL_SAFE_NO_PAD.encode(value.to_string());
        let signed = format!("{}.{}", encode(json!({"alg": "RS256", "typ": "JWT"})), encode(claim));
        let mut signature = vec![0; self.key.public().modulus_len()];
        let random = ring::rand::SystemRandom::new();
        self.key
            .sign(&RSA_PKCS1_SHA256, &random, signed.as_bytes(), &mut signature)
            .map_err(|_| anyhow!("could not sign"))?;
        let assertion = format!("{signed}.{}", BASE64_URL_SAFE_NO_PAD.encode(signature));
        let asked = json!({"grant_type": "urn:ietf:params:oauth:grant-type:jwt-bearer", "assertion": assertion});
        let answer = self.http.post(&self.account.token_uri).json(&asked).send().await?.error_for_status()?;
        let answer: Value = answer.json().await?;
        let token = answer["access_token"].as_str().context("no access token")?.to_owned();
        let lasts = answer["expires_in"].as_u64().unwrap_or(3600).saturating_sub(300);
        *access = Some((token.clone(), Instant::now() + Duration::from_secs(lasts)));
        Ok(token)
    }

    fn has_had_enough(&self, token: &str) -> bool {
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        if sent.minute.is_none_or(|since| since.elapsed() > Duration::from_secs(60)) {
            (sent.minute, sent.in_minute) = (Some(Instant::now()), 0);
            sent.phones.retain(|_, (since, _)| since.elapsed() < WINDOW);
        }
        let phone = std::hash::BuildHasher::hash_one(&sent.hasher, token);
        if sent.in_minute >= MOST_A_MINUTE || (sent.phones.len() >= MOST_PHONES && !sent.phones.contains_key(&phone)) {
            return true;
        }
        let now = Instant::now();
        let (since, count) = sent.phones.entry(phone).or_insert((now, 0));
        if since.elapsed() > WINDOW {
            (*since, *count) = (now, 0);
        }
        *count += 1;
        if *count > MOST {
            return true;
        }
        sent.in_minute += 1;
        false
    }

    /// Returns the status to answer with.
    async fn send(&self, request: Request) -> anyhow::Result<u16> {
        if self.has_had_enough(&request.token) {
            return Ok(429);
        }
        let message = json!({"message": {
            "token": request.token,
            "data": {"sealed": request.sealed},
            "android": {"priority": "HIGH", "ttl": "14400s"},
        }});
        let address = format!("{}/v1/projects/{}/messages:send", self.google, self.account.project_id);
        let access = self.access().await?;
        let answer = self.http.post(address).bearer_auth(access).json(&message).send().await?;
        let status = answer.status().as_u16();
        if status == 200 {
            return Ok(204);
        }
        if status == 401 {
            *self.access.lock().await = None;
        }
        let why: Value = answer.json().await.unwrap_or_default();
        let details = why["error"]["details"].as_array().into_iter().flatten();
        let codes: Vec<_> = details.filter_map(|detail| detail["errorCode"].as_str()).collect();
        if codes.iter().any(|code| matches!(*code, "UNREGISTERED" | "SENDER_ID_MISMATCH")) {
            return Ok(410);
        }
        Err(anyhow!("Google says {status} {codes:?}"))
    }

    async fn answer(&self, head: &str, body: &[u8]) -> u16 {
        match head.split(' ').take(2).collect::<Vec<_>>()[..] {
            ["GET", "/health"] => 204,
            ["POST", "/send"] => match serde_json::from_slice::<Request>(body) {
                Ok(request) if (1..=LONGEST_TOKEN).contains(&request.token.len()) => {
                    self.send(request).await.unwrap_or_else(|error| {
                        eprintln!("not sent: {error:#}");
                        502
                    })
                }
                _ => 400,
            },
            _ => 404,
        }
    }
}

/// Reads one request: its head, and the body of the length that names.
async fn read(stream: &mut TcpStream) -> anyhow::Result<(String, Vec<u8>)> {
    let mut read = Vec::new();
    loop {
        if let Some(end) = read.windows(4).position(|four| four == b"\r\n\r\n") {
            let head = String::from_utf8(read[..end].to_vec())?;
            let length = head.lines().filter_map(|line| line.split_once(':'));
            let mut length =
                length.filter(|(name, _)| name.eq_ignore_ascii_case("content-length")).map(|(_, n)| n.trim());
            let length: usize = length.next_back().map_or(Ok(0), str::parse)?;
            anyhow::ensure!(length <= LARGEST, "too large");
            let mut body = read.split_off(end + 4);
            while body.len() < length {
                anyhow::ensure!(stream.read_buf(&mut body).await? > 0, "cut off");
            }
            body.truncate(length);
            return Ok((head, body));
        }
        anyhow::ensure!(read.len() <= LARGEST, "too large");
        anyhow::ensure!(stream.read_buf(&mut read).await? > 0, "cut off");
    }
}

async fn serve(listener: TcpListener, push: Arc<Push>) {
    let places = Arc::new(tokio::sync::Semaphore::new(AT_ONCE));
    loop {
        let place = places.clone().acquire_owned().await;
        let Ok((mut stream, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let push = push.clone();
        tokio::spawn(async move {
            let _place = place;
            let status = match tokio::time::timeout(PATIENCE, read(&mut stream)).await {
                Ok(Ok((head, body))) => push.answer(&head, &body).await,
                _ => 400,
            };
            let answer = format!("HTTP/1.1 {status} Tive\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            // A 204 has no length.
            let answer = if status == 204 { answer.replace("Content-Length: 0\r\n", "") } else { answer };
            stream.write_all(answer.as_bytes()).await.ok();
            stream.shutdown().await.ok();
        });
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let path = std::env::var("TIVE_PUSH_ACCOUNT").context("TIVE_PUSH_ACCOUNT names the key of the service account")?;
    let port: u16 = std::env::var("PORT").map_or(Ok(9010), |port| port.parse())?;
    let push = Push::new(&std::fs::read(path)?, "https://fcm.googleapis.com".into())?;
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    eprintln!("listening on {port}, for {}", push.account.project_id);
    serve(listener, Arc::new(push)).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands in for Google: gives access, and knows one phone.
    async fn google(listener: TcpListener, seen: Arc<Mutex<Vec<(String, Value)>>>) {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (head, body) = read(&mut stream).await.unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            let (status, answer) = if head.starts_with("POST /token") {
                (200, json!({"access_token": "let-me-in", "expires_in": 3600}))
            } else if body["message"]["token"] == "phone" {
                (200, json!({"name": "1"}))
            } else {
                (404, json!({"error": {"details": [{"errorCode": "UNREGISTERED"}]}}))
            };
            seen.lock().unwrap().push((head, body));
            let answer = answer.to_string();
            let length = answer.len();
            let answer = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{answer}"
            );
            stream.write_all(answer.as_bytes()).await.unwrap();
        }
    }

    #[tokio::test]
    async fn passes_on_what_is_sealed_and_says_who_is_gone() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        tokio::spawn(google(listener, seen.clone()));
        let made = std::process::Command::new("openssl")
            .args(["genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048"])
            .output()
            .expect("openssl is there");
        let account = json!({
            "project_id": "tive", "client_email": "a@b", "token_uri": format!("{address}/token"),
            "private_key": String::from_utf8(made.stdout).unwrap(),
        });
        let push = Push::new(account.to_string().as_bytes(), address).unwrap();
        let request = |token: &str| json!({"token": token, "sealed": "xyz"}).to_string();

        assert_eq!(push.answer("GET /health HTTP/1.1", b"").await, 204);
        assert_eq!(push.answer("GET /send HTTP/1.1", b"").await, 404);
        assert_eq!(push.answer("POST /send HTTP/1.1", b"nonsense").await, 400);
        assert_eq!(push.answer("POST /send HTTP/1.1", request("phone").as_bytes()).await, 204);
        assert_eq!(push.answer("POST /send HTTP/1.1", request("lost").as_bytes()).await, 410);
        {
            let seen = seen.lock().unwrap();
            // Access is asked for once.
            assert_eq!(seen.len(), 3);
            assert!(seen[1].0.starts_with("POST /v1/projects/tive/messages:send"));
            assert!(seen[1].0.contains("Bearer let-me-in"));
            assert_eq!(seen[1].1["message"]["data"]["sealed"], "xyz");
        }
        for _ in 1..MOST {
            assert_eq!(push.answer("POST /send HTTP/1.1", request("phone").as_bytes()).await, 204);
        }
        assert_eq!(push.answer("POST /send HTTP/1.1", request("phone").as_bytes()).await, 429);
        assert_eq!(push.answer("POST /send HTTP/1.1", request(&"x".repeat(600)).as_bytes()).await, 400);
        // Made-up phones use up what there is for a minute, and nothing more.
        let let_through = (0..5000).filter(|n| !push.has_had_enough(&format!("made-up-{n}"))).count();
        assert!(let_through <= MOST_A_MINUTE as usize);
        assert!(push.sent.lock().unwrap().phones.len() <= MOST_A_MINUTE as usize + 2);
    }
}
