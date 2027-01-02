//! The USB devices of this computer: which there are, and taking one from
//! the system to give it to another computer.

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod claim;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod list;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod pipe;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub use {claim::claim, list::list};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{quiet::{restore, settle}, tablet::Reader};

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_arch = "wasm32")))]
mod elsewhere;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_arch = "wasm32")))]
pub use elsewhere::{claim, list};
#[cfg(not(any(windows, target_arch = "wasm32")))]
mod reader;
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub use reader::{Reader, restore, settle};

pub const SUPPORTED: bool = cfg!(any(windows, target_os = "linux", target_os = "macos"));

/// How a device gets to the other computer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    /// Taken from the system as it is.
    #[default]
    Any,
    /// Made anew there from what is known of it; only its reports are sent.
    Tablet,
    /// Read by the system's own interface for gamepads.
    Gamepad,
    /// The keyboard or mouse this computer is used with.
    Protected,
    /// Sound and pictures need a pace that the way there cannot keep.
    Paced,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The same as long as it is plugged in.
    pub id: String,
    pub name: String,
    pub vendor: u16,
    pub product: u16,
    pub kind: Kind,
    /// Part of this computer.
    pub built_in: bool,
}

/// Why a device cannot be taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    Gone,
    /// Windows has it with a driver that does not share.
    NeedsDriver,
    NotAllowed,
    InUse,
    Paced,
    Other(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Gone => "The device is not plugged in any more.",
            Self::NeedsDriver => "Windows uses this device with its own driver. See Driver info.",
            Self::NotAllowed => "The system does not let this app use the device.",
            Self::InUse => "Another program uses the device.",
            Self::Paced => "Sound and video devices cannot be handed over this way.",
            Self::Other(why) => return write!(f, "The device cannot be used: {why}."),
        })
    }
}

impl std::error::Error for Problem {}

/// What the other computer calls it. Its driver wants a bus and a port, as on
/// Linux.
pub fn bus_id(id: &str) -> String {
    let hash = id.bytes().fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    format!("{}-{}", hash % 9 + 1, hash / 9 % 200 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_keeps_its_name_on_the_bus() {
        assert_eq!(bus_id("USB\\VID_056A&PID_0374\\1"), bus_id("USB\\VID_056A&PID_0374\\1"));
        // FNV-1a of nothing is 2166136261.
        assert_eq!(bus_id(""), "8-7");
    }
}
