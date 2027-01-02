//! Keyboard, mouse, gamepads and tablets.

use usbridge_usb::Kind as UsbKind;

use super::{port::guarded, usb_devices::usb_device};
use crate::{
    host::{Host, devices::{self, Kind}, view::{Row, texts}},
    session::pads,
    ui::Sign,
};

pub(super) fn input(host: &Host) -> Vec<Row> {
    let facts = &host.facts;
    let on = |kind| devices::find(&facts.devices, kind);
    let keyboard = guarded(facts, Row::device(Sign::Keyboard, "keyboard", "Keyboard").switch(on(Kind::Keyboard).is_some()), Kind::Keyboard, "keyboard");
    let mouse = on(Kind::Mouse);
    let relative = mouse.map_or_else(|| host.remembered("mouse") == 1, devices::is_relative);
    let row = guarded(facts, Row::device(Sign::Mouse, "mouse", "Mouse").switch(mouse.is_some()), Kind::Mouse, if relative { "mouse_relative" } else { "mouse_absolute" });
    let free = facts.is_kvm() && facts.profile().relative_mouse().is_none();
    let mut rows = vec![keyboard, if free { row.options(texts(&["Absolute", "Relative"]), usize::from(relative)) } else { row }];
    rows.extend(gamepads(host));
    rows.extend(host.usb.iter().filter(|(d, _)| d.kind == UsbKind::Tablet).map(|(device, stage)| Row { sign: Sign::Pen, ..usb_device(device, stage) }.tag("Pro", false)));
    rows
}

/// The gamepads of this computer.
fn gamepads(host: &Host) -> impl Iterator<Item = Row> {
    let info = &host.facts.devices;
    pads::matched(&host.pads, info).into_iter().zip(&host.pads).map(move |(device, pad)| {
        let id = format!("pad:{}", pad.id);
        let modes = pads::modes(info);
        let mode = device.map(|d| pads::mode(d, info)).or_else(|| host.modes.get(&id).copied()).unwrap_or_else(|| pads::usual_mode(info));
        let row = Row::device(Sign::Gamepad, id, pad.name.as_str()).switch(device.is_some()).options(modes.iter().map(|(_, name)| (*name).to_owned()).collect(), mode);
        // Only this one takes a share of the port; the others go with the stream, or are alone on it.
        guarded(&host.facts, row, Kind::Gamepad, if modes[mode.min(modes.len() - 1)].0 == "directinput" { "gamepad" } else { "" })
    })
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::*;
    use usbridge_stream::pads::Pad;

    use super::*;
    use crate::{host::{devices::Profile, view::{sections, tests::{host, row}}}, ui::HostPage};

    #[test]
    fn a_gamepad_is_offered_in_the_ways_the_machine_has() {
        let pad = Pad { id: "xinput:0".into(), name: "Xbox 360 Controller".into(), vendor: "0x045e".into(), product: "0x028e".into() };
        let given = Device { device: "gamepad".into(), kind: "dualsense".into(), vendor_id: "045e".into(), product_id: "028e".into(), status: "connected".into(), ..Default::default() };
        let mut pc = host("windows", Vec::new());
        pc.pads = vec![pad.clone()];
        let shown = |host: &Host| row(&sections(host, HostPage::Overview), "pad:xinput:0");
        let off = shown(&pc);
        assert_eq!((off.title.as_str(), off.on, off.choice, off.options), ("Xbox 360 Controller", false, 0, texts(&["Map Xbox 360", "DualShock 4", "DualSense"])));
        pc.facts.devices.devices = vec![given];
        assert!(shown(&pc).on && shown(&pc).choice == 2);
        let mut kvm = host("USBridge", Vec::new());
        kvm.pads = vec![pad];
        assert_eq!((shown(&kvm).options, shown(&kvm).choice), (texts(&["DirectInput", "XInput"]), 1));
        kvm.facts.identity.profile = Profile::KeyboardMouse.id().into();
        assert!(shown(&kvm).locked);
    }
}
