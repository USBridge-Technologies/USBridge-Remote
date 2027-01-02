//! The gamepads of this computer: which there are, what is done with them,
//! and their motors.

use std::time::Duration;

#[cfg(windows)]
mod sdl;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;
#[cfg(not(any(windows, target_arch = "wasm32")))]
mod elsewhere;
#[cfg(not(any(windows, target_arch = "wasm32")))]
use elsewhere as system;
#[cfg(not(target_arch = "wasm32"))]
mod capture;
#[cfg(not(target_arch = "wasm32"))]
pub use capture::Capture;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
use web as system;
#[cfg(target_arch = "wasm32")]
pub use web::Capture;

pub const SUPPORTED: bool = cfg!(any(windows, target_arch = "wasm32"));

/// What did not change is still said this often: the host may have made its
/// gamepad anew.
const REPEAT: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pad {
    pub id: String,
    pub name: String,
    /// "0x045e", or empty when the system does not say.
    pub vendor: String,
    pub product: String,
}

/// What the host makes of a gamepad for its games.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Shape {
    #[default]
    Xbox,
    DualShock4,
    DualSense,
}

impl Shape {
    /// As the host is told: the kind, all buttons it may have, and what else
    /// it can. Limelight.h: LI_CTYPE_*, LI_CCAP_* and the buttons.
    pub(crate) fn announced(self) -> (u8, u32, u16) {
        const XBOX: u8 = 1;
        const PLAYSTATION: u8 = 2;
        const ANALOG_TRIGGERS_AND_RUMBLE: u16 = 0x03;
        const ALL_BUTTONS: u32 = 0xFFFF;
        const TOUCHPAD: u32 = 0x10_0000;
        /// By which hosts tell a DualSense.
        const MUTE: u32 = 0x20_0000;
        match self {
            Self::Xbox => (XBOX, ALL_BUTTONS, 0),
            Self::DualShock4 => (PLAYSTATION, ALL_BUTTONS | TOUCHPAD, ANALOG_TRIGGERS_AND_RUMBLE),
            Self::DualSense => (PLAYSTATION, ALL_BUTTONS | TOUCHPAD | MUTE, ANALOG_TRIGGERS_AND_RUMBLE),
        }
    }
}

/// The whole state of one, as Limelight.h has it. Right and up are positive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct State {
    pub buttons: u32,
    pub triggers: [u8; 2],
    pub left: [i16; 2],
    pub right: [i16; 2],
}

/// Those connected now. Takes a moment: not for the UI thread.
pub fn list() -> Vec<Pad> {
    system::list()
}

/// Sets the slow and the fast motor. Nothing happens on one without them.
pub fn rumble(id: &str, low: u16, high: u16) {
    system::rumble(id, low, high);
}
