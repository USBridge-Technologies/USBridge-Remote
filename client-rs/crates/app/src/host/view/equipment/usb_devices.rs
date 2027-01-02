//! USB devices of this computer, to hand over.

use usbridge_usb::{Found, Kind as UsbKind};


use crate::{
    host::{Host, Stage, view::{Action, Row, Section, first}},
    session::{pads, usb},
    ui::{Look, Sign},
};

const FEW_DEVICES: usize = 10;
const NO_PASSTHROUGH: &str = "This KVM's firmware does not take USB devices of this computer. No driver is missing. Gamepads are in the overview, and disk images in Storage & Backups.";

/// One of this computer's, to give to the machine.
pub(super) fn usb_device(device: &Found, stage: &Stage) -> Row {
    let row = Row::device(Sign::None, format!("usb:{}", device.id), pads::name(device)).note(format!("{:04x}:{:04x}", device.vendor, device.product)).switch(matches!(stage, Stage::On | Stage::Busy(true)));
    let never = match device.kind {
        UsbKind::Protected => "Stays here: this computer is used with it.",
        UsbKind::Paced => "Sound and video devices cannot be handed over this way.",
        _ => "",
    };
    match stage {
        _ if !never.is_empty() => row.detail(never).locked(true),
        Stage::Busy(true) => row.detail("Connecting…"),
        Stage::Busy(false) => row.detail("Disconnecting…").locked(true),
        Stage::Failed(why) => Row { warning: why.clone(), ..row },
        Stage::On | Stage::Off => row,
    }
}

pub fn passthrough(host: &Host) -> Vec<Section> {
    let Some(driver) = &host.facts.passthrough else {
        return vec![Section::new("", vec![Row::hint("This machine does not take USB devices.")])];
    };
    let mut state = Vec::new();
    let ready = driver.available && driver.broker_alive;
    // There is nothing to install on a KVM: its firmware can do it or not.
    let never = !ready && host.facts.is_kvm();
    if never {
        state.push(Row::hint(NO_PASSTHROUGH));
    } else if !ready {
        let row = Row::status("USB driver", first(&[&driver.broker_error, &driver.driver_hint, &driver.platform])).detail("Not ready").actions([Action::new("install-driver", "Install driver").strong()]);
        state.push(row);
    }
    let all = host.usb.len();
    let mut rows: Vec<_> = host.usb.iter().map(|(device, stage)| {
        let row = usb_device(device, stage);
        // A tablet can also go with the stream.
        if never && !row.on && device.kind != UsbKind::Tablet { row.locked(true) } else { row }
    }).collect();
    if all > FEW_DEVICES {
        let open = host.remembered("devices") == 1;
        if !open {
            // Not what is on its way, or did not get there.
            let mut few = FEW_DEVICES;
            let mut at = 0;
            rows.retain(|_| {
                let stays = few > 0 || host.usb[at].1 != Stage::Off;
                few = few.saturating_sub(1);
                at += 1;
                stays
            });
        }
        let title = if open { "Show fewer devices".into() } else { format!("Show all {all} devices") };
        rows.push(Row { on: open, ..Row::new(Look::More, "devices", title) });
    }
    if rows.is_empty() {
        rows.push(Row::hint(if usb::SUPPORTED { "No USB devices are plugged into this computer." } else { "This system does not let an app hand over USB devices." }));
    }
    let devices = Section {
        count: match all {
            0 => String::new(),
            1 => "1 device".into(),
            all => format!("{all} devices"),
        },
        actions: if cfg!(windows) { vec![Action { explains: true, ..Action::new("driver-info", "Driver info") }] } else { Vec::new() },
        ..Section::new("This computer", rows)
    };
    vec![Section::new("Machine", state), devices]
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::*;

    use super::*;
    use crate::{host::view::{sections, tests::{host, row}}, ui::HostPage};

    #[test]
    fn a_driver_is_only_offered_where_there_can_be_one() {
        let usb = |id: &str, kind| (Found { id: id.into(), kind, ..Default::default() }, Stage::Off);
        let page = |os: &str, ready: bool| {
            let mut machine = host(os, Vec::new());
            machine.usb = vec![usb("tablet", UsbKind::Tablet), usb("stick", UsbKind::Any)];
            machine.facts.passthrough = Some(PassthroughStatus { available: ready, broker_alive: ready, broker_error: "no USB broker on this device".into(), ..Default::default() });
            sections(&machine, HostPage::Usb)
        };
        let kvm = page("usbridge", false);
        assert!(kvm[0].rows[0].look == Look::Hint && kvm[0].rows[0].actions.is_empty());
        assert!(row(&kvm, "usb:stick").locked && !row(&kvm, "usb:tablet").locked, "a tablet can go with the stream");
        assert_eq!(page("windows", false)[0].rows[0].actions[0].id, "install-driver");
        assert!(!row(&page("windows", false), "usb:stick").locked);
        // Once its firmware can do it.
        assert!(!row(&page("usbridge", true), "usb:stick").locked);
    }

    #[test]
    fn usb_devices_of_this_computer_are_offered() {
        let mut pc = host("windows", Vec::new());
        let usb = |n: u16, kind| Found { id: n.to_string(), name: format!("Device {n}"), vendor: 0x056a, product: n, kind, ..Default::default() };
        pc.usb = vec![(usb(0, UsbKind::Tablet), Stage::Off), (usb(1, UsbKind::Protected), Stage::Off), (usb(2, UsbKind::Any), Stage::Failed("no".into()))];
        let page = |host: &Host| sections(host, HostPage::Usb).remove(0);
        assert!(page(&pc).rows.len() == 1 && page(&pc).rows[0].look == Look::Hint, "a machine that takes none");
        pc.facts.passthrough = Some(usbridge_core::api::types::PassthroughStatus { available: true, broker_alive: true, ..Default::default() });
        let shown = page(&pc);
        assert_eq!((shown.count.as_str(), shown.rows[0].note.as_str(), shown.rows[2].warning.as_str()), ("3 devices", "056a:0000", "no"));
        assert_eq!([0, 1, 2].map(|i| (shown.rows[i].on, shown.rows[i].locked)), [(false, false), (false, true), (false, false)]);
        // The tablet is among the input devices, too.
        let tablet = sections(&pc, HostPage::Overview)[0].rows.pop().unwrap();
        assert_eq!((tablet.id.as_str(), tablet.tags[0].text.as_str()), ("usb:0", "Pro"));
        // One in use is never folded away.
        pc.usb.extend((3..13).map(|n| (usb(n, UsbKind::Any), if n == 12 { Stage::On } else { Stage::Off })));
        let rows = page(&pc).rows;
        assert_eq!((rows.len(), rows[10].on, rows[11].title.as_str()), (12, true, "Show all 13 devices"));
        pc.modes.insert("devices".into(), 1);
        assert_eq!(page(&pc).rows.len(), 14);
    }
}
