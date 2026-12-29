//! Makes the list of versions that apps look at, and the keys that sign it.
//!
//! ```text
//! versions key FILE                     a new key, which only whoever publishes has; prints its name
//! versions sign KEYS VERSION NEWS KIND=FILE...     prints the list; KEYS are files with a comma between them
//! ```
//!
//! A build knows the names of keys (`TIVE_UPDATE_KEYS`). To replace a key: build a
//! version that knows both, publish it signed by the old one, and sign by the new
//! one from then on.

use sha2::Digest as _;
use tive_core::update::{File, Latest, sign};

fn key(path: &str) -> [u8; 32] {
    std::fs::read(path).ok().and_then(|bytes| bytes.try_into().ok()).unwrap_or_else(|| panic!("{path} is no key"))
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["key", path] => {
            assert!(!std::path::Path::new(path).exists(), "{path} is there already");
            let key = tive_core::remote::new_key();
            tive_core::service::write_private(path.as_ref(), &key).expect("the key can be written");
            println!("{}", tive_core::remote::public(&key));
        }
        ["sign", keys, version, news, ref files @ ..] if !files.is_empty() => {
            let files = files.iter().map(|given| {
                let (kind, path) = given.split_once('=').expect("KIND=FILE");
                let sum = sha2::Sha256::digest(std::fs::read(path).unwrap_or_else(|_| panic!("no file {path}")));
                let sha256 = sum.iter().map(|byte| format!("{byte:02x}")).collect();
                let file = path.rsplit('/').next().unwrap_or(path).to_owned();
                (kind.to_owned(), File { file, sha256 })
            });
            let latest = Latest { version: version.into(), news: news.into(), files: files.collect() };
            println!("{}", sign(&latest, &keys.split(',').map(key).collect::<Vec<_>>()));
        }
        _ => {
            eprintln!("versions key FILE | versions sign KEYS VERSION NEWS KIND=FILE...");
            std::process::exit(2);
        }
    }
}
