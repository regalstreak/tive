//! Client logic shared by every UI: what to draw, never how to draw it.

pub mod board;
pub mod chart;
pub mod client;
#[cfg(feature = "ssh")]
pub mod computers;
pub mod copy_mode;
pub mod diff;
pub mod drawing;
mod find_in_terminal;
pub mod gate;
pub mod hand;
pub mod highlight;
pub mod kind;
pub mod layout;
pub mod links;
pub mod look;
pub mod markdown;
pub mod mux;
#[cfg(feature = "ssh")]
pub mod nearby;
pub mod parts;
mod predict;
#[cfg(feature = "remote")]
pub mod remote;
pub mod replica;
#[cfg(feature = "ssh")]
pub mod service;
mod shaped;
#[cfg(feature = "ssh")]
pub mod ssh;
pub mod stream;
pub mod talk;
pub mod terminal;
mod terminal_input;
pub mod trail;
#[cfg(feature = "ssh")]
pub mod update;
