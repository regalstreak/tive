//! Keys and passwords of the user that an agent may have used, and never sees.
//!
//! The agent has no way to the value: it names the secret and the request, and the
//! bridge makes the request. So a secret is bound to one host, goes there in one
//! header and by HTTPS alone, and what comes back is searched for it. It is not given
//! to programs, as whatever an agent starts can tell it what it was started with.
//!
//! The value is only in the memory of the bridge. `Hidden` has neither `Debug` nor
//! `Serialize`, so it cannot get into a log, a frame or a file by accident.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::prelude::{BASE64_STANDARD_NO_PAD, BASE64_URL_SAFE_NO_PAD};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{Value, json};
use zeroize::{Zeroize as _, Zeroizing};

type Outcome<T> = Result<T, String>;

const PATIENCE: Duration = Duration::from_secs(60);
/// More of an answer is no use to an agent.
const MOST: usize = 1024 * 1024;
/// But a picture or a piece of music goes into a file.
const MOST_FOR_FILES: usize = 24 * 1024 * 1024;
/// What is shorter shows up in any text by chance, so it could not be hidden in one.
const SHORTEST: usize = 8;
const LONGEST: usize = 8 * 1024;

/// A value nobody can print. It is wiped once the last one is gone.
#[derive(Clone)]
pub struct Hidden(Arc<Zeroizing<String>>);

impl Hidden {
    /// Takes the value out of the frame it came in.
    pub fn take(from: &mut Value) -> Outcome<Self> {
        let Value::String(mut given) = from.take() else { return Err("nothing was typed".into()) };
        let value = Zeroizing::new(given.trim().to_owned());
        given.zeroize();
        if value.len() < SHORTEST {
            return Err(format!("it is too short to be kept out of what an agent reads; {SHORTEST} letters at least"));
        }
        if value.len() > LONGEST || !value.bytes().all(|byte| (0x20..0x7f).contains(&byte)) {
            return Err("it has to be one line of plain letters, digits and signs".into());
        }
        Ok(Self(Arc::new(value)))
    }
}

/// Where in a request it goes.
#[derive(Clone, Debug, PartialEq)]
pub enum How {
    Bearer,
    /// The password of this user.
    Basic(String),
    Header(HeaderName),
}

/// These would make another request of it than the one that was allowed, or let a
/// server answer in pieces or in a form in which the value would not be found.
const NOT_BY_AGENTS: [&str; 21] = [
    "authorization",
    "proxy-authorization",
    "cookie",
    "host",
    "range",
    "if-range",
    "accept-encoding",
    "te",
    "connection",
    "content-length",
    "transfer-encoding",
    "upgrade",
    "expect",
    "trailer",
    "keep-alive",
    "forwarded",
    "x-forwarded-host",
    "x-http-method",
    "x-http-method-override",
    "x-method-override",
    "x-original-url",
];

impl How {
    /// `bearer`, `basic:USER` or `header:NAME`.
    pub fn parse(said: &str) -> Outcome<Self> {
        let wrong = || "say how it is sent: bearer, basic:USER or header:NAME".to_owned();
        match said.split_once(':').unwrap_or((said, "")) {
            ("" | "bearer", "") => Ok(How::Bearer),
            ("basic", user) if !user.chars().any(char::is_control) => Ok(How::Basic(user.to_owned())),
            ("header", name) => {
                let name = HeaderName::try_from(name).map_err(|_| wrong())?;
                let is_other = name != "authorization" && NOT_BY_AGENTS.contains(&name.as_str());
                if is_other {
                    Err(format!("a secret cannot go in the header “{name}”"))
                } else {
                    Ok(How::Header(name))
                }
            }
            _ => Err(wrong()),
        }
    }

    pub fn says(&self) -> String {
        match self {
            How::Bearer => "bearer".into(),
            How::Basic(user) => format!("basic:{user}"),
            How::Header(name) => format!("header:{name}"),
        }
    }

