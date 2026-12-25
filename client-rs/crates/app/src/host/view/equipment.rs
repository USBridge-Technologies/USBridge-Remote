//! What the machine is given: input, picture, sound, network, storage, and
//! what a KVM passes for.

use usbridge_core::api::types::{EdidPreset, SystemDevice, UsbIdentity};

use super::{Action, Picker, Row, Section, endpoints, first, size, texts};
use crate::{
    host::{Facts, Host, devices::{self, Kind, Profile}},
    session::choices::is_virtual,
    ui::{Look, Sign},
};

pub const SOUND_VERSIONS: [&str; 2] = ["uac1", "uac2"];
pub const DRIVE_MODES: [&str; 2] = ["disk", "cdrom"];
/// The last only on a KVM that has a setup network.
const NETWORK_MODES: [(&str, &str); 5] =
    [("auto", "Automatic"), ("wifirouter", "Share Wi-Fi"), ("etherouter", "Share Ethernet"), ("etherbridge", "Bridge Ethernet"), ("usbsetup", "Setup network")];
/// Above this only the output in use is shown at first.
const FEW_OUTPUTS: usize = 3;

pub fn network_mode(index: usize) -> &'static str {
    NETWORK_MODES[index.min(NETWORK_MODES.len() - 1)].0
}

/// What a monitor's menu can do. The path says which one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorAct {
    StreamSettings,
    Enable(bool),
    MakeMain,
    VirtualMain(bool),
    Remove,
}

pub fn monitor_menu(monitor: &SystemDevice) -> Vec<(MonitorAct, &'static str)> {
    let mut menu = vec![(MonitorAct::StreamSettings, "Stream settings")];
    if !monitor.monitor_id.is_empty() {
        if let Some(on) = monitor.enabled {
            menu.push((MonitorAct::Enable(!on), if on { "Turn off" } else { "Turn on" }));
        }
        if monitor.monitor_primary == Some(false) {
            menu.push((MonitorAct::MakeMain, "Make main display"));
        }
    }
    if is_virtual(&monitor.path) {
        // One that is a monitor of the system has the entry above.
        if let (Some(main), None) = (monitor.primary, monitor.monitor_primary) {
            menu.push((MonitorAct::VirtualMain(!main), if main { "No longer main display" } else { "Make main display" }));
        }
        menu.push((MonitorAct::Remove, "Remove"));
    }
    menu
}

/// Why a device cannot be switched on, if it cannot.
fn refusal(facts: &Facts, kind: Kind, cost: &str) -> Option<String> {
    if !facts.is_kvm() {
        return None;
    }
    if !facts.profile().allows(kind) {
        return Some("Not part of the current device profile.".into());
    }
    let (cost, free) = devices::lacking(&facts.devices, cost, if kind == Kind::Sound { "usbaudio" } else { "" })?;
    Some(format!("Needs {} of the KVM's USB port, {} free. Turn another device off first.", devices::endpoints(&cost), devices::endpoints(&free)))
}

/// `row` with what it takes of the USB port, and locked with the reason when
/// it cannot be had. What is on can always go off.
fn guarded(facts: &Facts, mut row: Row, kind: Kind, cost: &str) -> Row {
    // Images come and go; saying it of each would only be noise.
    if kind != Kind::Drive && let Some(cost) = facts.devices.usb_endpoints.as_ref().and_then(|port| port.costs.get(cost)) {
        let on = row.on;
        row = row.tag(endpoints(cost), on);
    }
    match refusal(facts, kind, cost).filter(|_| !row.on) {
        Some(reason) => Row { warning: reason, locked: true, ..row },
        None => row,
    }
}

pub(super) fn overview(host: &Host) -> Vec<Section> {
    let facts = &host.facts;
    vec![
        Section { picker: identity(facts), ..Section::new("HID & Input Hub", input(host)) },
        Section {
            picker: edid(facts),
            actions: if facts.video.virtual_display_supported { vec![Action::new("add-display", "Add").strong()] } else { Vec::new() },
            ..Section::new("Video Pipe & EDID", screens(facts))
        },
        Section { folds: true, ..Section::new("Audio Pipeline", sound(host)) },
        Section::new("Network", lan(host)),
    ]
}

