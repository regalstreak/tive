//! How a phone finds, proves itself to and talks with a bridge.

use std::io::{Error, Read as _, Result, Write as _};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;

/// Spoken over iroh: one stream, each message a header and its JSON. The header
/// is four bytes, the length of what follows, with [`PACKED`] if that is deflated.
pub const ALPN: &[u8] = b"tive/2";

const PACKED: u32 = 1 << 31;
/// Not worth the trouble below.
const SMALL: usize = 400;

/// Prompts carry pictures.
pub const LARGEST: usize = 100 << 20;

/// A message as it goes over the wire. Phones are often on slow networks, and
/// most messages shrink to a tenth.
pub fn pack(message: &[u8]) -> Result<Vec<u8>> {
    let mut wire = vec![0; 4];
    let mut header = PACKED;
    if message.len() < SMALL {
        wire.extend_from_slice(message);
        header = 0;
    } else {
        let mut encoder = DeflateEncoder::new(&mut wire, Compression::fast());
        encoder.write_all(message)?;
        encoder.finish()?;
    }
    let length = u32::try_from(wire.len() - 4).ok().filter(|length| length & PACKED == 0);
    let length = length.ok_or_else(|| Error::other("message too large"))?;
    wire[..4].copy_from_slice(&(length | header).to_be_bytes());
    Ok(wire)
}

/// How much follows a header.
pub fn length(header: u32) -> Result<usize> {
    let length = (header & !PACKED) as usize;
    if length > LARGEST { Err(Error::other("message too large")) } else { Ok(length) }
}

/// The message that followed a header.
pub fn unpack(header: u32, body: Vec<u8>) -> Result<Vec<u8>> {
    if header & PACKED == 0 {
        return Ok(body);
    }
    let mut message = Vec::new();
    // A few bytes can unfold to any size.
    DeflateDecoder::new(&body[..]).take(LARGEST as u64 + 1).read_to_end(&mut message)?;
    if message.len() > LARGEST { Err(Error::other("message too large")) } else { Ok(message) }
}

/// What a pairing code says: which bridge, and a secret that works once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// The bridge's public key, which is also where it is found.
    pub bridge: String,
    pub code: String,
    /// What to call it.
    pub name: String,
    /// A server it can be met at, so that nothing has to be looked up. Looking
    /// up fails for a while after a bridge was first made reachable.
    pub relay: Option<String>,
}

impl Link {
    pub fn parse(link: &str) -> Option<Self> {
        let query = link.trim().strip_prefix("tive://pair?")?;
        let field = |name: &str| {
            let pair = query.split('&').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='));
            pair.and_then(unescape).filter(|value| !value.is_empty())
        };
        let name = field("name").unwrap_or("Computer".into());
        Some(Self { bridge: field("bridge")?, code: field("code")?, name, relay: field("relay") })
    }
}

impl std::fmt::Display for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "tive://pair?bridge={}&code={}&name={}", self.bridge, self.code, escape(&self.name))?;
        self.relay.as_ref().map_or(Ok(()), |relay| write!(f, "&relay={}", escape(relay)))
    }
}

fn escape(text: &str) -> String {
    let plain = |byte: &u8| byte.is_ascii_alphanumeric() || b"-._~".contains(byte);
    text.bytes().map(|b| if plain(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

fn unescape(text: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'%' => {
                let digits = [rest.next()?, rest.next()?];
                u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?
            }
            b'+' => b' ',
            byte => byte,
        });
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_come_back_as_they_were_and_smaller() {
        for message in [b"{}".to_vec(), br#"{"id":"model","name":"Model"},"#.repeat(500)] {
            let wire = pack(&message).unwrap();
            let header = u32::from_be_bytes(wire[..4].try_into().unwrap());
            assert_eq!(length(header).unwrap(), wire.len() - 4);
            assert!(wire.len() < 1000);
            assert_eq!(unpack(header, wire[4..].to_vec()).unwrap(), message);
        }
        assert!(length(LARGEST as u32 + 1).is_err());
        let bomb = pack(&vec![0; LARGEST + 1]).unwrap();
        assert!(unpack(PACKED, bomb[4..].to_vec()).is_err());
    }

    #[test]
    fn links_come_back_as_they_were() {
        let link = Link { bridge: "abc".into(), code: "x9".into(), name: "Neil’s Mac & co".into(), relay: None };
        assert_eq!(Link::parse(&link.to_string()), Some(link.clone()));
        let link = Link { relay: Some("https://relay.example./?a=b".into()), ..link };
        assert_eq!(Link::parse(&link.to_string()), Some(link));
        assert_eq!(Link::parse("https://example.com"), None);
        assert_eq!(Link::parse("tive://pair?bridge=a&code="), None);
        assert_eq!(Link::parse("tive://pair?bridge=a&code=%"), None);
    }
}
