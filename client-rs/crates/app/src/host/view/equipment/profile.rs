//! What a KVM passes for: its functions, its make and its monitor.

use usbridge_core::api::types::{EdidPreset, UsbIdentity};


use crate::{
    host::{Facts, Host, devices::{self, Kind, Profile}, view::{Picker, Row, Section, texts}},
    ui::Look,
};

const FULL: &str = "All KVM functions unlocked: HID, USB audio, storage/ISO, network (RNDIS), MTP backups & snapshots.";
const PARTS: [(&str, Kind); 8] = [
    ("Keyboard", Kind::Keyboard), ("Mouse", Kind::Mouse), ("USB Audio", Kind::Sound), ("Mic / MIDI", Kind::Other), ("Storage / ISO", Kind::Drive),
    ("Network (RNDIS)", Kind::Network), ("Backups (MTP)", Kind::Mtp), ("Snapshots", Kind::Mtp),
];

/// The identities offered now, the KVM's own first.
pub fn identity_choices(facts: &Facts) -> (bool, Vec<&UsbIdentity>) {
    let profile = facts.profile();
    let sound = profile == Profile::KeyboardMouseSound || profile == Profile::Full && devices::find(&facts.devices, Kind::Sound).is_some();
    let tablet = profile.relative_mouse().map_or_else(|| devices::find(&facts.devices, Kind::Mouse).is_some_and(|m| !devices::is_relative(m)), |relative| !relative);
    (sound, devices::identities(&facts.identity, sound, tablet))
}

/// The keyboard and mouse the machine sees.
pub(super) fn identity(facts: &Facts) -> Option<Picker> {
    if facts.identity.identities.is_empty() {
        return None;
    }
    let (sound, offered) = identity_choices(facts);
    let chosen = if sound || facts.identity.kbm.is_empty() { &facts.identity.audio } else { &facts.identity.kbm };
    let options = std::iter::once("USBridge".to_owned()).chain(offered.iter().map(|i| i.label.clone())).collect();
    Some(Picker { id: "identity".into(), options, choice: offered.iter().position(|i| i.id == *chosen).map_or(0, |i| i + 1), locked: false })
}

/// The monitor the machine sees.
pub(super) fn edid(facts: &Facts) -> Option<Picker> {
    let edid = &facts.edid;
    if !edid.supported || edid.presets.is_empty() {
        // Its place stays, so that nobody looks for it.
        return facts.is_kvm().then(|| Picker { id: "edid".into(), options: texts(&["EDID not available"]), choice: 0, locked: true });
    }
    let current = if edid.writing { &edid.pending } else { &edid.selected };
    let choice = edid.presets.iter().position(|p| p.id == *current).unwrap_or(0);
    Some(Picker { id: "edid".into(), options: edid.presets.iter().map(preset_name).collect(), choice, locked: edid.writing })
}

pub fn preset_name(preset: &EdidPreset) -> String {
    let mut name = preset.label.clone();
    if preset.max_hz >= 120 {
        name += &format!(" · {}Hz", preset.max_hz);
    } else if !preset.max_res.is_empty() {
        name += &format!(" · {}", preset.max_res);
    }
    if preset.audio {
        name += " · Audio";
    }
    name
}

fn parts(profile: Profile) -> Row {
    PARTS.into_iter().fold(Row::new(Look::Pills, "", ""), |row, (name, kind)| row.tag(name, profile.allows(kind)))
}

fn emulation(on: bool) -> Row {
    Row { detail: "Anti-Cheat".into(), ..Row::new(Look::Segments, "emulation", "Profile").options(texts(&["Full", "High Emulate"]), usize::from(on)) }
}

/// The same for a machine without a KVM.
fn profile_of_a_kvm() -> Vec<Section> {
    let example = |title: &str, value: &str| Row::choice("", title, texts(&[value]), 0).example();
    vec![
        Section::new("", vec![Row::offer()]),
        Section::new("Anti-cheat friendly", vec![
            Row::hint("Games with kernel-level anti-cheat often block streaming programs and virtual input drivers. A KVM needs neither: it is connected by cable, and the machine sees an ordinary monitor, keyboard and mouse."),
            Row::hint("Its device profile decides what exactly the machine sees: every function, or only a keyboard and a mouse of a known make."),
        ]),
        Section::new("Device profile", vec![Row { id: String::new(), ..emulation(false) }.example(), Row::hint(FULL).example(), parts(Profile::Full).example()]),
        Section::new("", vec![example("USB ID", "Perixx PERIPAD-504 (PTP)"), example("Monitor EDID", "ASUS VG259QM · 240Hz")]),
    ]
}

