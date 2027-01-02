//! Disk images of this computer for a KVM, which makes a USB stick or a CD-ROM
//! of them.

#[cfg(not(target_arch = "wasm32"))]
mod system;
#[cfg(not(target_arch = "wasm32"))]
pub use system::{Images, choose, connect, copy, disconnect, finish, forget, here, look};
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use web::{Images, choose, connect, copy, disconnect, forget, here, look};

use usbridge_core::api::types::Device;

/// Of which a KVM can make a drive without another program.
pub const KINDS: [&str; 3] = ["iso", "img", "raw"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Copying {
    pub sent: u64,
    /// Bytes in a second.
    pub speed: u64,
}

/// An image in the list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    pub name: String,
    /// `None` when the file is not there.
    pub size: Option<u64>,
    /// The machine reads it from here.
    pub served: bool,
    pub copying: Option<Copying>,
    pub problem: String,
}

/// Whether the KVM reads `device` from a client, this one or another.
pub fn is_from_client(device: &Device) -> bool {
    device.kind == "nbd"
}
