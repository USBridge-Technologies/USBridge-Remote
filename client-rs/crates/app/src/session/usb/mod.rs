//! USB devices of this computer for the machine.

#[cfg(not(target_arch = "wasm32"))]
mod system;
#[cfg(not(target_arch = "wasm32"))]
pub use system::{Usb, finish, here, look, repair, stop, toggle};
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use web::{Usb, here, look, repair, stop, toggle};

pub use usbridge_usb::SUPPORTED;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Off,
    /// On its way there or back.
    Busy(bool),
    On,
    Failed(String),
}
