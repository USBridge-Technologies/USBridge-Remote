//! Only phones have a layer over the picture for fingers and the game controls.
//! Elsewhere the app draws these itself.

use usbridge_core::game::{Mark, Phase};

pub const GAME_LAYER: bool = false;
pub const TOUCH_CURSOR: bool = false;

pub fn on_controls_touched(_listener: impl Fn(i32, Phase, (f32, f32)) -> Vec<Mark> + Send + Sync + 'static) {}

pub fn show_controls(_area: [i32; 4], _layout: &str) {}

pub fn hide_controls() {}

/// A finger feels it.
pub fn buzz() {}
