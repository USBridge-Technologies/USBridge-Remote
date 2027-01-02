//! What the machine plays, and through what.

use std::{sync::Arc, time::Duration};


use super::work::{failed, work};
use crate::{
    app::App,
    host::{devices::{self, Kind}, view::{self}},
    ui::AppWindow,
};

/// Until the KVM's system has noticed a sound card connected anew.
const SOUND_CARD: Duration = Duration::from_millis(400);

pub(super) fn use_sound_card(app: &Arc<App>, window: &AppWindow, choice: usize) {
    let version = view::SOUND_VERSIONS[choice.min(1)];
    work(app, window, "Connected the USB sound card", move |agent| async move {
        let info = agent.device_info().await.map_err(failed)?;
        let with = devices::change(&info, |d| devices::kind(d) == Kind::Sound, Some(devices::sound(version)))?;
        devices::apply(&agent, with).await.map_err(failed)?;
        tokio::time::sleep(SOUND_CARD).await;
        agent.select_audio("uac").await.map_err(failed)
    });
}

/// Sends one of the machine's own outputs, without the KVM's sound card.
pub(super) fn select_output(app: &Arc<App>, window: &AppWindow, path: &str) {
    let path = path.to_owned();
    work(app, window, "Changed the sound output", |agent| async move {
        let info = agent.device_info().await.map_err(failed)?;
        let without = devices::change(&info, |d| devices::kind(d) == Kind::Sound, None)?;
        devices::apply(&agent, without).await.map_err(failed)?;
        agent.select_audio(&path).await.map_err(failed)
    });
}
