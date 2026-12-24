//! One bridge per state directory.
//!
//! The owner keeps a heartbeat in `<state dir>/bridge.lock`; a second bridge stands by,
//! answering `/health` only, and takes over when the owner dies.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::config::{Config, hostname, write_private};
use crate::now_ms;

const STALE_MS: i64 = 20_000;

pub struct Lock {
    path: PathBuf,
    mine: Value,
    pub held: bool,
    /// The lock as last seen, whoever owns it.
    pub owner: Value,
}

impl Lock {
    pub fn acquire(config: &Config, instance: &str) -> Self {
        let now = now_ms();
        let mine = json!({
            "version": 1, "pid": std::process::id(), "instanceId": instance, "hostname": hostname(),
            "owner": config.owner, "port": config.port, "startedAt": now, "heartbeatAt": now,
        });
        let mut lock = Self { path: config.state_dir.join("bridge.lock"), owner: mine.clone(), mine, held: false };
        lock.beat();
        lock
    }

    /// Refreshes the heartbeat, or tries to take over. Returns whether this call
    /// is the one that got the lock.
    pub fn beat(&mut self) -> bool {
        let current = read(&self.path);
        let ours = current.as_ref().is_some_and(|c| c["instanceId"] == self.mine["instanceId"]);
        if let Some(current) = current.filter(|c| !ours && is_live(c)) {
            self.owner = current;
            self.held = false;
            return false;
        }
        self.mine["heartbeatAt"] = now_ms().into();
        let body = self.mine.to_string();
        if let Err(error) = write_private(&self.path, body.as_bytes()) {
            crate::log!("lock write failed (proceeding as owner): {error}");
        }
        self.owner = self.mine.clone();
        !std::mem::replace(&mut self.held, true)
    }

    pub fn release(&self) {
        if read(&self.path).is_some_and(|c| c["instanceId"] == self.mine["instanceId"]) {
            std::fs::remove_file(&self.path).ok();
        }
    }
}

fn read(path: &Path) -> Option<Value> {
    let lock: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (lock["pid"].is_i64() && lock["instanceId"].is_string()).then_some(lock)
}

fn is_live(lock: &Value) -> bool {
    lock["pid"].as_i64().is_some_and(process_exists) && now_ms() - lock["heartbeatAt"].as_i64().unwrap_or(0) <= STALE_MS
}

#[cfg(unix)]
pub fn process_exists(pid: i64) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
    // SAFETY: Signal 0 only checks for existence. Zero and negative ids would
    // address process groups.
    pid > 0
        && (unsafe { libc::kill(pid, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
}

/// Without a cheap check, a stale heartbeat alone decides.
#[cfg(not(unix))]
pub fn process_exists(_: i64) -> bool {
    true
}
