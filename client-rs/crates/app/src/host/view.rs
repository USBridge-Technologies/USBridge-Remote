//! The machine's pages as lists of rows. Every page is drawn by the same
//! component; a row's `id` says what it is about.

use usbridge_core::api::types::{SystemDevice, UsbIdentity};

use super::{Facts, Host, devices::{self, Kind, Profile}};
use crate::{session::choices::is_virtual, ui::{Control, HostPage, Sign}};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub id: String,
    pub sign: Sign,
    pub title: String,
    pub note: String,
    pub badge: String,
    pub control: Control,
    /// The control's text, on a button.
    pub action: String,
    pub on: bool,
    pub locked: bool,
    pub options: Vec<String>,
    pub choice: usize,
    pub menu: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Section {
    pub title: String,
    pub note: String,
    pub rows: Vec<Row>,
}

impl Row {
    fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self { id: id.into(), title: title.into(), ..Default::default() }
    }
    fn text(title: impl Into<String>, note: impl Into<String>) -> Self {
        Self { title: title.into(), note: note.into(), ..Default::default() }
    }
    fn sign(self, sign: Sign) -> Self {
        Self { sign, ..self }
    }
    fn note(self, note: impl Into<String>) -> Self {
        Self { note: note.into(), ..self }
    }
    fn switch(self, on: bool) -> Self {
        Self { control: Control::Switch, on, ..self }
    }
    fn radio(self, on: bool) -> Self {
        Self { control: Control::Radio, on, ..self }
    }
    fn button(self, text: &str) -> Self {
        Self { control: Control::Button, action: text.into(), ..self }
    }
    fn danger(self, text: &str) -> Self {
        Self { control: Control::Danger, action: text.into(), ..self }
    }
    fn options(self, options: Vec<String>, choice: usize) -> Self {
        Self { options, choice, ..self }
    }
    fn menu(self, menu: Vec<String>) -> Self {
        Self { menu, ..self }
    }
    fn locked(self, locked: bool) -> Self {
        Self { locked, ..self }
    }
}

fn section(title: &str, note: &str, rows: Vec<Row>) -> Section {
    Section { title: title.into(), note: note.into(), rows }
}

fn texts(all: &[&str]) -> Vec<String> {
    all.iter().map(|t| (*t).to_owned()).collect()
}

pub const SOUND_VERSIONS: [&str; 2] = ["uac1", "uac2"];
pub const DRIVE_MODES: [&str; 2] = ["disk", "cdrom"];
/// The last only on a KVM that has a setup network.
const NETWORK_MODES: [(&str, &str); 5] =
    [("auto", "Automatic"), ("wifirouter", "Share Wi-Fi"), ("etherouter", "Share Ethernet"), ("etherbridge", "Bridge Ethernet"), ("usbsetup", "Setup network")];

pub fn network_mode(index: usize) -> &'static str {
    NETWORK_MODES[index.min(NETWORK_MODES.len() - 1)].0
}

/// What a monitor's menu can do. The path says which one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorAct {
    Enable(bool),
    MakeMain,
    VirtualMain(bool),
    Remove,
}

pub fn monitor_menu(monitor: &SystemDevice) -> Vec<(MonitorAct, &'static str)> {
    let mut menu = Vec::new();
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

fn first<'a>(texts: &[&'a str]) -> &'a str {
    texts.iter().find(|t| !t.is_empty()).copied().unwrap_or_default()
}

/// Bytes in the unit that fits.
pub fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if value < 1024.0 {
            return if unit == "B" { format!("{bytes} B") } else { format!("{value:.1} {unit}") };
        }
        value /= 1024.0;
    }
    format!("{value:.1} TB")
}