pub fn profile(host: &Host) -> Vec<Section> {
    let facts = &host.facts;
    if !facts.is_kvm() {
        return profile_of_a_kvm();
    }
    let current = facts.profile();
    let known = !facts.identity.identities.is_empty();
    // Looking at the other profiles changes nothing yet.
    let emulates = current != Profile::Full || host.remembered("emulation") == 1;
    let shown = if emulates && current == Profile::Full { Profile::KeyboardMouse } else { current };

    let mut mode = Vec::new();
    if known {
        mode.push(emulation(emulates));
        mode.push(Row::hint(if emulates {
            "Anti-cheat friendly profile: reduced USB footprint. Storage/ISO, network (RNDIS), MTP backups & snapshots are locked."
        } else {
            FULL
        }));
        mode.push(parts(shown));
    }

    let setting = |title: &str, picker: Picker| Row::choice(picker.id, title, picker.options, picker.choice).locked(picker.locked);
    let mut appears: Vec<_> = identity(facts).map(|p| setting("USB ID", p)).into_iter().collect();
    if let Some(picker) = edid(facts) {
        let detail = if facts.edid.writing {
            format!("Writing, {}%. Leave the KVM connected.", facts.edid.progress)
        } else if !facts.edid.supported {
            "This KVM says it cannot change the monitor that the machine sees. That depends on its firmware and its capture card.".into()
        } else {
            facts.edid.error.clone()
        };
        appears.push(setting("Monitor EDID", picker).detail(detail));
    }

    let about = |p: Profile| match p {
        Profile::Full => ("", "", ""),
        Profile::KeyboardMouse => ("Keyboard + Touchpad", "Capture (relative) mouse + keyboard only. Pure composite HID — no USB audio, disks, network, or MTP.", "Keyboard · Mouse (Capture) · Video"),
        Profile::Tablet => ("Tablet / Digitizer", "Absolute pointer (HID Digitizer / PTP) + keyboard only. Pure HID — no USB audio, disks, network, or MTP.", "Keyboard · Mouse (Absolute) · Video"),
        Profile::KeyboardMouseSound => ("Keyboard + Mouse + Audio", "Mouse + keyboard + USB audio, like a composite wireless dongle. No disks, network, or MTP.", "Keyboard · Mouse (Absolute / Capture) · USB Audio · Video"),
    };
    let profiles = Profile::ALL.into_iter().filter(|p| known && emulates && *p != Profile::Full).map(|p| {
        let (title, note, parts) = about(p);
        Row { on: p == current, ..Row::new(Look::Card, format!("profile:{}", p.id()), title).note(note).detail(parts) }
    }).collect();

    let warning = known.then(|| Row {
        on: true,
        ..Row::hint("macOS (Apple Silicon): switching USB IDs while away triggers the “Allow accessory to connect?” prompt, which cannot be clicked remotely. Disable it first in System Settings → Privacy & Security → Allow accessories to connect → Always.")
    });
    vec![Section::new("", mode), Section::new("", appears), Section::new("Emulation Profiles", profiles), Section::new("", warning.into_iter().collect())]
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::*;

    use super::*;
    use crate::{host::view::{sections, tests::{host, row}}, ui::HostPage};

    #[test]
    fn a_kvm_without_edid_says_so() {
        let mut kvm = host("usbridge", Vec::new());
        let picker = sections(&kvm, HostPage::Overview)[1].picker.clone().unwrap();
        assert!(picker.locked && picker.options == ["EDID not available"]);
        let page = sections(&kvm, HostPage::Profile);
        assert!(row(&page, "edid").locked && !row(&page, "edid").detail.is_empty());
        kvm.facts.edid = EdidStatus { supported: true, presets: vec![EdidPreset { id: "a".into(), ..Default::default() }], ..Default::default() };
        let page = sections(&kvm, HostPage::Profile);
        assert!(!row(&page, "edid").locked && row(&page, "edid").detail.is_empty());
    }

    #[test]
    fn the_other_profiles_can_be_looked_at_first() {
        let mut kvm = host("USBridge", Vec::new());
        kvm.facts.identity.identities = vec![UsbIdentity { id: "a".into(), label: "A".into(), ..Default::default() }];
        let titles = |host: &Host| sections(host, HostPage::Profile).into_iter().map(|s| s.title).collect::<Vec<_>>();
        assert!(!titles(&kvm).contains(&"Emulation Profiles".to_owned()));
        kvm.modes.insert("emulation".into(), 1);
        assert!(titles(&kvm).contains(&"Emulation Profiles".to_owned()));
        assert!(!row(&sections(&kvm, HostPage::Profile), "profile:high_emulate_tablet").on);
    }
}
