//! What goes to a phone by way of others, readable only with the key that the
//! phone gave the bridge.

use base64::prelude::{BASE64_STANDARD, Engine as _};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom as _, SystemRandom};

pub type Key = [u8; 32];

fn cipher(key: &Key) -> Option<LessSafeKey> {
    Some(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).ok()?))
}

pub fn new_key() -> Option<Key> {
    let mut key = [0; 32];
    SystemRandom::new().fill(&mut key).ok()?;
    Some(key)
}

/// With a random nonce in front. One key is good for billions of them.
pub fn seal_bytes(key: &Key, plain: &[u8]) -> Option<Vec<u8>> {
    let mut nonce = [0; NONCE_LEN];
    SystemRandom::new().fill(&mut nonce).ok()?;
    let mut body = plain.to_vec();
    cipher(key)?.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut body).ok()?;
    Some([&nonce[..], &body].concat())
}

/// Nothing, if it was sealed with another key or changed on the way.
pub fn open_bytes(key: &Key, sealed: &[u8]) -> Option<Vec<u8>> {
    let (nonce, body) = sealed.split_first_chunk::<NONCE_LEN>()?;
    let mut body = body.to_vec();
    let plain = cipher(key)?.open_in_place(Nonce::assume_unique_for_key(*nonce), Aad::empty(), &mut body).ok()?;
    Some(plain.to_vec())
}

pub fn seal(key: &Key, text: &str) -> Option<String> {
    Some(BASE64_STANDARD.encode(seal_bytes(key, text.as_bytes())?))
}

pub fn open(key: &Key, sealed: &str) -> Option<String> {
    String::from_utf8(open_bytes(key, &BASE64_STANDARD.decode(sealed).ok()?)?).ok()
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
