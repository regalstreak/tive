//! The bridge: owns every chat, runs the agents, serves the clients.
//!
//! All mutable state lives in one task, the [`hub`]. Everything else (sockets,
//! processes, timers, file reads) runs beside it and talks to it in messages,
//! so there are no locks and no interleavings to reason about.

mod added;
mod agent;
mod archive;
mod attach;
mod chats;
pub mod cli;
pub mod config;
mod connection;
mod copy;
pub mod costs;
mod cron;
mod disk;
mod ears;
mod faces;
mod failure;
mod files;
mod git;
pub mod guests;
mod hands;
mod held;
mod holder;
mod hub;
mod kit;
mod left;
mod lends;
mod live;
mod lock;
mod mcp;
mod media;
pub mod opener;
mod pages;
mod permits;
mod pictures;
mod plugins;
mod problems;
mod pulls;
mod reach;
mod remote;
pub mod resting;
pub mod returns;
mod says;
mod schedules;
mod search;
mod secrets;
mod servers;
pub mod shared;
mod shells;
mod site;
mod speech;
mod term_text;
pub mod transcript;
pub mod translate;
mod trust;
#[cfg(windows)]
mod windows;
mod worktrees;

pub use ears::run as hear;
pub use held::hold;
pub use hub::run;
pub use secrets::close_memory;

/// One timestamped line on stderr, which the service sends to `bridge.log`, and
/// the same kept in memory for `tive logs`, as that is all a program can see.
#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => {{
        let line = format!("{} [bridge] {}", chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true), format_args!($($arg)*));
        $crate::remember(&line);
        eprintln!("{line}");
    }};
}

/// The last lines of the bridge's own log, oldest first.
pub fn logged(lines: usize) -> Vec<String> {
    let kept = ring().lock().map(|log| log.clone()).unwrap_or_default();
    let from = kept.len().saturating_sub(lines);
    kept.into_iter().skip(from).collect()
}

/// Adds one line to what `tive logs` can show.
pub fn remember(line: &str) {
    if let Ok(mut kept) = ring().lock() {
        kept.push_back(line.to_owned());
        if kept.len() > 2000 {
            kept.pop_front();
        }
    }
}

fn ring() -> &'static std::sync::Mutex<std::collections::VecDeque<String>> {
    static KEPT: std::sync::OnceLock<std::sync::Mutex<std::collections::VecDeque<String>>> = std::sync::OnceLock::new();
    KEPT.get_or_init(|| std::sync::Mutex::new(std::collections::VecDeque::new()))
}

pub(crate) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The first eight characters of a session id, for logs.
pub(crate) fn short(sid: &str) -> &str {
    sid.get(..8).unwrap_or(sid)
}
