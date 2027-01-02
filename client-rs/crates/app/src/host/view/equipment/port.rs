//! What the USB port of a KVM has room for.

use usbridge_core::api::types::EndpointCount;


use crate::host::{Facts, devices::{self, Kind}, view::Row};

/// Why a device cannot be switched on, if it cannot.
pub(super) fn refusal(facts: &Facts, kind: Kind, cost: Option<&EndpointCount>, replaces: &str) -> Option<String> {
    if !facts.is_kvm() {
        return None;
    }
    if !facts.profile().allows(kind) {
        return Some("Not part of the current device profile.".into());
    }
    let free = devices::lacking(&facts.devices, cost?, replaces)?;
    Some(format!("Needs {} of the KVM's USB port, {} free. Turn another device off first.", devices::endpoints(cost?), devices::endpoints(&free)))
}

/// `row` with what it takes of the USB port, and locked with the reason when
/// it cannot be had. What is on can always go off.
pub(super) fn guarded(facts: &Facts, row: Row, kind: Kind, cost: &str) -> Row {
    limited(facts, row, kind, devices::cost(&facts.devices, cost), if kind == Kind::Sound { "usbaudio" } else { "" })
}

/// `replaces` is what on the port makes room for it.
pub(super) fn limited(facts: &Facts, mut row: Row, kind: Kind, cost: Option<EndpointCount>, replaces: &str) -> Row {
    // Images come and go; saying it of each would only be noise.
    if kind != Kind::Drive && let Some(cost) = &cost {
        row = row.takes(cost);
    }
    match refusal(facts, kind, cost.as_ref(), replaces).filter(|_| !row.on) {
        Some(reason) => Row { warning: reason, locked: true, ..row },
        None => row,
    }
}

pub fn function_name(kind: &str) -> &str {
    match kind {
        "keyboard" => "Keyboard",
        "mouse_relative" | "mouse_absolute" => "Mouse",
        "gamepad" => "Gamepad",
        "rndis" => "Network Card",
        "setup_net" => "Setup network",
        "drive" => "Drive",
        "mtp" => "Backups",
        "usbaudio" => "USB Audio Codec",
        "microphone" => "Microphone",
        "midi" => "MIDI",
        "uvc" => "Camera",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::*;

    use super::*;
    use crate::{host::{devices::Profile, view::{sections, tests::{device, host, row}}}, ui::{HostPage, Look}};

    #[test]
    fn a_profile_and_a_full_port_lock_what_is_off() {
        let mut kvm = host("USBridge", vec![device("rndis:etherouter", "")]);
        kvm.facts.identity.profile = Profile::Tablet.id().into();
        let page = sections(&kvm, HostPage::Overview);
        assert!(row(&page, "network").on && !row(&page, "network").locked, "can still be turned off");
        assert_eq!(row(&page, "network").choice, 2);
        assert!(row(&page, "usbaudio").locked && !row(&page, "keyboard").locked);
        kvm.facts.identity.profile.clear();
        let one = EndpointCount { input: 1, output: 0 };
        kvm.facts.devices.usb_endpoints = Some(UsbEndpoints { budget: one.clone(), used: one.clone(), costs: [("keyboard".to_owned(), one)].into(), ..Default::default() });
        let keyboard = row(&sections(&kvm, HostPage::Overview), "keyboard");
        assert!(keyboard.warning.contains("1 IN") && keyboard.tags[0].text == "1 IN" && !keyboard.tags[0].lit);
        // What is off says it in one; what is on has a colour for each way.
        let cost = EndpointCount { input: 2, output: 1 };
        let tags = |on| Row::new(Look::Device, "", "").switch(on).takes(&cost).tags.into_iter().map(|t| (t.text, t.lit, t.outgoing)).collect::<Vec<_>>();
        assert_eq!(tags(false), [("2 IN · 1 OUT".to_owned(), false, false)]);
        assert_eq!(tags(true), [("2 IN".to_owned(), true, false), ("1 OUT".to_owned(), true, true)]);
    }
}
