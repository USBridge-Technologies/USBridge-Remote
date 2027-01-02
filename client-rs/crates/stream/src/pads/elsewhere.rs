//! Systems without a capture yet.

use std::time::Duration;

use super::{Pad, State};

pub const POLL: Duration = Duration::from_millis(16);

pub fn list() -> Vec<Pad> {
    Vec::new()
}

pub fn open(_: &str) -> Option<Box<dyn FnMut() -> Option<State> + Send>> {
    None
}

pub fn rumble(_: &str, _: u16, _: u16) {}
