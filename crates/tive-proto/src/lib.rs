//! Types shared by the bridge and every client.
//!
//! The bridge is the only authority on chat state. Clients hold a replica that
//! is replaced or patched by what the bridge sends; nothing here lets a client
//! invent identity or ordering.

pub mod address;
pub mod features;
pub mod link;
mod message;
pub mod patch;
pub mod seal;

pub use message::{Attachment, ChatMessage, NOTICE, Role, SHOWN, Shown, typed};
