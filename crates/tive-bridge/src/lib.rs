//! The bridge: owns every chat, runs the agents, serves the clients.
//!
//! All mutable state lives in one task, the [`hub`]. Everything else (sockets,
//! processes, timers, file reads) runs beside it and talks to it in messages,
//! so there are no locks and no interleavings to reason about.

mod added;
mod agent;
mod archive;
#[cfg(unix)]
mod attach;
mod chats;
pub mod cli;
pub mod config;
mod connection;
mod cron;
mod disk;
mod ears;
mod files;
mod git;
mod held;
mod holder;
mod hub;
mod layout_cli;
mod live;
mod lock;
mod mcp;
mod media;
pub mod opener;
mod pages;
mod plugins;
mod problems;
mod pulls;
mod remote;
mod schedules;
mod search;
mod servers;
pub mod shared;
mod shells;
mod site;
mod speech;
pub mod transcript;
pub mod translate;
mod trust;
mod worktrees;

pub use ears::run as hear;
pub use held::hold;
pub use hub::run;

/// One timestamped line on stderr, which the service sends to `bridge.log`.
#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => {
        eprintln!("{} [bridge] {}", chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true), format_args!($($arg)*))
    };
}

pub(crate) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The first eight characters of a session id, for logs.
pub(crate) fn short(sid: &str) -> &str {
    sid.get(..8).unwrap_or(sid)
}
