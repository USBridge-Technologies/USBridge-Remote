//! Only Android draws the game controls itself. Elsewhere the app does.

use usbridge_core::game::{Mark, Phase};

pub const GAME_LAYER: bool = false;

pub fn on_controls_touched(_listener: impl Fn(i32, Phase, (f32, f32)) -> Vec<Mark> + Send + Sync + 'static) {}

pub fn show_controls(_area: [i32; 4], _layout: &str) {}

pub fn hide_controls() {}
