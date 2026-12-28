//! Gives USB devices to another computer over USB/IP: that computer sees
//! them as if they were plugged in there.

pub mod attach;
pub mod descriptors;
pub mod gamepad;
mod hid;
mod queue;
mod server;
pub mod tunnel;
pub mod wacom;
mod wire;

use std::{pin::Pin, sync::{Mutex, MutexGuard, PoisonError}};

pub use hid::usage;
pub use server::{Device, Export, serve, welcome};
pub use wire::{Packet, Urb};

/// What a request to a device ends with. The numbers are those of Linux.
pub const DONE: i32 = 0;
pub const STALL: i32 = -32;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Reply {
    pub status: i32,
    /// Only from the device to the host.
    pub data: Vec<u8>,
    /// What became of each packet of an isochronous request.
    pub packets: Vec<Packet>,
}

impl Reply {
    pub fn stall() -> Self {
        Self { status: STALL, ..Self::default() }
    }

    /// No more than was asked for.
    pub fn data(mut data: Vec<u8>, most: usize) -> Self {
        data.truncate(most);
        Self { data, ..Self::default() }
    }
}

pub type Answer = Pin<Box<dyn Future<Output = Reply> + Send>>;

/// The device behind the wire.
pub trait Backend: Send + Sync {
    /// Requests come in the order of the host and may run at the same time.
    /// One the host takes back is dropped.
    fn submit(&self, urb: Urb) -> Answer;
}

/// For answers that are there at once.
pub(crate) fn now(reply: Reply) -> Answer {
    Box::pin(std::future::ready(reply))
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
