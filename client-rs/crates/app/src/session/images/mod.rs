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

use usbridge_core::api::{AgentClient, types::Device};

use crate::host::view::size;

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
    /// The KVM cannot read it from here, only have a copy.
    pub only_copied: bool,
}

/// Whether the KVM can take a copy of `all` bytes under this name.
async fn room_for(agent: &AgentClient, name: &str, all: u64) -> Result<(), String> {
    let there = agent.drives().await.map_err(|e| e.to_string())?;
    if there.drives.iter().any(|d| d.name == name) {
        return Err("The KVM has a file with this name already.".into());
    }
    if let Ok(card) = agent.sd_card().await && card.total_bytes > 0 && card.free_bytes < all {
        return Err(format!("There is not enough room on the KVM: {} is needed, {} is free.", size(all), size(card.free_bytes)));
    }
    Ok(())
}

/// What is left of a copy that did not get through.
async fn clean(agent: &AgentClient, name: &str) {
    if agent.drives().await.is_ok_and(|d| d.drives.iter().any(|d| d.name == name)) {
        let _ = agent.delete_image(name).await;
    }
}

/// Whether the KVM reads `device` from a client, this one or another.
pub fn is_from_client(device: &Device) -> bool {
    device.kind == "nbd"
}