fn input(host: &Host) -> Vec<Row> {
    let facts = &host.facts;
    let on = |kind| devices::find(&facts.devices, kind);
    let keyboard = guarded(facts, Row::device(Sign::Keyboard, "keyboard", "Keyboard").switch(on(Kind::Keyboard).is_some()), Kind::Keyboard, "keyboard");
    let mouse = on(Kind::Mouse);
    let relative = mouse.map_or_else(|| host.remembered("mouse") == 1, devices::is_relative);
    let row = guarded(facts, Row::device(Sign::Mouse, "mouse", "Mouse").switch(mouse.is_some()), Kind::Mouse, if relative { "mouse_relative" } else { "mouse_absolute" });
    let free = facts.is_kvm() && facts.profile().relative_mouse().is_none();
    vec![keyboard, if free { row.options(texts(&["Absolute", "Relative"]), usize::from(relative)) } else { row }]
}

fn screens(facts: &Facts) -> Vec<Row> {
    let several = facts.monitors.len() > 1;
    let row = |m: &SystemDevice| {
        let used = m.path == facts.video.device;
        let made = is_virtual(&m.path);
        let title = if made { "Virtual" } else { first(&[&m.name, &m.description, &m.path]) };
        let note = if made { first(&[&m.name, &m.path]) } else { first(&[&m.path, &m.description]) };
        let mut row = Row::device(Sign::None, format!("monitor:{}", m.path), title).note(if note == title { "" } else { note }).radio(used);
        if m.enabled == Some(false) {
            row = row.tag("Off", false);
        } else if m.monitor_primary.or(m.primary) == Some(true) {
            row = row.tag("Main", true);
        }
        row.menu(monitor_menu(m).into_iter().map(|(_, text)| text.to_owned()).collect()).locked(!used && (!several || !m.connected))
    };
    facts.monitors.iter().map(row).collect()
}

fn sound(host: &Host) -> Vec<Row> {
    let facts = &host.facts;
    let card = devices::find(&facts.devices, Kind::Sound);
    let mut rows: Vec<_> = facts.outputs.iter().map(|o| {
        let used = card.is_none() && facts.output.streaming && (o.path == facts.output.device_path || !o.name.is_empty() && o.name == facts.output.device_name);
        let title = first(&[&o.description, &o.name, &o.path]);
        Row::device(Sign::Sound, format!("audio:{}", o.path), title).note(if o.path == title { "" } else { &o.path }).radio(used)
    }).collect();
    let all = rows.len();
    if all > FEW_OUTPUTS {
        let open = host.remembered("outputs") == 1;
        if !open {
            let used = rows.iter().position(|r| r.on).unwrap_or(0);
            rows = vec![rows.swap_remove(used)];
        }
        let title = if open { "Show fewer outputs".into() } else { format!("Show all {all} outputs") };
        rows.push(Row { on: open, ..Row::new(Look::More, "outputs", title) });
    }
    if facts.is_kvm() {
        let version = card.and_then(|d| SOUND_VERSIONS.iter().position(|v| *v == devices::variant(d))).unwrap_or_else(|| host.remembered("usbaudio"));
        let row = Row::device(Sign::Sound, "usbaudio", "USB Audio Codec").radio(card.is_some()).options(texts(&["UAC1", "UAC2"]), version);
        rows.push(guarded(facts, row, Kind::Sound, if version == 1 { "usbaudio_uac2" } else { "usbaudio_uac1" }));
    }
    rows
}

fn lan(host: &Host) -> Vec<Row> {
    let facts = &host.facts;
    if !facts.is_kvm() {
        return Vec::new();
    }
    let card = devices::find(&facts.devices, Kind::Network);
    let offered = if facts.devices.setup_network { &NETWORK_MODES[..] } else { &NETWORK_MODES[..4] };
    let mode = card.and_then(|d| offered.iter().position(|(id, _)| *id == devices::variant(d))).unwrap_or_else(|| host.remembered("network"));
    let row = Row::device(Sign::Network, "network", "Network Card").tag("RNDIS", false).switch(card.is_some()).options(offered.iter().map(|(_, name)| (*name).to_owned()).collect(), mode);
    vec![guarded(facts, row, Kind::Network, if network_mode(mode) == "usbsetup" { "setup_net" } else { "rndis" })]
}

pub(super) fn passthrough(facts: &Facts) -> Vec<Section> {
    let mut rows = Vec::new();
    if let Some(driver) = &facts.passthrough {
        let ready = driver.available && driver.broker_alive;
        let mut row = Row::status("USB driver", first(&[&driver.broker_error, &driver.driver_hint, &driver.platform])).detail(if ready { "Ready" } else { "Not ready" });
        row.on = ready;
        rows.push(if ready { row } else { row.actions([Action::new("install-driver", "Install driver").strong()]) });
    }
    rows.push(Row { on: true, ..Row::hint("Handing this device's own USB devices to the machine is not part of this version yet.") });
    vec![Section::new("", rows)]
}

