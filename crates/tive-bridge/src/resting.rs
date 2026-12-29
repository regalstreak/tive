//! What terminals said, on disk: encrypted, so that a copy of the folder, as a
//! backup makes it, says nothing. The key lies beside it with only the user allowed
//! to read it, so this is no guard against a program that runs as the user.

use std::path::PathBuf;

use tive_proto::seal::{self, Key};

/// What starts a file of ours. One without it is of an older bridge, and plain.
const START: &[u8] = b"tive-sealed-1\0";

pub struct Resting {
    folder: PathBuf,
    key: Option<Key>,
}

impl Resting {
    /// Beside the folder is the key, which is made the first time.
    pub fn new(folder: PathBuf) -> Self {
        let file = folder.with_extension("key");
        let known = std::fs::read_to_string(&file).ok().and_then(|text| seal::read_key(text.trim()));
        let key = known.or_else(|| {
            let key = seal::new_key()?;
            crate::config::private_folder(file.parent()?).ok()?;
            crate::config::write_private(&file, seal::write_key(&key).as_bytes()).ok()?;
            Some(key)
        });
        Self { folder, key }
    }

    /// Whether it is written down now. Without a key nothing is.
    pub fn write(&self, id: &str, said: &[u8]) -> bool {
        let sealed = self.key.as_ref().and_then(|key| seal::seal_bytes(key, said));
        let Some(sealed) = sealed else { return false };
        crate::config::private_folder(&self.folder).ok();
        crate::config::write_private(&self.folder.join(id), &[START, &sealed].concat()).is_ok()
    }

    pub fn read(&self, id: &str) -> Option<Vec<u8>> {
        let file = std::fs::read(self.folder.join(id)).ok()?;
        match file.strip_prefix(START) {
            Some(sealed) => seal::open_bytes(self.key.as_ref()?, sealed),
            None => Some(file),
        }
    }

    pub fn forget(&self, id: &str) {
        std::fs::remove_file(self.folder.join(id)).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_on_disk_cannot_be_read_without_the_key() {
        let state = std::env::temp_dir().join(format!("tive-resting-{}", uuid::Uuid::new_v4().simple()));
        let folder = state.join("terminals");
        let resting = Resting::new(folder.clone());
        assert!(resting.write("a", b"password: hunter2"));
        let file = std::fs::read(folder.join("a")).unwrap();
        assert!(!file.windows(7).any(|part| part == b"hunter2"));
        // The next bridge has the same key, and reads what an older one wrote plainly.
        let again = Resting::new(folder.clone());
        assert_eq!(again.read("a").as_deref(), Some(&b"password: hunter2"[..]));
        std::fs::write(folder.join("b"), b"plain").unwrap();
        assert_eq!(again.read("b").as_deref(), Some(&b"plain"[..]));
        std::fs::remove_file(state.join("terminals.key")).unwrap();
        assert_eq!(Resting::new(folder).read("a"), None);
        std::fs::remove_dir_all(state).ok();
    }
}
