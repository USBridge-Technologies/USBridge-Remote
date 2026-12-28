//! What the machine is given: input, picture, sound, network, storage, and
//! what a KVM passes for.

use usbridge_core::api::types::{EdidPreset, EndpointCount, SystemDevice, UsbIdentity};
use usbridge_stream::uplink::Takes;
use usbridge_usb::{Found, Kind as UsbKind};

use super::{Action, Entry, Picker, Row, Section, first, size, texts};
use crate::{
    host::{Facts, Host, Stage, devices::{self, Kind, Profile}},
    session::{choices::is_virtual, images, pads, uplink, usb},
    ui::{Look, Sign, SnapshotRow},
};

pub const SOUND_VERSIONS: [&str; 2] = ["uac1", "uac2"];
pub const DRIVE_MODES: [&str; 2] = ["disk", "cdrom"];
/// The last only on a KVM that has a setup network.
const NETWORK_MODES: [(&str, &str); 5] =
    [("auto", "Automatic"), ("wifirouter", "Share Wi-Fi"), ("etherouter", "Share Ethernet"), ("etherbridge", "Bridge Ethernet"), ("usbsetup", "Setup network")];
/// Above this only the output in use is shown at first.
const FEW_OUTPUTS: usize = 3;
const FEW_DEVICES: usize = 10;

/// The ways a KVM offers, each with its name.
pub fn network_modes(info: &usbridge_core::api::types::DeviceInfo) -> &'static [(&'static str, &'static str)] {
    if info.setup_network { &NETWORK_MODES } else { &NETWORK_MODES[..4] }
}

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

pub fn monitor_menu(monitor: &SystemDevice) -> Vec<(MonitorAct, Entry)> {
    let switch = |text, on, locked| Entry { switch: Some(on), locked, ..Entry::new(text) };
    let mut menu = vec![(MonitorAct::StreamSettings, Entry { sign: Sign::Video, ..Entry::new("Video settings") })];
    if !monitor.monitor_id.is_empty() {
        if let Some(on) = monitor.enabled {
            menu.push((MonitorAct::Enable(!on), switch("Enable display", on, false)));
        }
        if let Some(main) = monitor.monitor_primary {
            // One display is always the main one: another has to take over.
            menu.push((MonitorAct::MakeMain, switch("Main display", main, main || monitor.enabled == Some(false))));
        }
    }
    if is_virtual(&monitor.path) {
        // One that is a monitor of the system has the entry above.
        if let (Some(main), None) = (monitor.primary, monitor.monitor_primary) {
            menu.push((MonitorAct::VirtualMain(!main), switch("Main display", main, false)));
        }
        menu.push((MonitorAct::Remove, Entry { sign: Sign::Bin, ..Entry::new("Remove").danger() }));
    }
    menu
}