    fn name(&self) -> HeaderName {
        match self {
            How::Header(name) => name.clone(),
            _ => reqwest::header::AUTHORIZATION,
        }
    }

    fn header(&self, value: &Hidden) -> Outcome<HeaderValue> {
        let line = Zeroizing::new(match self {
            How::Bearer => format!("Bearer {}", value.0.as_str()),
            How::Basic(user) => {
                let pair = Zeroizing::new(format!("{user}:{}", value.0.as_str()));
                format!("Basic {}", base64::prelude::BASE64_STANDARD.encode(pair.as_bytes()))
            }
            How::Header(_) => value.0.to_string(),
        });
        let mut header = HeaderValue::from_str(&line).map_err(|_| "it cannot be sent in a header")?;
        header.set_sensitive(true);
        Ok(header)
    }
}

/// Tests have a server of their own, without a certificate. Never in a build for people.
fn is_plain_for_tests() -> bool {
    cfg!(debug_assertions) && std::env::var_os("TIVE_SECRETS_PLAIN").is_some()
}

/// The one host a secret goes to, as in `api.example.com`. Not this computer or an
/// address: a server that an agent started there would be told the value.
pub fn host(said: &str) -> Outcome<String> {
    let name = said.trim().to_lowercase();
    if is_plain_for_tests() && name.starts_with("127.0.0.1:") {
        return Ok(name);
    }
    let labels: Vec<_> = name.split('.').collect();
    let is_label = |label: &&str| {
        !label.is_empty()
            && !label.starts_with('-')
            && label.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    let last = labels.last().copied().unwrap_or_default();
    let is_here = ["localhost", "local", "internal", "lan", "test", "invalid"].contains(&last);
    let is_name =
        labels.len() > 1 && labels.iter().all(|label| is_label(&label)) && last.starts_with(char::is_alphabetic);
    match is_name && !is_here && name.len() < 254 {
        true => Ok(name),
        false => Err(format!("“{}” is not the name of a server, as api.example.com is", said.trim())),
    }
}

/// How it is called: by an agent, by the user, and in place of the value.
pub fn name(said: &str) -> Outcome<String> {
    let is_fine =
        !said.is_empty() && said.len() <= 64 && said.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    if is_fine { Ok(said.to_owned()) } else { Err("a name is made of letters, digits, -, _ and .".into()) }
}

/// A request that an agent wants to have made.
pub struct Ask {
    method: reqwest::Method,
    url: reqwest::Url,
    headers: HeaderMap,
    body: String,
    most: usize,
}

impl Ask {
    /// Only what is allowed for a secret of this host that is sent this way.
    pub fn read(command: &Value, host: &str, how: &How) -> Outcome<Self> {
        let method = command["method"].as_str().unwrap_or("GET").to_uppercase();
        let method = match &*method {
            "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" => {
                reqwest::Method::from_bytes(method.as_bytes()).map_err(|error| error.to_string())?
            }
            _ => return Err("the method is GET, HEAD, POST, PUT, PATCH or DELETE".into()),
        };
        let said = command["url"].as_str().unwrap_or_default();
        let url =
            reqwest::Url::parse(said).map_err(|_| "say the whole address, as in https://api.shop.example/v1/me")?;
        let at = match (url.host_str(), url.port()) {
            (Some(name), Some(port)) => format!("{name}:{port}"),
            (name, _) => name.unwrap_or_default().to_owned(),
        };
        let is_safe = url.scheme() == "https" || is_plain_for_tests();
        if at != host || !is_safe || !url.username().is_empty() || url.password().is_some() {
            return Err(format!("this secret is not allowed to go anywhere but to https://{host}/"));
        }
        let mut headers = HeaderMap::new();
        for (name, value) in command["headers"].as_object().into_iter().flatten() {
            let wrong = || format!("the header “{name}” is not one");
            let name = HeaderName::try_from(name.as_str()).map_err(|_| wrong())?;
            if NOT_BY_AGENTS.contains(&name.as_str()) || name == how.name() {
                return Err(format!("the header “{name}” is not allowed with a secret"));
            }
            headers.insert(name, value.as_str().and_then(|v| HeaderValue::from_str(v).ok()).ok_or_else(wrong)?);
        }
        let body = command["body"].as_str().unwrap_or_default().to_owned();
        if !body.is_empty() && matches!(method.as_str(), "GET" | "HEAD") {
            return Err("a request with a body has another method, such as POST".into());
        }
        let most = if command["file"] == true { MOST_FOR_FILES } else { MOST };
        Ok(Self { method, url, headers, body, most })
    }

    /// Whether it may change something there.
    pub fn changes(&self) -> bool {
        !matches!(self.method.as_str(), "GET" | "HEAD")
    }

    /// For the user, who decides about it.
    pub fn says(&self) -> String {
        const SHOWN: usize = 600;
        let mut said = format!("{} {}", self.method, self.url);
        for (name, value) in &self.headers {
            said += &format!("\n{name}: {}", value.to_str().unwrap_or("…"));
        }
        if !self.body.is_empty() {
            let more = self.body.chars().count().saturating_sub(SHOWN);
            said += &format!("\n\n{}", self.body.chars().take(SHOWN).collect::<String>());
            // The user should know that there is more to it.
            if more > 0 {
                said += &format!("…\n({more} more letters are not shown)");
            }
        }
        said
    }

    /// Makes it. What comes back has the name of the secret wherever its value was.
    pub async fn make(self, name: &str, how: &How, value: &Hidden) -> Outcome<Value> {
        let forms = forms(&value.0);
        let mut headers = self.headers;
        headers.insert(how.name(), how.header(value)?);
        // Packed, the value would not be found in it.
        headers.insert(reqwest::header::ACCEPT_ENCODING, HeaderValue::from_static("identity"));
        // An error of a request has its address, which can be private.
        let plain = |error: reqwest::Error| match error.is_timeout() {
            true => "it took too long".to_owned(),
            false => format!("it did not work: {}", error.without_url()),
        };
        let asked = http()?.request(self.method, self.url).headers(headers).body(self.body);
        let mut answer = asked.send().await.map_err(plain)?;
        let packed = answer.headers().get(reqwest::header::CONTENT_ENCODING);
        if packed.is_some_and(|how| how != "identity") {
            return Err("the server packs what it says, so it could not be searched for the secret".into());
        }
        let status = answer.status().as_u16();
        let shown = |(name, value): (&HeaderName, &HeaderValue)| {
            let is_told = matches!(name.as_str(), "content-type" | "location" | "link" | "retry-after" | "etag")
                || name.as_str().contains("ratelimit");
            is_told.then(|| (name.to_string(), value.as_bytes().to_vec()))
        };
        let told: Vec<_> = answer.headers().iter().filter_map(shown).collect();
        let told: serde_json::Map<_, _> = told
            .into_iter()
            .map(|(header, value)| (header, String::from_utf8_lossy(&cover(&value, &forms, name)).into()))
            .collect();
        let mut body = Vec::new();
        let most = self.most;
        let mut is_cut = false;
        while let Some(piece) = answer.chunk().await.map_err(plain)? {
            body.extend_from_slice(&piece);
            if body.len() > most {
                is_cut = true;
                break;
            }
        }
        let mut body = cover(&body, &forms, name);
        if is_cut {
            // The beginning of a value may stand at the end.
            let longest = forms.iter().map(|form| form.len()).max().unwrap_or(0);
            body.truncate(body.len().saturating_sub(longest));
        }
        let mut said = json!({"status": status, "headers": told, "cut": is_cut});
        match String::from_utf8(body) {
            Ok(text) => said["body"] = text.into(),
            Err(raw) => said["base64"] = base64::prelude::BASE64_STANDARD.encode(raw.into_bytes()).into(),
        }
        Ok(said)
    }
}

/// Follows nothing, as the next address may be anyone's, and goes through nothing.
fn http() -> Outcome<&'static reqwest::Client> {
    static HTTP: std::sync::OnceLock<Option<reqwest::Client>> = std::sync::OnceLock::new();
    let http = HTTP.get_or_init(|| {
        #[allow(deprecated)] // iroh uses the same one.
        rustls::crypto::ring::default_provider().install_default().ok();
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy();
        http.https_only(!is_plain_for_tests()).timeout(PATIENCE).user_agent("Tive").build().ok()
    });
    http.as_ref().ok_or_else(|| "no HTTP here".into())
}

