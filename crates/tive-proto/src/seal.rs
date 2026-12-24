//! What goes to a phone by way of others, readable only with the key that the
//! phone gave the bridge.

use base64::prelude::{BASE64_STANDARD, Engine as _};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom as _, SystemRandom};

pub type Key = [u8; 32];

fn cipher(key: &Key) -> Option<LessSafeKey> {
    Some(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).ok()?))
}

/// A few notifications a day are far from where random nonces could repeat.
pub fn seal(key: &Key, text: &str) -> Option<String> {
    let mut nonce = [0; NONCE_LEN];
    SystemRandom::new().fill(&mut nonce).ok()?;
    let mut body = text.as_bytes().to_vec();
    cipher(key)?.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut body).ok()?;
    Some(BASE64_STANDARD.encode([&nonce[..], &body].concat()))
}

/// Nothing, if it was sealed with another key or changed on the way.
pub fn open(key: &Key, sealed: &str) -> Option<String> {
    let sealed = BASE64_STANDARD.decode(sealed).ok()?;
    let (nonce, body) = sealed.split_first_chunk::<NONCE_LEN>()?;
    let mut body = body.to_vec();
    let text = cipher(key)?.open_in_place(Nonce::assume_unique_for_key(*nonce), Aad::empty(), &mut body).ok()?;
    String::from_utf8(text.to_vec()).ok()
}

pub fn write_key(key: &Key) -> String {
    BASE64_STANDARD.encode(key)
}

pub fn read_key(text: &str) -> Option<Key> {
    BASE64_STANDARD.decode(text).ok()?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_key_opens_it() {
        let sealed = seal(&[1; 32], "héllo").unwrap();
        assert_eq!(open(&[1; 32], &sealed).as_deref(), Some("héllo"));
        assert_eq!(open(&[2; 32], &sealed), None);
        let mut changed = BASE64_STANDARD.decode(&sealed).unwrap();
        changed[14] ^= 1;
        assert_eq!(open(&[1; 32], &BASE64_STANDARD.encode(changed)), None);
        assert_eq!(open(&[1; 32], "x"), None);
        assert_ne!(seal(&[1; 32], "héllo").unwrap(), sealed);
        assert_eq!(read_key(&write_key(&[7; 32])), Some([7; 32]));
    }
}