/// What a KVM would have here, on a machine without one.
const NO_IMAGES: &str = "Virtual disks will appear here: the USB sticks and CD-ROMs that the KVM makes of image files.";
const NO_BACKUPS: &str = "The backup flash drive will appear here. What is copied to it is kept in immutable snapshots.";

fn storage_of_a_kvm() -> Vec<Section> {
    vec![
        Section::new("", vec![Row::offer(), Row::hint("Boot the machine from an image, reinstall its system, or give it a backup folder, all over its USB port.")]),
        Section::new("Virtual Mass Storage & ISO Media", vec![Row::hint(NO_IMAGES)]),
        Section::new("Backups", vec![Row::hint(NO_BACKUPS)]),
    ]
}

pub(super) fn storage(host: &Host) -> Vec<Section> {
    let facts = &host.facts;
    if !facts.is_kvm() {
        return storage_of_a_kvm();
    }
    let (mut images, mut backups) = (Vec::new(), Vec::new());
    for file in &facts.drives {
        let shared = file.source_type == "mtp";
        let wanted = if shared { Kind::Mtp } else { Kind::Drive };
        let device = devices::connected(&facts.devices).find(|d| devices::kind(d) == wanted && d.name == file.name);
        let human = if file.size_human.is_empty() { size(file.size) } else { file.size_human.clone() };
        if shared {
            let count = facts.snapshots.len();
            let note = if file.name == "data" { format!("{count} snapshot{}", if count == 1 { "" } else { "s" }) } else { human };
            let row = Row::device(Sign::Folder, format!("mtp:{}", file.name), if file.name == "data" { "Backup Flash" } else { &file.name }).note(note).switch(device.is_some());
            backups.push(guarded(facts, row, wanted, "mtp"));
            continue;
        }
        let id = format!("drive:{}", file.name);
        let by_name = usize::from(file.name.to_lowercase().ends_with(".iso"));
        let mode = device.and_then(|d| DRIVE_MODES.iter().position(|m| *m == d.drive_mode)).or_else(|| host.modes.get(&id).copied()).unwrap_or(by_name);
        let (sign, shape) = if mode == 1 { (Sign::Disc, "CD-ROM") } else { (Sign::Stick, "USB Stick") };
        let row = Row::device(sign, id, &file.name).note(format!("{human} · {shape}")).switch(device.is_some()).options(texts(&["USB Stick", "CD-ROM"]), mode);
        let row = if device.is_none() { row.menu(texts(&["Delete…"])) } else { row };
        images.push(guarded(facts, row, wanted, "drive"));
    }
    if images.is_empty() {
        images.push(Row::hint(NO_IMAGES));
    }
    if backups.is_empty() {
        backups.push(Row::hint(NO_BACKUPS));
    }
    let card = &facts.card;
    let usage = (card.mounted && card.total_bytes > 0).then(|| (card.used_bytes as f32 * 100.0 / card.total_bytes as f32, share_of(card.used_bytes, card.total_bytes)));
    vec![Section::new("Virtual Mass Storage & ISO Media", images), Section { usage, ..Section::new("Backups", backups) }]
}

/// "0.1 / 2.9 GB"
fn share_of(used: u64, all: u64) -> String {
    let (part, whole) = (size(used), size(all));
    match (part.split_once(' '), whole.split_once(' ')) {
        (Some((number, unit)), Some((_, same))) if unit == same => format!("{number} / {whole}"),
        _ => format!("{part} / {whole}"),
    }
}

pub(super) fn snapshots(facts: &Facts) -> Vec<Section> {
    let rows: Vec<_> = facts.snapshots.iter().map(|s| {
        let on = s.connected || devices::connected(&facts.devices).any(|d| devices::kind(d) == Kind::Mtp && d.name == s.name);
        let note = format!("{} · {} files", if s.size_human.is_empty() { size(s.size) } else { s.size_human.clone() }, s.files_count);
        let row = Row::device(Sign::History, format!("mtp:{}", s.name), first(&[&s.date, &s.name])).note(note).switch(on);
        let row = if s.is_latest { row.tag("Latest", true) } else { row };
        // It takes the place of whatever is shared now, and so no more of the port.
        guarded(facts, row, Kind::Mtp, "")
    }).collect();
    if rows.is_empty() {
        return Vec::new();
    }
    let count = rows.len().to_string();
    let about = Row::hint("Earlier states of the backup folder. The machine sees one at a time, as a media device.");
    vec![Section { count, ..Section::new("Backup folder", [vec![about], rows].concat()) }]
}

