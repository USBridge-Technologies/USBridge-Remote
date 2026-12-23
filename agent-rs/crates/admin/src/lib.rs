//! The link between the agent's window and its engine: JSON over HTTP on a
//! named pipe (Windows) or a Unix socket, never on the network.
//!
//! The Go agent's `internal/adminapi` speaks the same, so either window works
//! with either engine.

mod client;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod transport;
pub mod types;

pub use client::{Admin, Error, Result, pairing_link};
