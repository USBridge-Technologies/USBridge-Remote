//! The layer of the system that lies over the picture on phones and tablets. It
//! draws the game controls, if there are any, and tells of every finger: the UI
//! toolkit knows of one at a time.

use std::sync::OnceLock;

use usbridge_core::game::{Mark, Phase};

pub const GAME_LAYER: bool = true;

/// The picture can be zoomed, and has a cursor that a finger moves.
pub const TOUCH_CURSOR: bool = true;

type OnTouch = Box<dyn Fn(i32, Phase, (f32, f32)) -> Vec<Mark> + Send + Sync>;
static ON_TOUCH: OnceLock<OnTouch> = OnceLock::new();

pub fn on_controls_touched(listener: impl Fn(i32, Phase, (f32, f32)) -> Vec<Mark> + Send + Sync + 'static) {
    let _ = ON_TOUCH.set(Box::new(listener));
}

/// The layer tells of a finger. Returns five numbers for each control: whether
/// it is lit, where its knob is, and where its middle went.
pub(super) fn touched(finger: i32, phase: i32, at: (f32, f32)) -> Vec<f32> {
    let Some(listener) = ON_TOUCH.get() else { return Vec::new() };
    let phase = match phase {
        0 => Phase::Down,
        1 => Phase::Moved,
        2 => Phase::Up,
        _ => Phase::Lost,
    };
    listener(finger, phase, at).into_iter().flat_map(|m| [f32::from(u8::from(m.lit)), m.knob.0, m.knob.1, m.base.0, m.base.1]).collect()
}
