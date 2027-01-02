//! What a guest may do, as switches and in words.

use slint::{ComponentHandle, Model, ModelRc};
use usbridge_agent_admin::types::*;

use super::parts::list;
use crate::{ui::{self, AgentWindow}, words::{self, text, tr}};

const RIGHTS: [(Caps, &str, &str); 14] = [
    (Caps::VIEW, text!("See the screen"), ""),
    (Caps::AUDIO, text!("Hear the sound"), ""),
    (Caps::INPUT, text!("Mouse and keyboard"), ""),
    (Caps::PEN, text!("Pen tablet"), ""),
    (Caps::GAMEPAD, text!("Gamepads"), ""),
    (Caps::CLIPBOARD_IN, text!("Paste into this computer"), ""),
    (Caps::CLIPBOARD_OUT, text!("Copy out of this computer"), ""),
    (Caps::FILES, text!("Transfer files"), ""),
    (Caps::USB, text!("USB devices"), text!("Of the kinds chosen below")),
    (Caps::DISKS, text!("Disks and disk images"), ""),
    (Caps::DISPLAY, text!("Virtual displays"), ""),
    (Caps::VIDEO_SETTINGS, text!("Video settings"), ""),
    (Caps::DISPLAY_MAIN, text!("Choose the main display"), ""),
    (Caps::DISPLAY_EXCLUSIVE, text!("Turn the other displays off"), ""),
];
const USB: [(&str, &str); 5] = [
    (text!("Mice, keyboards and 3D mice"), ""),
    (text!("Pen tablets"), ""),
    (text!("Sound"), ""),
    (text!("Flash drives and disks"), ""),
    (text!("Everything else"), text!("Such as license dongles and adapters")),
];

fn presets() -> [(Policy, &'static str); 4] {
    [(Policy::viewer(), tr!("View only")), (Policy::operator(), tr!("View and control")), (Policy::technician(), tr!("Everything")), (Policy::studio(), tr!("Film studio (TPN)"))]
}

/// The number of the ready-made set of rights, the last one for any other.
pub fn preset(policy: &Policy) -> usize {
    presets().iter().position(|(p, _)| p == policy).unwrap_or(presets().len())
}

pub(crate) fn preset_policy(index: usize) -> Option<Policy> {
    presets().into_iter().nth(index).map(|(p, _)| p)
}

pub(super) fn describe(policy: &Policy) -> &'static str {
    presets().get(preset(policy)).map_or(tr!("Own choice of rights"), |(_, name)| name)
}

pub(crate) fn rights(window: &AgentWindow, policy: &Policy) {
    let page = window.global::<ui::Access>();
    let usb = &policy.usb;
    let kinds = [usb.allow_hid, usb.allow_pen_tablet, usb.allow_audio, usb.allow_mass_storage, usb.allow_other];
    let caps = RIGHTS.iter().map(|&(cap, title, note)| ui::Right { title: words::get(title).into(), note: words::get(note).into(), on: policy.caps.contains(cap) });
    let kinds = USB.iter().zip(kinds).map(|(&(title, note), on)| ui::Right { title: words::get(title).into(), note: words::get(note).into(), on });
    update(&page.get_rights(), caps.collect(), |rows| page.set_rights(rows));
    update(&page.get_usb(), kinds.collect(), |rows| page.set_usb(rows));
    page.set_preset(preset(policy) as i32);
}

/// Changes the rows in place, so that switches move and keep the focus.
fn update(rows: &ModelRc<ui::Right>, new: Vec<ui::Right>, replace: impl FnOnce(ModelRc<ui::Right>)) {
    if rows.row_count() != new.len() {
        return replace(list(new));
    }
    for (i, right) in new.into_iter().enumerate() {
        if rows.row_data(i).as_ref() != Some(&right) {
            rows.set_row_data(i, right);
        }
    }
}

pub(crate) fn set_right(policy: &mut Policy, index: usize, on: bool) {
    if let Some((cap, ..)) = RIGHTS.get(index) {
        policy.caps.set(*cap, on);
    }
}

pub(crate) fn set_usb(policy: &mut Policy, index: usize, on: bool) {
    let usb = &mut policy.usb;
    let kinds = [&mut usb.allow_hid, &mut usb.allow_pen_tablet, &mut usb.allow_audio, &mut usb.allow_mass_storage, &mut usb.allow_other];
    if let Some(kind) = kinds.into_iter().nth(index) {
        *kind = on;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_policy_is_known_by_its_preset() {
        assert_eq!(preset(&Policy::operator()), 1);
        let mut policy = Policy::operator();
        set_right(&mut policy, 4, true);
        assert_eq!((preset(&policy), describe(&policy)), (4, "Own choice of rights"));
        set_right(&mut policy, 4, false);
        assert_eq!(preset(&policy), 1);
        set_usb(&mut policy, 3, true);
        assert!(policy.usb.allow_mass_storage && preset(&policy) == 4);
    }
}
