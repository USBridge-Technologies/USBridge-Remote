//! What the KVM passes for.

use std::sync::Arc;


use super::{form::ask, work::{failed, work}};
use crate::{
    app::App,
    host::{Facts, forms::Act, view::{self}},
    ui::AppWindow,
};

/// Another keyboard and mouse, or sound card, for the machine to see.
pub(super) fn choose_identity(app: &Arc<App>, window: &AppWindow, facts: &Facts, index: usize) {
    let (sound, offered) = view::identity_choices(facts);
    let picked = index.checked_sub(1).and_then(|i| offered.get(i)).map(|i| i.id.clone()).unwrap_or_default();
    let (keyboard, audio) = match (sound, picked.is_empty()) {
        (true, _) => (facts.identity.kbm.clone(), picked),
        (false, true) => Default::default(),
        (false, false) => (picked, facts.identity.audio.clone()),
    };
    work(app, window, "Changed the USB device", move |agent| async move { agent.set_usb_identity(&keyboard, &audio, "").await.map_err(failed) });
}

/// Another monitor for the machine to see.
pub(super) fn choose_edid(app: &Arc<App>, window: &AppWindow, facts: &Facts, index: usize) {
    if let Some(preset) = facts.edid.presets.get(index).filter(|p| p.id != facts.edid.selected) {
        ask(app, window, Act::Edid(preset.id.clone()));
    }
}