type Forms = Vec<Zeroizing<Vec<u8>>>;

/// How a value can look in an answer: as it is, and in what servers commonly make of it.
fn forms(value: &str) -> Forms {
    let hex: String = value.bytes().map(|byte| format!("{byte:02x}")).collect();
    let escaped = utf8_percent_encode(value, NON_ALPHANUMERIC).to_string();
    let quoted = json!(value).to_string();
    let html = value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let mut all: Vec<Vec<u8>> = vec![
        value.into(),
        quoted[1..quoted.len() - 1].into(),
        quoted[1..quoted.len() - 1].replace('/', "\\/").into(),
        html.replace('\'', "&#39;").into(),
        html.replace('\'', "&#x27;").into(),
        escaped.to_lowercase().into(),
        // As in addresses, where these stay as they are.
        ["%2D", "%2E", "%5F", "%7E"]
            .iter()
            .zip(["-", ".", "_", "~"])
            .fold(escaped.clone(), |s, (a, b)| s.replace(a, b))
            .into(),
        escaped.into(),
        hex.to_uppercase().into(),
        hex.into(),
        value.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        value.encode_utf16().flat_map(u16::to_be_bytes).collect(),
    ];
    // Within something longer it begins at one of three places of a group. The letters
    // at its ends also depend on what is beside it, and tell next to nothing.
    for shift in 0..3 {
        let bytes = Zeroizing::new([&vec![0; shift][..], value.as_bytes()].concat());
        for text in [BASE64_STANDARD_NO_PAD.encode(&*bytes), BASE64_URL_SAFE_NO_PAD.encode(&*bytes)] {
            all.push(text.as_bytes()[(shift * 8).div_ceil(6)..bytes.len() * 8 / 6].to_vec());
        }
    }
    all.sort_by_key(|form| std::cmp::Reverse(form.len()));
    all.dedup();
    all.into_iter().map(Zeroizing::new).collect()
}