pub fn sections(host: &Host, page: HostPage) -> Vec<Section> {
    let facts = &host.facts;
    let mut all = match page {
        HostPage::Control => Vec::new(),
        HostPage::Overview => overview(host),
        HostPage::Storage => storage(host),
        HostPage::Profile => profile(facts),
        HostPage::Network => network(host),
        HostPage::System => system(facts),
        HostPage::SdCard => card(facts),
        HostPage::Events => vec![section("", "", facts.events.iter().map(|e| Row::text(first(&[&e.short_desc, &e.detail_desc]), format!("{} · {}", e.timestamp, e.kind))).collect())],
        HostPage::Power => power(facts),
    };
    all.retain(|s| !s.rows.is_empty());
    all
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

/// `row` as it is, or locked with the reason. What is on can always go off.
fn guarded(facts: &Facts, row: Row, kind: Kind, cost: &str) -> Row {
    match refusal(facts, kind, cost).filter(|_| !row.on) {
        Some(reason) => row.note(reason).locked(true),
        None => row,
    }
}

fn overview(host: &Host) -> Vec<Section> {
    let facts = &host.facts;
    let info = &facts.devices;
    let remembered = |id: &str| host.modes.get(id).copied().unwrap_or(0);
    let on = |kind| devices::find(info, kind);

    let mut input = vec![guarded(facts, Row::new("keyboard", "Keyboard").sign(Sign::Keyboard).switch(on(Kind::Keyboard).is_some()), Kind::Keyboard, "keyboard")];
    let mouse = on(Kind::Mouse);
    let relative = mouse.map_or_else(|| remembered("mouse") == 1, devices::is_relative);
    let mut row = guarded(facts, Row::new("mouse", "Mouse").sign(Sign::Mouse).switch(mouse.is_some()), Kind::Mouse, if relative { "mouse_relative" } else { "mouse_absolute" });
    if facts.is_kvm() && facts.profile().relative_mouse().is_none() {
        row = row.options(texts(&["Absolute", "Relative"]), usize::from(relative));
    }
    input.push(row);

    let several = facts.monitors.len() > 1;
    let mut screens: Vec<_> = facts.monitors.iter().map(|m| {
        let used = m.path == facts.video.device;
        let mut row = Row::new(format!("monitor:{}", m.path), first(&[&m.name, &m.description, &m.path])).sign(Sign::Monitor).radio(used);
        row.note = if is_virtual(&m.path) { "Virtual display".into() } else if m.description == row.title { String::new() } else { m.description.clone() };
        if m.enabled == Some(false) {
            row.badge = "Off".into();
        } else if m.monitor_primary.or(m.primary) == Some(true) {
            row.badge = "Main".into();
        }
        row.menu(monitor_menu(m).into_iter().map(|(_, text)| text.to_owned()).collect()).locked(!used && (!several || !m.connected))
    }).collect();
    if facts.video.virtual_display_supported {
        screens.push(Row::new("add-display", "Virtual display").note("A screen that exists only for you, at any size.").button("Add…"));
    }

    let sound_on = on(Kind::Sound);
    let mut sound: Vec<_> = facts.outputs.iter().map(|o| {
        let used = sound_on.is_none() && facts.output.streaming && (o.path == facts.output.device_path || !o.name.is_empty() && o.name == facts.output.device_name);
        let title = first(&[&o.description, &o.name, &o.path]).to_owned();
        let note = if o.path == title { String::new() } else { o.path.clone() };
        Row::new(format!("audio:{}", o.path), title).note(note).sign(Sign::Sound).radio(used)
    }).collect();
    if facts.is_kvm() {
        let version = sound_on.and_then(|d| SOUND_VERSIONS.iter().position(|v| *v == devices::variant(d))).unwrap_or_else(|| remembered("usbaudio"));
        let row = Row::new("usbaudio", "USB sound card").note("The machine plays into the KVM over USB.").sign(Sign::Sound).radio(sound_on.is_some()).options(texts(&["UAC1", "UAC2"]), version);
        sound.push(guarded(facts, row, Kind::Sound, if version == 1 { "usbaudio_uac2" } else { "usbaudio_uac1" }));
    }

    let mut lan = Vec::new();
    if facts.is_kvm() {
        let card = on(Kind::Network);
        let offered = if info.setup_network { &NETWORK_MODES[..] } else { &NETWORK_MODES[..4] };
        let mode = card.and_then(|d| offered.iter().position(|(id, _)| *id == devices::variant(d))).unwrap_or_else(|| remembered("network"));
        let row = Row::new("network", "Network card").sign(Sign::Network).switch(card.is_some()).options(offered.iter().map(|(_, name)| (*name).to_owned()).collect(), mode);
        lan.push(guarded(facts, row, Kind::Network, if network_mode(mode) == "usbsetup" { "setup_net" } else { "rndis" }));
    }
    vec![
        section("Keyboard and mouse", "", input),
        section("Screens", "The one selected is streamed.", screens),
        section("Sound", "The output you hear.", sound),
        section("Network", "Gives the machine a network connection through the KVM.", lan),
    ]
}

fn storage(host: &Host) -> Vec<Section> {
    let facts = &host.facts;
    let (mut images, mut backups) = (Vec::new(), Vec::new());
    for file in &facts.drives {
        let shared = file.source_type == "mtp";
        let wanted = if shared { Kind::Mtp } else { Kind::Drive };
        let device = devices::connected(&facts.devices).find(|d| devices::kind(d) == wanted && d.name == file.name);
        let human = if file.size_human.is_empty() { size(file.size) } else { file.size_human.clone() };
        if shared {
            let row = Row::new(format!("mtp:{}", file.name), if file.name == "data" { "Backup folder" } else { &file.name }).note(human).sign(Sign::Drive).switch(device.is_some());
            backups.push(guarded(facts, row, wanted, "mtp"));
            continue;
        }
        let id = format!("drive:{}", file.name);
        let by_name = usize::from(file.name.to_lowercase().ends_with(".iso"));
        let mode = device.and_then(|d| DRIVE_MODES.iter().position(|m| *m == d.drive_mode)).unwrap_or_else(|| host.modes.get(&id).copied().unwrap_or(by_name));
        let row = Row::new(id, &file.name).note(human).sign(Sign::Drive).switch(device.is_some()).options(texts(&["USB stick", "CD-ROM"]), mode);
        let row = if device.is_none() { row.menu(texts(&["Delete…"])) } else { row };
        images.push(guarded(facts, row, wanted, "drive"));
    }
    if images.is_empty() {
        images.push(Row::text("No images", "Disk and disc images on the KVM's storage show up here."));
    }
    let snapshots = facts.snapshots.iter().map(|s| {
        let on = s.connected || devices::connected(&facts.devices).any(|d| devices::kind(d) == Kind::Mtp && d.name == s.name);
        let row = Row::new(format!("mtp:{}", s.name), first(&[&s.date, &s.name])).note(format!("{} · {} files", if s.size_human.is_empty() { size(s.size) } else { s.size_human.clone() }, s.files_count)).sign(Sign::Drive).switch(on);
        // It takes the place of whatever is shared now.
        let mut row = if refusal(facts, Kind::Mtp, "").is_some() { guarded(facts, row, Kind::Mtp, "") } else { row };
        if s.is_latest {
            row.badge = "Latest".into();
        }
        row
    }).collect();
    vec![
        section("Images", "Connected to the machine as a USB stick or a disc drive.", images),
        section("Backups", "A folder the machine can copy its files to.", backups),
        section("Snapshots", "Earlier states of the backup folder. The machine sees one at a time.", snapshots),
    ]
}

/// The identities offered now, the KVM's own first.
pub fn identity_choices(facts: &Facts) -> (bool, Vec<&UsbIdentity>) {
    let profile = facts.profile();
    let sound = profile == Profile::KeyboardMouseSound || profile == Profile::Full && devices::find(&facts.devices, Kind::Sound).is_some();
    let tablet = profile.relative_mouse().map_or_else(|| devices::find(&facts.devices, Kind::Mouse).is_some_and(|m| !devices::is_relative(m)), |relative| !relative);
    (sound, devices::identities(&facts.identity, sound, tablet))
}

fn profile(facts: &Facts) -> Vec<Section> {
    let current = facts.profile();
    let about = |p: Profile| match p {
        Profile::Full => ("Full", "Everything the KVM can do: keyboard, mouse, sound, drives, network and backups."),
        Profile::KeyboardMouse => ("Keyboard and touchpad", "Only a keyboard and a relative mouse, like an ordinary wireless set."),
        Profile::Tablet => ("Tablet", "Only a keyboard and an absolute pointer, like a drawing tablet."),
        Profile::KeyboardMouseSound => ("Keyboard, mouse and sound", "Like a keyboard with a sound card built in. No drives, network or backups."),
    };
    let known = !facts.identity.identities.is_empty();
    let profiles = Profile::ALL.into_iter().filter(|_| known).map(|p| Row::new(format!("profile:{}", p.id()), about(p).0).note(about(p).1).sign(Sign::Chip).radio(p == current)).collect();

    let mut appears = Vec::new();
    if known {
        let (sound, offered) = identity_choices(facts);
        let chosen = if sound || facts.identity.kbm.is_empty() { &facts.identity.audio } else { &facts.identity.kbm };
        let names = std::iter::once("USBridge".to_owned()).chain(offered.iter().map(|i| i.label.clone())).collect();
        let choice = offered.iter().position(|i| i.id == *chosen).map_or(0, |i| i + 1);
        appears.push(Row::new("identity", "USB device").note("The keyboard and mouse the machine sees. A Mac may ask to allow a new one, which cannot be answered remotely.").options(names, choice));
    }
    let edid = &facts.edid;
    if edid.supported && !edid.presets.is_empty() {
        let current = if edid.writing { &edid.pending } else { &edid.selected };
        let choice = edid.presets.iter().position(|p| p.id == *current).unwrap_or(0);
        let note = if edid.writing { format!("Writing, {}%. Leave the KVM connected.", edid.progress) } else if edid.error.is_empty() { "The monitor the machine sees.".into() } else { edid.error.clone() };
        appears.push(Row::new("edid", "Monitor").note(note).options(edid.presets.iter().map(preset_name).collect(), choice).locked(edid.writing));
    }

    let mut port = Vec::new();
    if let Some(usb) = &facts.devices.usb_endpoints {
        port.push(Row { badge: format!("{}/{} IN · {}/{} OUT", usb.used.input, usb.budget.input, usb.used.output, usb.budget.output), ..Row::text("In use", "Every connected device takes one or two endpoints. When none are left, turn a device off first.") });
        port.extend(usb.functions.iter().filter(|f| f.input + f.output > 0).map(|f| {
            let share = devices::endpoints(&usbridge_core::api::types::EndpointCount { input: f.input, output: f.output });
            Row { badge: share, ..Row::text(function_name(&f.kind), &f.name) }
        }));
    }
    vec![
        section("Device profile", "Some machines and programs only accept ordinary input devices.", profiles),
        section("Appears as", "", appears),
        section("USB port", "", port),
    ]
}

pub fn preset_name(preset: &usbridge_core::api::types::EdidPreset) -> String {
    let mut name = preset.label.clone();
    if preset.max_hz >= 120 {
        name += &format!(" · {} Hz", preset.max_hz);
    } else if !preset.max_res.is_empty() {
        name += &format!(" · {}", preset.max_res);
    }
    if preset.audio {
        name += " · sound";
    }
    name
}

fn function_name(kind: &str) -> &str {
    match kind {
        "keyboard" => "Keyboard",
        "mouse_relative" | "mouse_absolute" => "Mouse",
        "gamepad" => "Gamepad",
        "rndis" => "Network card",
        "setup_net" => "Setup network",
        "drive" => "Drive",
        "mtp" => "Backups",
        "usbaudio" => "USB sound card",
        "microphone" => "Microphone",
        "midi" => "MIDI",
        "uvc" => "Camera",
        other => other,
    }
}

fn network(host: &Host) -> Vec<Section> {
    let (lan, wifi) = (&host.facts.network.ethernet, &host.facts.network.wifi);
    let address = |id: &str, mode: &str, ip: &str| Row::new(id, "Address").note(format!("{}{}", if mode == "static" { "Fixed" } else { "Automatic (DHCP)" }, if ip.is_empty() { String::new() } else { format!(" · {ip}") })).button("Change…");
    let mut wired = Vec::new();
    if lan.available {
        let state = if !lan.connected { "No cable".into() } else if lan.speed.is_empty() { "Connected".into() } else { format!("Connected · {}", lan.speed) };
        wired.push(Row::text(state, format!("{} · {}", lan.interface, lan.mac)).sign(Sign::Network));
        wired.push(address("address:ethernet", &lan.config.mode, &lan.ip));
    }
    let mut air = Vec::new();
    if wifi.available {
        let state = if wifi.connecting { format!("Connecting to {}…", wifi.ssid) } else if wifi.connected { format!("{} · {}%", wifi.ssid, wifi.signal) } else { "Not connected".into() };
        let note = if wifi.connected || wifi.last_error.is_empty() { &wifi.interface } else { &wifi.last_error };
        let row = Row::new("wifi", state).note(note).sign(Sign::Network);
        air.push(if wifi.connected || wifi.connecting { row.menu(texts(&["Disconnect", "Forget this network"])) } else { row });
        air.push(address("address:wifi", &wifi.config.mode, &wifi.ip));
        air.push(Row::new("scan", "Networks nearby").button("Scan"));
        air.extend(host.networks.iter().map(|n| {
            let row = Row::new(format!("join:{}", n.ssid), &n.ssid).note(format!("{}%{}", n.signal, if n.security.is_empty() { String::new() } else { format!(" · {}", n.security) }));
            if n.connected { Row { badge: "Connected".into(), ..row } } else { row.button("Connect") }
        }));
    }
    let tailscale = host.facts.tailscale.iter().map(|t| {
        if t.logged_in {
            let name = first(&[t.dns_name.trim_end_matches('.'), &t.host_name]).to_owned();
            Row::new("tailscale-out", if name.is_empty() { "Signed in".into() } else { name }).note(&t.ip4).danger("Log out…")
        } else {
            Row::new("tailscale-in", "Not signed in").note(if t.auth_url.is_empty() { "Sign the KVM in to reach it from anywhere." } else { "Waiting for the sign-in in the browser." }).button("Sign in…")
        }
    }).collect();
    vec![section("Ethernet", "", wired), section("Wi-Fi", "", air), section("Tailscale", "", tailscale)]
}

fn system(facts: &Facts) -> Vec<Section> {
    let speeds = facts.power.rows.iter().filter(|_| facts.power.available).map(|row| {
        let options = row.steps.iter().map(|s| if s.value == row.stock { format!("{} (stock)", s.label) } else { s.label.clone() }).collect();
        Row::new(format!("speed:{}", row.key), &row.label).options(options, row.steps.iter().position(|s| s.value == row.value).unwrap_or(0))
    }).collect();
    let updates = facts.update.iter().flat_map(|u| {
        let state = if u.updating && u.progress >= 0 { format!("{} {}%", u.status, u.progress) } else if u.message.is_empty() { u.status.clone() } else { format!("{}: {}", u.status, u.message) };
        let note = if state.is_empty() { "An update found is installed, and the KVM restarts into it. It goes back by itself if that fails.".into() } else { state };
        [
            Row::new("update", first(&[&u.version, "Unknown version"])).note(note).button("Check for updates").locked(u.checking || u.updating),
            Row::new("commit", "Keep this version").note("Confirms an update after its first start.").button("Commit").locked(u.checking || u.updating),
        ]
    }).collect();
    let mut all = vec![section("Performance", "Slower is cooler and quieter.", speeds), section("Updates", "", updates)];
    all.extend(facts.about.iter().map(|(title, rows)| section(title, "", rows.iter().map(|r| Row::text(&r.label, &r.value)).collect())));
    all.push(section("Restart", "", vec![Row::new("reboot", "Restart the KVM").note("The session ends. The machine itself keeps running.").danger("Restart…")]));
    all
}

fn card(facts: &Facts) -> Vec<Section> {
    let card = &facts.card;
    let (title, note) = if !card.present {
        ("No SD card".into(), "Insert one to keep snapshots, images and backups.".into())
    } else if card.formatting {
        ("Formatting…".into(), card.format_step.clone())
    } else if card.mounted {
        (format!("{} of {} used", size(card.used_bytes), size(card.total_bytes)), format!("{} free · {}", size(card.free_bytes), card.filesystem))
    } else {
        ("Not usable".into(), first(&[&card.format_error, "Format it to use it."]).to_owned())
    };
    let row = Row::new("format", title).note(note).sign(Sign::Drive);
    let slot = vec![if card.present && card.format_allowed && !card.formatting { row.danger("Format…") } else { row }];
    let timing = &card.snapshots;
    let times = if card.present {
        vec![Row::new("timing", "When snapshots are taken").note(format!("{} s after the last change, and every {} min while files keep changing.", timing.quiet_period_sec, timing.max_snapshot_interval_sec / 60)).button("Change…")]
    } else {
        Vec::new()
    };
    vec![section("Card", "", slot), section("Snapshots", "", times)]
}

fn power(facts: &Facts) -> Vec<Section> {
    let state = facts.leds.iter().map(|l| Row { badge: if l.power { "On" } else { "Off" }.into(), ..Row::text("Power light", if l.hdd { "The disk is busy." } else { "" }) }).collect();
    let buttons = vec![
        Row::new("press:power", "Power button").note("A short press: turns the machine on, or asks its system to shut down.").sign(Sign::Power).danger("Press…"),
        Row::new("press:hold", "Hold the power button").note("Ten seconds: cuts the power. Unsaved work is lost.").sign(Sign::Power).danger("Hold…"),
        Row::new("press:reset", "Reset button").note("Restarts the machine at once. Unsaved work is lost.").sign(Sign::Power).danger("Press…"),
    ];
    vec![section("State", "", state), section("Front panel", "Works when the KVM is wired to the machine's power and reset pins.", buttons)]
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::*;

    use super::*;

    fn device(kind: &str, name: &str) -> Device {
        Device { kind: kind.into(), name: name.into(), status: "connected".into(), ..Default::default() }
    }

    fn host(os: &str, devices: Vec<Device>) -> Host {
        Host { facts: Facts { devices: DeviceInfo { agent_os: os.into(), devices, ..Default::default() }, ..Default::default() }, ..Default::default() }
    }

    fn row(sections: &[Section], id: &str) -> Row {
        sections.iter().flat_map(|s| &s.rows).find(|r| r.id == id).unwrap_or_else(|| panic!("no row {id}")).clone()
    }

    #[test]
    fn a_computer_has_no_equipment_of_a_kvm() {
        let mut pc = host("windows", vec![device("keyboard", ""), device("absolute", "")]);
        pc.facts.monitors = vec![SystemDevice { name: "Dell".into(), path: "a".into(), connected: true, ..Default::default() }];
        pc.facts.video.device = "a".into();
        let page = sections(&pc, HostPage::Overview);
        assert_eq!(page.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Keyboard and mouse", "Screens"]);
        assert!(row(&page, "keyboard").on && row(&page, "mouse").on && row(&page, "mouse").options.is_empty());
        assert!(row(&page, "monitor:a").on && !row(&page, "monitor:a").locked);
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
        assert!(row(&sections(&kvm, HostPage::Overview), "keyboard").note.contains("1 IN"));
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
        assert_eq!((row(&page, "mtp:data").title.as_str(), row(&page, "drive:b.iso").note.as_str()), ("Backup folder", "3.0 GB"));
    }

    #[test]
    fn a_monitor_offers_what_it_can_do() {
        let real = SystemDevice { path: "x".into(), monitor_id: "1".into(), enabled: Some(true), monitor_primary: Some(true), ..Default::default() };
        assert_eq!(monitor_menu(&real), [(MonitorAct::Enable(false), "Turn off")]);
        let made = SystemDevice { path: "virtual:1x1@60".into(), primary: Some(false), ..Default::default() };
        assert_eq!(monitor_menu(&made).iter().map(|m| m.0).collect::<Vec<_>>(), [MonitorAct::VirtualMain(true), MonitorAct::Remove]);
        assert!(monitor_menu(&SystemDevice::default()).is_empty());
    }
}
