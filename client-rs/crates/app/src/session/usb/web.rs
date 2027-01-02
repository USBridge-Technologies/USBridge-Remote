//! A browser keeps USB devices to itself.

use std::sync::Arc;

use usbridge_usb::Found;

use super::Stage;
use crate::app::App;

#[derive(Default)]
pub struct Usb;

pub fn here(_: &App) -> Vec<(Found, Stage)> {
    Vec::new()
}

pub async fn look(_: &Arc<App>) {}

pub fn repair(_: &App) {}

pub fn toggle(_: &Arc<App>, _: &str) {}

pub fn stop(_: &App) {}
