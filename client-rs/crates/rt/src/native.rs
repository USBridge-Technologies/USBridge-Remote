pub use std::time::Instant;
pub use tokio::{runtime::Handle, spawn, task::{AbortHandle, JoinHandle, spawn_blocking}, time::{Interval, interval, sleep, timeout}};

pub fn sleep_until(at: Instant) -> tokio::time::Sleep {
    tokio::time::sleep_until(at.into())
}

/// For what a browser does on its one thread only. Here it is nothing.
pub fn local<F: Future>(work: F) -> F {
    work
}