/// The same with the name of the secret in place of its value.
fn cover(text: &[u8], forms: &Forms, name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        match forms.iter().find(|form| text[at..].starts_with(form)) {
            Some(form) => {
                out.extend_from_slice(format!("‹{name}›").as_bytes());
                at += form.len();
            }
            None => {
                out.push(text[at]);
                at += 1;
            }
        }
    }
    out
}

/// Nobody but the system looks into the memory of the bridge, and it is not written
/// to a file if the bridge crashes. Agents run as the same user, who could otherwise.
pub fn close_memory() {
    // SAFETY: both only change what others may do with this process.
    #[cfg(target_os = "linux")]
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
    }
    #[cfg(all(target_os = "macos", not(debug_assertions)))]
    unsafe {
        libc::ptrace(libc::PT_DENY_ATTACH, 0, std::ptr::null_mut(), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALUE: &str = "sk/live+A1&b2\"C3=d4";

    fn hidden(value: &str) -> Hidden {
        Hidden::take(&mut json!(value)).unwrap_or_else(|why| panic!("{why}"))
    }

    #[test]
    fn it_is_taken_out_of_the_frame_it_came_in() {
        let mut frame = json!({"value": "  0123456789\n"});
        let taken = Hidden::take(&mut frame["value"]).ok().unwrap();
        assert_eq!((&**taken.0 as &str, &frame["value"]), ("0123456789", &Value::Null));
        for wrong in [json!("short"), json!(null), json!("two\nlines of it"), json!("schlüssel-schlüssel")] {
            assert!(Hidden::take(&mut wrong.clone()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn it_goes_to_one_host_alone() {
        assert_eq!(host(" API.Example.com ").unwrap(), "api.example.com");
        for wrong in [
            "localhost",
            "127.0.0.1",
            "10.0.0.1",
            "a.local",
            "example.com:8080",
            "https://example.com",
            "example.com/a",
            "a@b.com",
            "",
            "com",
            "a..com",
            "::1",
            "exämple.com",
        ] {
            assert!(host(wrong).is_err(), "{wrong}");
        }
        let read = |url: &str| Ask::read(&json!({"url": url}), "api.example.com", &How::Bearer);
        assert!(read("https://api.example.com/v1?a=b").is_ok());
        for wrong in [
            "http://api.example.com/",
            "https://example.com/",
            "https://api.example.com.evil.net/",
            "/v1",
            "https://api.example.com:8443/",
            "https://api.example.com@evil.net/",
            "https://me:x@api.example.com/",
            "file:///etc/passwd",
        ] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn an_agent_does_not_say_how_it_is_answered() {
        let read = |more: Value| {
            let mut ask = json!({"url": "https://a.com/"});
            ask.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            Ask::read(&ask, "a.com", &How::parse("header:X-Api-Key").unwrap())
        };
        assert!(read(json!({"headers": {"Accept": "text/plain"}})).is_ok());
        for name in ["Range", "Accept-Encoding", "Authorization", "x-api-key", "X-HTTP-Method-Override", "Host", "a b"]
        {
            assert!(read(json!({"headers": {name: "x"}})).is_err(), "{name}");
        }
        assert!(read(json!({"method": "TRACE"})).is_err() && read(json!({"body": "x"})).is_err());
        assert!(!read(json!({"method": "head"})).unwrap().changes());
        let post = read(json!({"method": "post", "body": "y".repeat(700)})).unwrap();
        assert!(post.changes() && post.says().contains("100 more letters are not shown"), "{}", post.says());
    }

    #[test]
    fn it_is_found_in_whatever_a_server_makes_of_it() {
        let forms = forms(VALUE);
        let standard = |text: String| base64::prelude::BASE64_STANDARD.encode(text);
        let seen = [
            VALUE.to_owned(),
            json!({"key": VALUE}).to_string(),
            VALUE.replace('&', "&amp;").replace('"', "&quot;"),
            utf8_percent_encode(VALUE, NON_ALPHANUMERIC).to_string(),
            VALUE.bytes().map(|byte| format!("{byte:02x}")).collect(),
        ];
        for text in seen {
            let shown = cover(format!("a {text} b").as_bytes(), &forms, "KEY");
            assert!(String::from_utf8(shown).unwrap().contains("‹KEY›"), "{text}");
        }
        // Whatever stands before it, as the user does with a password.
        for before in ["", "a", "ab", "abc"] {
            let shown = cover(standard(format!("{before}{VALUE} after")).as_bytes(), &forms, "KEY");
            assert!(String::from_utf8(shown).unwrap().contains("‹KEY›"), "“{before}”");
        }
        assert_eq!(cover("nothing é here".as_bytes(), &forms, "KEY"), "nothing é here".as_bytes());
    }

    #[test]
    fn a_header_says_that_it_is_not_to_be_shown() {
        let value = hidden("0123456789");
        for how in ["bearer", "basic:me", "header:x-key"] {
            let header = How::parse(how).unwrap().header(&value).unwrap();
            assert!(header.is_sensitive() && !format!("{header:?}").contains("0123"), "{how}");
        }
        assert_eq!(How::parse("basic:me").unwrap().says(), "basic:me");
        for wrong in ["query:key", "header:", "header:cookie", "bearer:x", "header:a b"] {
            assert!(How::parse(wrong).is_err(), "{wrong}");
        }
    }
}
