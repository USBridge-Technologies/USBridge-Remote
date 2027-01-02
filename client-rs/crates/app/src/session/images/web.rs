//! A browser gives a page no files that it could read later on.

use std::sync::Arc;

use usbridge_core::api::AgentClient;

use super::Shown;
use crate::{app::App, ui::AppWindow};

#[derive(Default)]
pub struct Images;

pub fn here(_: &App) -> Vec<Shown> {
    Vec::new()
}

pub async fn look(_: &Arc<App>) {}

pub fn forget(_: &App, _: &str) {}

pub async fn connect(_: &Arc<App>, _: &AgentClient, _: &str, _: &str) -> Result<(), String> {
    Err("Images of this computer need the app for it.".into())
}

pub async fn disconnect(_: &Arc<App>, _: &AgentClient, _: &str) -> Result<(), String> {
    Ok(())
}

pub fn copy(_: &Arc<App>, _: AgentClient, _: &str) {}

pub fn choose(_: &Arc<App>, _: &AppWindow) {}
