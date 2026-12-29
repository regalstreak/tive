//! Plugins: programs that say what to show, which every app draws with its own parts.
//! See `docs/PLUGINS.md` for why, and `GUIDE.md` for how one is written.

mod gallery;
mod health;
pub mod host;
mod kit;
mod manifest;
mod may;
mod parts;
mod shared;

pub use host::{Ask, Plugins};
pub use kit::GUIDE;

/// Those of our own, which are part of this program: `tive-bridge plugin files`.
pub mod own;
