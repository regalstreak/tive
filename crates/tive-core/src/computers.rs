//! The other computers this one knows, for the app and for `tive` alike, in one
//! file, `computers.json`: some are reached by a key they let in once, some by `ssh`.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::remote;
use crate::ssh::Place;

/// How many commands can talk to one computer at once, each with a key of its own:
/// two with the same one would push each other off a relay.
pub const KEYS: u8 = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Computer {
    /// Its public key, or its address for ssh.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
    /// Until it has worked once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

impl Computer {
    pub fn by_ssh(place: &Place, name: Option<String>) -> Self {
        let name = name.unwrap_or_else(|| place.name());
        Self { id: place.to_string(), name, relay: None, code: None }
    }

    /// How `ssh` gets there, if that is how.
    pub fn ssh(&self) -> Option<Place> {
        Place::parse(&self.id).filter(|_| self.id.starts_with("ssh://"))
    }

    /// The same for people, and enough of a key to compare it.
    pub fn way(&self) -> String {
        match self.ssh() {
            Some(place) => {
                let port = place.port.map(|port| format!(" port {port}")).unwrap_or_default();
                format!("ssh {}{port}", place.host)
            }
            None => format!("key {}", remote::fingerprint(&self.id).unwrap_or_default()),
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    /// Who this computer is to the others.
    pub key: Option<[u8; 32]>,
    pub computers: Vec<Computer>,
    /// What new windows look at; this computer if none.
    pub current: Option<String>,
}

impl Book {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
    }

    /// Changes what is there now, which another program may have changed meanwhile.
    pub fn change<T>(path: &Path, change: impl FnOnce(&mut Self) -> T) -> std::io::Result<(Self, T)> {
        let raw = std::fs::read(path);
        let mut book: Self = match &raw {
            // Rather nothing changed than a key lost, by which others know this one.
            Ok(raw) => serde_json::from_slice(raw).map_err(std::io::Error::other)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(std::io::Error::other(error.to_string())),
        };
        let made = change(&mut book);
        crate::service::write_private(path, &serde_json::to_vec(&book)?)?;
        Ok((book, made))
    }

    pub fn key(&mut self) -> [u8; 32] {
        *self.key.get_or_insert_with(remote::new_key)
    }

    /// Adds it, or takes the place of the same one from before.
    pub fn add(&mut self, computer: Computer) {
        self.computers.retain(|other| other.id != computer.id);
        self.computers.push(computer);
    }

    /// The one with this name, or the only one whose name or id starts so.
    pub fn find(&self, wanted: &str) -> Option<&Computer> {
        let same = |computer: &&Computer| computer.id == wanted || computer.name.eq_ignore_ascii_case(wanted);
        if let Some(found) = self.computers.iter().find(same) {
            return Some(found);
        }
        let wanted = wanted.to_lowercase();
        let starts = |computer: &&Computer| {
            !wanted.is_empty()
                && (computer.name.to_lowercase().starts_with(&wanted) || computer.id.starts_with(&wanted))
        };
        let mut found = self.computers.iter().filter(starts);
        found.next().filter(|_| found.next().is_none())
    }
}

/// The key of a command, one of [`KEYS`]. Only who has the key of the computer can make it.
pub fn command_key(key: &[u8; 32], number: u8) -> [u8; 32] {
    use sha2::Digest as _;
    sha2::Sha256::new().chain_update(b"tive command").chain_update([number]).chain_update(key).finalize().into()
}

/// The names of these keys, by which a computer that lets this one in lets them in too.
pub fn command_ids(key: &[u8; 32]) -> Vec<String> {
    (0..KEYS).map(|number| remote::public(&command_key(key, number))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_programs_can_change_the_list() {
        let folder = std::env::temp_dir().join(format!("tive-book-{}", uuid::Uuid::new_v4()));
        let path = folder.join("computers.json");
        let mini = Computer::by_ssh(&Place::parse("ann@mini.local").unwrap(), None);
        let (_, key) = Book::change(&path, |book| {
            book.add(mini.clone());
            book.key()
        })
        .unwrap();
        // What the app wrote before all of this was here.
        let mac = Computer { id: "ab".repeat(32), name: "Neil's Mac".into(), relay: None, code: None };
        let (book, _) = Book::change(&path, |book| book.add(mac.clone())).unwrap();
        assert_eq!((book.computers.len(), book.key), (2, Some(key)));
        assert_eq!((book.find("MINI"), book.find("nei"), book.find("x")), (Some(&mini), Some(&mac), None));
        assert_eq!((mini.way(), mini.ssh().unwrap().host), ("ssh ann@mini.local".into(), "ann@mini.local".into()));
        assert!(mac.ssh().is_none());
        // A damaged file is not taken for an empty one.
        std::fs::write(&path, "{").unwrap();
        assert!(Book::change(&path, |book| book.computers.clear()).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn commands_have_keys_of_their_own() {
        let ids = command_ids(&[7; 32]);
        let different: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!((ids.len(), different.len()), (KEYS as usize, KEYS as usize));
        assert_eq!(ids, command_ids(&[7; 32]));
        assert_ne!(ids, command_ids(&[8; 32]));
    }
}