/// Why a device cannot be switched on, if it cannot.
fn refusal(facts: &Facts, kind: Kind, cost: Option<&EndpointCount>, replaces: &str) -> Option<String> {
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
fn guarded(facts: &Facts, row: Row, kind: Kind, cost: &str) -> Row {
    limited(facts, row, kind, devices::cost(&facts.devices, cost), if kind == Kind::Sound { "usbaudio" } else { "" })
}

/// `replaces` is what on the port makes room for it.
fn limited(facts: &Facts, mut row: Row, kind: Kind, cost: Option<EndpointCount>, replaces: &str) -> Row {
    // Images come and go; saying it of each would only be noise.
    if kind != Kind::Drive && let Some(cost) = &cost {
        row = row.takes(cost);
    }
    match refusal(facts, kind, cost.as_ref(), replaces).filter(|_| !row.on) {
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
    let mut rows = vec![keyboard, if free { row.options(texts(&["Absolute", "Relative"]), usize::from(relative)) } else { row }];
    rows.extend(gamepads(host));
    rows.extend(host.usb.iter().filter(|(d, _)| d.kind == UsbKind::Tablet).map(|(device, stage)| Row { sign: Sign::Pen, ..usb_device(device, stage) }.tag("Pro", false)));
    rows
}

/// One of this computer's, to give to the machine.
fn usb_device(device: &Found, stage: &Stage) -> Row {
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

fn screens(facts: &Facts) -> Vec<Row> {
    let several = facts.monitors.len() > 1;
    let row = |(i, m): (usize, &SystemDevice)| {
        let used = m.path == facts.video.device;
        let (title, name) = match m.path.strip_prefix("virtual:") {
            Some(size) => ("Virtual", size.replace('x', "×")),
            None => ("Physical", first(&[&m.name, &m.description, &m.path]).to_owned()),
        };
        // The number tells two of the same make apart.
        let mut row = Row::device(Sign::None, format!("monitor:{}", m.path), title).note(format!("{name} ({})", i + 1)).radio(used);
        if m.enabled == Some(false) {
            row = row.tag("Off", false);
        } else if m.monitor_primary.or(m.primary) == Some(true) {
            row = row.tag("Main", true);
        }
        row.menu(monitor_menu(m).into_iter().map(|(_, entry)| entry).collect::<Vec<_>>()).locked(!used && (!several || !m.connected))
    };
    facts.monitors.iter().enumerate().map(row).collect()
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
    rows.extend(uplinks(host));
    rows
}

/// The devices of this computer that the machine may be given.
fn uplinks(host: &Host) -> Vec<Row> {
    let (facts, here) = (&host.facts, &host.here);
    let row = |sign, key: &str, title: String, needs: Takes| {
        let refusal = here.refusal(needs, facts.is_kvm());
        let row = Row::device(sign, format!("uplink:{key}"), title).switch(here.on.contains(key) && refusal.is_none());
        match refusal {
            Some(reason) => Row { warning: reason.into(), locked: true, ..row },
            None => limited(facts, row, uplink::kind(needs), devices::uplink_cost(&facts.devices, needs), ""),
        }
    };
    let (microphones, chosen) = here.microphones();
    let mut rows = Vec::new();
    if here.supported.contains(Takes::MICROPHONE) {
        rows.push(row(Sign::Mic, uplink::MICROPHONE, "Microphone → remote PC".into(), Takes::MICROPHONE).options(microphones, chosen));
    }
    rows.extend(here.inputs.midi.iter().map(|i| row(Sign::Music, &format!("{}{}", uplink::MIDI, i.id), format!("MIDI → remote PC: {}", i.name), Takes::MIDI)));
    rows.extend(here.inputs.cameras.iter().map(|i| row(Sign::Video, &format!("{}{}", uplink::CAMERA, i.id), format!("Camera → remote PC: {}", i.name), Takes::CAMERA)));
    rows
}

fn lan(host: &Host) -> Vec<Row> {
    let facts = &host.facts;
    if !facts.is_kvm() {
        return Vec::new();
    }
    let card = devices::find(&facts.devices, Kind::Network);
    let offered = network_modes(&facts.devices);
    let mode = card.and_then(|d| offered.iter().position(|(id, _)| *id == devices::variant(d))).unwrap_or_else(|| host.remembered("network"));
    let row = Row::device(Sign::Network, "network", "Network Card").tag("RNDIS", false).switch(card.is_some()).options(offered.iter().map(|(_, name)| (*name).to_owned()).collect(), mode);
    vec![guarded(facts, row, Kind::Network, if network_mode(mode) == "usbsetup" { "setup_net" } else { "rndis" })]
}

const NO_PASSTHROUGH: &str = "This KVM's firmware does not take USB devices of this computer. No driver is missing. Gamepads are in the overview, and disk images in Storage & Backups.";

pub(super) fn passthrough(host: &Host) -> Vec<Section> {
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

/// What a KVM would have here, on a machine without one.
const NO_IMAGES: &str = "Virtual disks will appear here: the USB sticks and CD-ROMs that the KVM makes of image files.";
const ADD_IMAGES: &str = "Add an .iso or .img file. The KVM makes a USB stick or a CD-ROM of it, for example to install a system.";
const NO_BACKUPS: &str = "The backup flash drive will appear here. What is copied to it is kept in immutable snapshots.";

fn storage_of_a_kvm() -> Vec<Section> {
    vec![
        Section::new("", vec![Row::offer(), Row::hint("Boot the machine from an image, reinstall its system, or give it a backup folder, all over its USB port.")]),
        Section::new("Virtual Mass Storage & ISO Media", vec![Row::hint(NO_IMAGES)]),
        Section::new("Backups", vec![Row::hint(NO_BACKUPS)]),
    ]
}

/// Images of this computer, and those that other clients have connected.
fn images_of_clients(host: &Host) -> Vec<Row> {
    let facts = &host.facts;
    let there = || devices::connected(&facts.devices).filter(|d| images::is_from_client(d));
    let row = |name: &str, note: &str, device: Option<&usbridge_core::api::types::Device>| {
        let id = format!("image:{name}");
        let by_name = usize::from(name.to_lowercase().ends_with(".iso"));
        let mode = device.and_then(|d| DRIVE_MODES.iter().position(|m| *m == d.drive_mode)).or_else(|| host.modes.get(&id).copied()).unwrap_or(by_name);
        let (sign, shape) = if mode == 1 { (Sign::Disc, "CD-ROM") } else { (Sign::Stick, "USB Stick") };
        Row::device(sign, id, name).note(format!("{note} · {shape}")).switch(device.is_some()).options(texts(&["USB Stick", "CD-ROM"]), mode)
    };
    let mut rows: Vec<_> = host.images.iter().map(|image| {
        let device = there().find(|d| d.name == image.name);
        let mut row = row(&image.name, &format!("{} · On this computer", image.size.map_or_else(|| "No file".into(), size)), device);
        row.warning = match (image.size, device) {
            _ if !image.problem.is_empty() => image.problem.clone(),
            (None, _) => "The file is not where it was.".into(),
            (_, Some(_)) if !image.served => "It was not connected by this app as it runs now. Switch it off and on again if the machine cannot read it.".into(),
            _ => String::new(),
        };
        if let Some(copying) = &image.copying {
            let all = image.size.unwrap_or(copying.sent).max(1);
            let share = (copying.sent as f64 * 100.0 / all as f64).min(100.0) as f32;
            row = row.detail(format!("Copying to the KVM: {share:.0}% · {}/s", size(copying.speed))).menu([Entry::new("Stop copying").danger()]);
            row.share = Some(share);
        } else {
            let on_kvm = facts.drives.iter().any(|d| d.name == image.name);
            let copy = Entry { locked: on_kvm || image.size.is_none(), ..Entry::new(if on_kvm { "The KVM has a copy" } else { "Copy to the KVM" }) };
            row = row.menu([copy, Entry { locked: device.is_some(), ..Entry::new("Remove from the list").danger() }]);
        }
        let row = guarded(facts, row, Kind::Drive, "drive");
        if image.size.is_none() && device.is_none() { row.locked(true) } else { row }
    }).collect();
    let others = there().filter(|d| host.images.iter().all(|i| i.name != d.name));
    rows.extend(others.map(|d| row(&d.name, "From another client", Some(d)).options(Vec::new(), 0)));
    rows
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
        let device = devices::connected(&facts.devices).find(|d| devices::kind(d) == wanted && !images::is_from_client(d) && d.name == file.name);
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
        let row = if device.is_none() { row.menu([Entry::new("Delete…").danger()]) } else { row };
        images.push(guarded(facts, row, wanted, "drive"));
    }
    images.extend(images_of_clients(host));
    backups.extend(snapshot(facts));
    let list = if backups.is_empty() { Vec::new() } else { vec![Action::new("snapshots", "Snapshots")] };
    if images.is_empty() {
        images.push(Row::hint(if host.adds_images { ADD_IMAGES } else { NO_IMAGES }));
    }
    if backups.is_empty() {
        backups.push(Row::hint(NO_BACKUPS));
    }
    let card = &facts.card;
    let usage = (card.mounted && card.total_bytes > 0).then(|| (card.used_bytes as f32 * 100.0 / card.total_bytes as f32, share_of(card.used_bytes, card.total_bytes)));
    let add = if host.adds_images { vec![Action::new("add-image", "Add").strong()] } else { Vec::new() };
    vec![Section { actions: add, ..Section::new("Virtual Mass Storage & ISO Media", images) }, Section { usage, actions: list, ..Section::new("Backups", backups) }]
}

/// "0.1 / 2.9 GB"
fn share_of(used: u64, all: u64) -> String {
    let (part, whole) = (size(used), size(all));
    match (part.split_once(' '), whole.split_once(' ')) {
        (Some((number, unit)), Some((_, same))) if unit == same => format!("{number} / {whole}"),
        _ => format!("{part} / {whole}"),
    }
}

/// The snapshot that is mounted, or else the newest.
fn snapshot(facts: &Facts) -> Option<Row> {
    let (rows, _) = snapshots(facts);
    let newest = || rows.iter().find(|s| s.latest).or_else(|| rows.iter().max_by_key(|s| &s.date));
    let shown = rows.iter().find(|s| s.mounted).or_else(newest)?;
    let id = format!("snapshot:{}", shown.name);
    let act = if shown.mounted { Action::new(&id, "Unmount").danger() } else { Action::new(&id, "Mount").strong() };
    let mut row = Row::device(Sign::History, &id, "Snapshot").note(format!("{} · {}", shown.date, shown.files)).actions([act.locked(shown.locked)]);
    row.on = shown.mounted;
    if shown.latest {
        row = row.tag("Latest", false);
    }
    Some(if shown.mounted { row.tag("Mounted", true) } else { row })
}

/// The snapshots, and why none of them can be mounted now.
pub fn snapshots(facts: &Facts) -> (Vec<SnapshotRow>, String) {
    // One takes the place of whatever is shared now, and so no more of the port.
    let refusal = refusal(facts, Kind::Mtp, None, "").unwrap_or_default();
    let rows = facts.snapshots.iter().map(|s| {
        let mounted = s.connected || devices::connected(&facts.devices).any(|d| devices::kind(d) == Kind::Mtp && d.name == s.name);
        SnapshotRow {
            name: s.name.as_str().into(),
            date: first(&[&s.date, &s.name]).into(),
            size: if s.size_human.is_empty() { size(s.size) } else { s.size_human.clone() }.into(),
            files: format!("{} file{}", s.files_count, if s.files_count == 1 { "" } else { "s" }).into(),
            latest: s.is_latest,
            mounted,
            locked: !mounted && !refusal.is_empty(),
        }
    }).collect();
    (rows, refusal)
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

    use usbridge_stream::{pads::Pad, uplink::{Input, Inputs}};

    use super::{super::{sections, tests::{device, host, row}}, *};
    use crate::{session::uplink::Here, ui::HostPage};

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
        // What is off says it in one; what is on has a colour for each way.
        let cost = EndpointCount { input: 2, output: 1 };
        let tags = |on| Row::new(Look::Device, "", "").switch(on).takes(&cost).tags.into_iter().map(|t| (t.text, t.lit, t.outgoing)).collect::<Vec<_>>();
        assert_eq!(tags(false), [("2 IN · 1 OUT".to_owned(), false, false)]);
        assert_eq!(tags(true), [("2 IN".to_owned(), true, false), ("1 OUT".to_owned(), true, true)]);
    }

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

    #[test]
    fn a_machine_is_given_this_computer_s_devices() {
        let input = |id: &str, name: &str| Input { id: id.into(), name: name.into() };
        let mut kvm = host("USBridge", Vec::new());
        assert!(!sections(&kvm, HostPage::Overview).iter().any(|s| s.rows.iter().any(|r| r.id.starts_with("uplink:"))), "not from a system without a capture");
        kvm.here = Here {
            supported: Takes::all(),
            inputs: Inputs { microphones: vec![input("m", "USB Audio Mic")], midi: vec![input("Keys#0", "Keys")], cameras: vec![input("c", "USB Camera")] },
            on: ["mic", "cam:c"].map(String::from).into(),
            ..Default::default()
        };
        let page = sections(&kvm, HostPage::Overview);
        let of = |id: &str| row(&page, id);
        assert_eq!([of("uplink:mic").title, of("uplink:midi:Keys#0").title, of("uplink:cam:c").title], ["Microphone → remote PC", "MIDI → remote PC: Keys", "Camera → remote PC: USB Camera"]);
        assert_eq!((of("uplink:mic").options, of("uplink:mic").choice), (texts(&["Auto", "USB Audio Mic"]), 0));
        assert_eq!([of("uplink:mic").on, of("uplink:midi:Keys#0").on, of("uplink:cam:c").on], [true, false, true]);

        kvm.here.takes = Some(Takes::MICROPHONE);
        let camera = row(&sections(&kvm, HostPage::Overview), "uplink:cam:c");
        assert!(camera.locked && !camera.on && !camera.warning.is_empty(), "it does not claim to send what the machine cannot take");
        kvm.here.takes = None;
        kvm.facts.identity.profile = Profile::KeyboardMouseSound.id().into();
        let page = sections(&kvm, HostPage::Overview);
        assert!(!row(&page, "uplink:mic").locked && row(&page, "uplink:midi:Keys#0").locked);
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
    fn the_mounted_snapshot_or_the_newest_is_below_the_backup_drive() {
        let mut kvm = host("USBridge", vec![]);
        kvm.facts.drives = vec![Drive { name: "data".into(), source_type: "mtp".into(), ..Default::default() }];
        let section = |kvm: &Host| sections(kvm, HostPage::Storage).pop().unwrap();
        let backups = |kvm: &Host| section(kvm).rows;
        assert_eq!(backups(&kvm).iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["mtp:data"], "nothing without snapshots");
        assert_eq!(section(&kvm).actions[0].id, "snapshots");
        let snapshot = |name: &str| Snapshot { name: name.into(), date: name.into(), is_latest: name == "c", ..Default::default() };
        kvm.facts.snapshots = vec![snapshot("a"), snapshot("c"), snapshot("b")];
        let shown = |kvm: &Host| {
            let rows = backups(kvm);
            assert_eq!(rows.len(), 2);
            (rows[1].id.clone(), rows[1].on, rows[1].actions[0].text.clone(), rows[1].actions[0].id == rows[1].id)
        };
        assert_eq!(shown(&kvm), ("snapshot:c".into(), false, "Mount".into(), true));
        kvm.facts.snapshots[0].connected = true;
        assert_eq!(shown(&kvm), ("snapshot:a".into(), true, "Unmount".into(), true));
    }

    #[test]
    fn images_of_this_computer_can_be_given_to_a_kvm() {
        let image = |name: &str, size| images::Shown { name: name.into(), size, ..Default::default() };
        let mut kvm = host("USBridge", vec![Device { name: "a.iso".into(), drive_mode: "cdrom".into(), ..device("nbd", "a.iso") }, device("nbd", "other.img")]);
        assert!(sections(&kvm, HostPage::Storage)[0].actions.is_empty(), "nothing to choose files with");
        kvm.adds_images = true;
        kvm.images = vec![images::Shown { served: true, ..image("a.iso", Some(3 << 30)) }, image("b.img", Some(4 << 30)), image("c.iso", None)];
        kvm.facts.drives = vec![Drive { name: "a.iso".into(), source_type: "images".into(), size: 3 << 30, ..Default::default() }];
        let page = sections(&kvm, HostPage::Storage);
        assert_eq!(page[0].actions[0].id, "add-image");
        assert!(!row(&page, "drive:a.iso").on, "the KVM's own file of that name");
        let used = row(&page, "image:a.iso");
        assert!(used.on && used.warning.is_empty() && used.menu.iter().all(|e| e.locked));
        assert_eq!((row(&page, "image:b.img").note.as_str(), row(&page, "image:b.img").choice), ("4.0 GB · On this computer · USB Stick", 0));
        assert!(row(&page, "image:c.iso").locked && !row(&page, "image:c.iso").warning.is_empty());
        assert!(row(&page, "image:other.img").on && row(&page, "image:other.img").note.starts_with("From another client"));

        kvm.images[1].copying = Some(crate::session::images::Copying { sent: 1 << 30, speed: 30 << 20 });
        kvm.images[0].served = false;
        let page = sections(&kvm, HostPage::Storage);
        assert_eq!((row(&page, "image:b.img").detail.as_str(), row(&page, "image:b.img").menu.len()), ("Copying to the KVM: 25% · 30.0 MB/s", 1));
        assert!(!row(&page, "image:a.iso").warning.is_empty());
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
        assert_eq!(acts(&real), [MonitorAct::StreamSettings, MonitorAct::Enable(false), MonitorAct::MakeMain]);
        let main = &monitor_menu(&real)[2].1;
        assert_eq!((main.switch, main.locked), (Some(true), true), "only another display can take over");
        let made = SystemDevice { path: "virtual:1x1@60".into(), primary: Some(false), ..Default::default() };
        assert_eq!(acts(&made), [MonitorAct::StreamSettings, MonitorAct::VirtualMain(true), MonitorAct::Remove]);
    }
}