/// The identities offered now, the KVM's own first.
pub fn identity_choices(facts: &Facts) -> (bool, Vec<&UsbIdentity>) {
    let profile = facts.profile();
    let sound = profile == Profile::KeyboardMouseSound || profile == Profile::Full && devices::find(&facts.devices, Kind::Sound).is_some();
    let tablet = profile.relative_mouse().map_or_else(|| devices::find(&facts.devices, Kind::Mouse).is_some_and(|m| !devices::is_relative(m)), |relative| !relative);
    (sound, devices::identities(&facts.identity, sound, tablet))
}

/// The keyboard and mouse the machine sees.
fn identity(facts: &Facts) -> Option<Picker> {
    if facts.identity.identities.is_empty() {
        return None;
    }
    let (sound, offered) = identity_choices(facts);
    let chosen = if sound || facts.identity.kbm.is_empty() { &facts.identity.audio } else { &facts.identity.kbm };
    let options = std::iter::once("USBridge".to_owned()).chain(offered.iter().map(|i| i.label.clone())).collect();
    Some(Picker { id: "identity".into(), options, choice: offered.iter().position(|i| i.id == *chosen).map_or(0, |i| i + 1), locked: false })
}

/// The monitor the machine sees.
fn edid(facts: &Facts) -> Option<Picker> {
    let edid = &facts.edid;
    if !edid.supported || edid.presets.is_empty() {
        return None;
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

const FULL: &str = "All KVM functions unlocked: HID, USB audio, storage/ISO, network (RNDIS), MTP backups & snapshots.";
const PARTS: [(&str, Kind); 8] = [
    ("Keyboard", Kind::Keyboard), ("Mouse", Kind::Mouse), ("USB Audio", Kind::Sound), ("Mic / MIDI", Kind::Other), ("Storage / ISO", Kind::Drive),
    ("Network (RNDIS)", Kind::Network), ("Backups (MTP)", Kind::Mtp), ("Snapshots", Kind::Mtp),
];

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

pub(super) fn profile(host: &Host) -> Vec<Section> {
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
        let detail = if facts.edid.writing { format!("Writing, {}%. Leave the KVM connected.", facts.edid.progress) } else { facts.edid.error.clone() };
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

pub(super) fn function_name(kind: &str) -> &str {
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

    use super::{super::{sections, tests::{device, host, row}}, *};
    use crate::ui::HostPage;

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
    }

    #[test]
    fn many_outputs_are_folded_to_the_one_in_use() {
        let mut pc = host("linux", Vec::new());
        pc.facts.outputs = ["a", "b", "c", "d"].map(|p| SystemDevice { path: p.into(), ..Default::default() }).into();
        (pc.facts.output.streaming, pc.facts.output.device_path) = (true, "c".into());
        let ids = |host: &Host| sections(host, HostPage::Overview)[1].rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&pc), ["audio:c", "outputs"]);
        pc.modes.insert("outputs".into(), 1);
        assert_eq!(ids(&pc).len(), 5);
    }

    #[test]
    fn images_keep_the_way_they_were_connected() {
        let mut kvm = host("USBridge", vec![Device { drive_mode: "disk".into(), ..device("local", "a.iso") }]);
        let file = |name: &str, kind: &str| Drive { name: name.into(), source_type: kind.into(), size: 3 << 30, ..Default::default() };
        kvm.facts.drives = vec![file("a.iso", "images"), file("b.iso", "images"), file("c.img", "images"), file("data", "mtp")];
        kvm.modes.insert("drive:c.img".into(), 1);
        let page = sections(&kvm, HostPage::Storage);
        let modes = ["a.iso", "b.iso", "c.img"].map(|n| row(&page, &format!("drive:{n}")).choice);
        assert_eq!(modes, [0, 1, 1], "as connected, by its name, as chosen");
        assert!(row(&page, "drive:a.iso").on && row(&page, "drive:a.iso").menu.is_empty(), "one in use cannot be deleted");
        assert_eq!((row(&page, "mtp:data").title.as_str(), row(&page, "drive:b.iso").note.as_str()), ("Backup Flash", "3.0 GB · CD-ROM"));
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

    #[test]
    fn a_monitor_offers_what_it_can_do() {
        let acts = |m: &SystemDevice| monitor_menu(m).iter().map(|(act, _)| *act).collect::<Vec<_>>();
        let real = SystemDevice { path: "x".into(), monitor_id: "1".into(), enabled: Some(true), monitor_primary: Some(true), ..Default::default() };
        assert_eq!(acts(&real), [MonitorAct::StreamSettings, MonitorAct::Enable(false)]);
        let made = SystemDevice { path: "virtual:1x1@60".into(), primary: Some(false), ..Default::default() };
        assert_eq!(acts(&made), [MonitorAct::StreamSettings, MonitorAct::VirtualMain(true), MonitorAct::Remove]);
    }
}
