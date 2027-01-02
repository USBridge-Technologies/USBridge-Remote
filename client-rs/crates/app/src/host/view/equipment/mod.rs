//! What the machine is given: input, picture, sound, network, storage, and
//! what a KVM passes for.

mod input;
mod network;
mod port;
mod profile;
mod screens;
mod snapshots;
mod sound;
mod storage;
mod uplinks;
mod usb_devices;


pub use self::{
    network::{network_mode, network_modes},
    port::function_name,
    profile::{identity_choices, preset_name, profile},
    screens::{MonitorAct, monitor_menu},
    snapshots::snapshots,
    sound::SOUND_VERSIONS,
    storage::{DRIVE_MODES, storage},
    usb_devices::passthrough,
};
use crate::host::{Host, view::{Action, Section}};

pub(super) fn overview(host: &Host) -> Vec<Section> {
    let facts = &host.facts;
    vec![
        Section { picker: profile::identity(facts), ..Section::new("HID & Input Hub", input::input(host)) },
        Section {
            picker: profile::edid(facts),
            actions: if facts.video.virtual_display_supported { vec![Action::new("add-display", "Add").strong()] } else { Vec::new() },
            ..Section::new("Video Pipe & EDID", screens::screens(facts))
        },
        Section { folds: true, ..Section::new("Audio Pipeline", sound::sound(host)) },
        Section::new("Network", network::lan(host)),
    ]
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::*;

    use crate::{host::view::{sections, tests::{device, host, row}}, ui::{HostPage, Look}};

    #[test]
    fn a_computer_has_no_equipment_of_a_kvm() {
        let mut pc = host("windows", vec![device("keyboard", ""), device("absolute", "")]);
        pc.facts.monitors = vec![SystemDevice { name: "Dell".into(), path: "a".into(), connected: true, ..Default::default() }];
        (pc.facts.video.device, pc.facts.video.virtual_display_supported) = ("a".into(), true);
        let page = sections(&pc, HostPage::Overview);
        assert_eq!(page.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["HID & Input Hub", "Video Pipe & EDID"]);
        assert!(page[0].picker.is_none() && page[1].actions[0].id == "add-display");
        assert!(row(&page, "keyboard").on && row(&page, "mouse").on && row(&page, "mouse").options.is_empty());
        assert!(row(&page, "monitor:a").on && !row(&page, "monitor:a").locked);
        pc.facts.monitors.push(SystemDevice { name: "Virtual Display (1920x1080@60)".into(), path: "virtual:1920x1080@60".into(), connected: true, ..Default::default() });
        let page = sections(&pc, HostPage::Overview);
        let named: Vec<_> = page[1].rows.iter().map(|r| (r.title.as_str(), r.note.as_str())).collect();
        assert_eq!(named, [("Physical", "Dell (1)"), ("Virtual", "1920×1080@60 (2)")]);
    }

    #[test]
    fn a_computer_sees_what_a_kvm_would_have() {
        let pc = host("windows", Vec::new());
        for page in [HostPage::Storage, HostPage::Profile] {
            let page = sections(&pc, page);
            assert_eq!(page[0].rows[0].look, Look::Offer);
            let rows: Vec<_> = page.iter().flat_map(|s| &s.rows).collect();
            assert!(rows.iter().all(|r| r.id.is_empty() && (r.example || matches!(r.look, Look::Offer | Look::Hint))));
        }
        for section in &sections(&pc, HostPage::Storage)[1..] {
            assert!(section.rows.len() == 1 && section.rows[0].look == Look::Hint, "{} says what will be there", section.title);
        }
    }
}
