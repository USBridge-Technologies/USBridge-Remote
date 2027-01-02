//! Every page and dialog, filled with something to show.

use slint::{ComponentHandle, ModelRc, SharedString};
use usbridge_client::{fill_benchmark, fill_host, host::{Here, Host as Machine, Stage, view}, ui::*};
use usbridge_stream::{pads::Pad, uplink::{Input, Inputs, Takes}};
use usbridge_usb::{Found, Kind};
use usbridge_core::{api::types::*, benchmark::{Figures, Report}};

pub const PAGES: [(Page, &str); 9] = [
    (Page::Connections, "connections"), (Page::Fleet, "fleet"), (Page::Activity, "activity"), (Page::Application, "application"), (Page::General, "general"),
    (Page::UserManager, "user"), (Page::SoftwareAgent, "agent"), (Page::Kvm, "kvm"), (Page::ResourceHub, "resources"),
];
pub const DIALOGS: [(Dialog, &str); 8] = [
    (Dialog::Machine, "dialog-machine"), (Dialog::UsbDriver, "dialog-usb-driver"), (Dialog::DeleteMachine, "dialog-delete"), (Dialog::PasteLink, "dialog-link"), (Dialog::ScanQr, "dialog-scan"), (Dialog::Share, "dialog-share"),
    (Dialog::ResetPassphrase, "dialog-reset"), (Dialog::DeleteAccount, "dialog-account"),
];
pub const SESSION_DIALOGS: [(Dialog, &str); 11] = [
    (Dialog::Mcp, "dialog-mcp"), (Dialog::Benchmark, "dialog-benchmark"), (Dialog::Appearance, "dialog-appearance"), (Dialog::KvmOnly, "dialog-kvm-only"),
    (Dialog::StartStream, "dialog-start"), (Dialog::VideoSettings, "dialog-video"), (Dialog::Host, "dialog-host"), (Dialog::Power, "dialog-power"), (Dialog::Hotkeys, "dialog-hotkeys"),
    (Dialog::Scripts, "dialog-scripts"), (Dialog::Snapshots, "dialog-snapshots"),
];
pub const TOPICS: [(BenchTopic, &str); 6] = [
    (BenchTopic::Overview, "benchmark"), (BenchTopic::Smoothness, "benchmark-smoothness"), (BenchTopic::Latency, "benchmark-latency"), (BenchTopic::Load, "benchmark-load"),
    (BenchTopic::Startup, "benchmark-startup"), (BenchTopic::History, "benchmark-history"),
];
pub const HOST_PAGES: [(HostPage, &str); 8] = [
    (HostPage::Overview, "overview"), (HostPage::Usb, "usb"), (HostPage::Storage, "storage"), (HostPage::Profile, "profile"),
    (HostPage::Network, "network"), (HostPage::System, "system"), (HostPage::SdCard, "sd-card"), (HostPage::Events, "events"),
];

fn list<T: Clone + 'static>(items: &[T]) -> ModelRc<T> {
    items.into()
}

/// The dialog as it opens, or with guests and a full plan.
pub fn sharing(window: &AppWindow, guests: bool) {
    let sharing = window.global::<Sharing>();
    let all = [
        GuestRow { id: "a".into(), name: "somebody.with.a.long.name@a-company.example".into(), status: "Wants to connect · 23 h left".into(), waits: true, connected: false },
        GuestRow { id: "b".into(), name: "b@example.com".into(), status: "Connected".into(), waits: false, connected: true },
    ];
    sharing.set_name("Build server".into());
    sharing.set_known(true);
    sharing.set_lasts(1);
    sharing.set_note("No guests invited yet".into());
    sharing.set_guests(list(if guests { &all } else { &[] }));
    sharing.set_link(if guests { "https://web.usbridge.io/i/1" } else { "" }.into());
    sharing.set_count(if guests { "1/1" } else { "0/1" }.into());
    sharing.set_full(guests);
}

/// The window of the scripts, with one that runs and one that failed.
pub fn scripts(window: &AppWindow, view: ScriptView) {
    let scripts = window.global::<Scripts>();
    let row = |name: &str, file: &str, state| ScriptRow { path: format!("/mnt/emmc/scripts/{file}.star").into(), name: name.into(), source: "eMMC".into(), state };
    let rows = [
        row("Enter BIOS", "bios_entry", ScriptState::Idle), row("Wake a computer that sleeps, and unlock it", "wake", ScriptState::Running),
        row("Boot Menu", "boot_menu", ScriptState::Failed), row("Type a password", "type", ScriptState::Idle),
    ];
    scripts.set_loading(false);
    scripts.set_chosen(rows[usize::from(view == ScriptView::Log)].clone());
    scripts.set_rows(list(&rows));
    scripts.set_view(view);
    scripts.set_ready(true);
    scripts.set_fresh(false);
    scripts.set_code("# name: Enter BIOS\nload(\"hid\", \"keyboard\")\n\ndef main():\n    for i in range(20):\n        keyboard.press(\"DELETE\")\n        sleep(0.3)\n\nmain()\n".into());
    scripts.set_log("[14:02:11] Starting /mnt/emmc/scripts/wake.star\n[14:02:11] HID ready\n[14:02:12] Waiting for a picture".into());
}

/// What the bar and the tools have of a KVM.
pub fn hardware(window: &AppWindow) {
    let host = window.global::<Host>();
    host.set_networks(list(&["Automatic", "Share Wi-Fi", "Share Ethernet", "Bridge Ethernet", "Setup network"].map(Into::into)));
    host.set_network_on(true);
    host.set_card(HostCard { usable: true, used: "107.9 GB / 114.4 GB".into(), free: "113.4 GB free".into(), percent: "94.3%".into(), share: 94.3 });
    let tool = |tool, line| BarTool { tool, line };
    window.global::<Session>().set_bar(list(&[
        tool(InputTool::Keyboard, false), tool(InputTool::Layout, false), tool(InputTool::Mouse, false), tool(InputTool::Clipboard, false), tool(InputTool::Screenshot, false), tool(InputTool::Wifi, false),
        tool(InputTool::Network, true), tool(InputTool::Card, false), tool(InputTool::Scripts, true), tool(InputTool::Mcp, false),
    ]));
}

/// With more to tell of some, the first of which is open.
pub fn activity(window: &AppWindow) {
    let activity = window.global::<Activity>();
    let entry = |action: &str, target: &str, details: &[Detail]| ActivityRow { time: "Dec 16, 14:22:08".into(), action: action.into(), category: "Settings".into(), actor: "User".into(), target: target.into(), details: list(details) };
    let details = [Detail { name: "Old value".into(), value: "Auto".into() }, Detail { name: "New value".into(), value: "Vulkan".into() }];
    activity.set_rows(list(&[
        entry("Changed video renderer", "Connection 4", &details),
        entry("Added connection", "A KVM with a rather long name that has to be cut", &[]),
        entry("Turned Tailscale off", "", &[]),
        entry("Edited connection", "Connection 6", &details),
    ]));
    activity.set_targets(list(&["All targets".into()]));
    activity.set_expanded(0);
}

fn gauge(share: f32, text: &str) -> Gauge {
    Gauge { known: true, share, text: text.into() }
}

pub fn sample(window: &AppWindow) {
    sharing(window, false);
    scripts(window, ScriptView::List);
    let snapshot = |date: &str, size: &str, latest, mounted| SnapshotRow { name: date.into(), date: date.into(), size: size.into(), files: "1204 files".into(), latest, mounted, locked: false };
    window.global::<Snapshots>().set_rows(list(&[snapshot("2026-12-27 21:14:05", "1.0 GB", true, false), snapshot("2026-12-26 09:00:41", "998.4 MB", false, true)]));
    let machine = |name: &str, os, presence, status: &str, kind: &str, guests, lan: &str, ts: &str, via| MachineRow {
        name: name.into(), os, presence, status: status.into(), kind: kind.into(), guests, lan: lan.into(), tailscale: ts.into(), via_tailscale: via, synced: true, auto_register: true,
    };
    let machines = window.global::<Machines>();
    machines.set_usb(UsbSearch::Failed);
    machines.set_usb_note(usbridge_core::usb_setup::SetupError::NotFound.to_string().into());
    machines.set_count("5 machines".into());
    machines.set_tailscale_on(true);
    machines.set_tailscale_logged_in(true);
    machines.set_tailscale_connected(true);
    machines.set_tailscale_status("Connected".into());
    machines.set_tailscale_login("felix@usbridge.io".into());
    machines.set_rows(list(&[
        machine("Connection 6", Os::Macos, Presence::Online, "Online", "Agent", 1, "192.168.200.42", "100.104.80.51", true),
        machine("Connection 4", Os::Linux, Presence::HighLoad, "High Load", "Agent", 2, "192.168.200.29:8081", "100.127.250.21:8081", false),
        machine("Connection 2", Os::Windows, Presence::Offline, "Offline · 2h ago", "Agent", 0, "192.168.1.101", "100.115.234.46", true),
        machine("A machine with a rather long name that has to be cut", Os::Windows, Presence::Online, "Online", "Agent", 0, "192.168.200.15", "100.103.193.52", true),
        machine("Connection 5", Os::Kvm, Presence::Online, "Online", "KVM", 1, "192.168.200.46", "", false),
    ]));
    window.global::<Preferences>().set_update_status("Up to date".into());
    let user = window.global::<User>();
    user.set_email("felix@usbridge.io".into());
    user.set_initial("F".into());
    user.set_sync_ready(true);
    user.set_sync_status("Last synced at 12:04.".into());

    let fleet = window.global::<Fleet>();
    let row = |name: &str, presence, status: &str, load: f32| FleetRow {
        id: name.into(), name: name.into(), presence, status: status.into(), version: "v3.2.105".into(),
        cpu: gauge(load, &format!("{load:.0}%")), memory: gauge(load, "6.2 / 16 GB"), encoder: gauge(load * 0.8, "18%"), disk: gauge(74.0, "74%"),
        uptime: "14d 6h".into(), ping: "1.2 ms".into(), note: SharedString::default(),
    };
    let mut offline = row("Edge-Node-07", Presence::Offline, "Offline", 0.0);
    (offline.cpu, offline.memory, offline.encoder) = Default::default();
    fleet.set_rows(list(&[row("Connection 4", Presence::Online, "Online", 24.0), row("Render-WS-02", Presence::HighLoad, "High Load", 86.0), offline]));
    fleet.set_summary("1 Online · 1 High Load · 1 Offline".into());
    fleet.set_expanded("Connection 4".into());
    let values: Vec<f32> = (0..40).map(|i| 0.3 + (i as f32 / 5.0).sin() * 0.15).collect();
    let chart = |title: &str| Chart { title: title.into(), summary: "24% · peak 34%".into(), values: list(&values) };
    fleet.set_charts(list(&[chart("CPU Utilization"), chart("GPU Encode"), chart("RAM & Network")]));

    activity(window);

    let session = window.global::<Session>();
    session.set_machine("Connection 6".into());
    session.set_route("Tailscale".into());
    session.set_stats("60 fps".into());
    session.set_status("Waiting for the machine to accept this client.".into());
    let texts = |all: &[&str]| -> ModelRc<SharedString> { list(&all.iter().map(|t| SharedString::from(*t)).collect::<Vec<_>>()) };
    session.set_sizes(texts(&["3840×2160", "2560×1440", "1920×1080", "1280×720"]));
    session.set_size(2);
    session.set_rates(texts(&["120 FPS", "60 FPS", "30 FPS"]));
    session.set_rate(1);
    let display = |id: &str, name: &str| Display { id: id.into(), name: name.into() };
    session.set_displays(list(&[display("card1-HDMI-A-2", "card1-HDMI-A-2"), display("", "Virtual Display (1920x1080@60)")]));
    session.set_display("card1-HDMI-A-2".into());
    session.set_muted(true);
    session.set_shares_clipboard(true);
    session.set_wifi(true);
    session.set_wifi_driver(true);
    session.set_held(HeldKeys { shift: true, ..Default::default() });
    session.set_apps(texts(&["Desktop", "Low Res Desktop", "Steam Big Picture"]));
    session.set_refresh_rates(texts(&["240 Hz"]));
    session.set_codecs(texts(&["H.265"]));
    session.set_bitrates(texts(&["20 Mbit/s"]));
    session.set_can_virtual(true);
    session.set_can_be_main(true);
    session.set_can_be_only(true);
    session.set_hdr_available(true);

    session.set_keep_alive(1);
    session.set_note(true);
    session.set_note_size(4);
    session.set_note_background(20);
    let mcp = window.global::<Mcp>();
    mcp.set_running(true);
    mcp.set_models(true);
    mcp.set_vision(true);
    mcp.set_models_note("The models could not be downloaded: icon_detect.onnx is not the file it should be".into());
    mcp.set_models_failed(true);
    let bench = window.global::<Bench>();
    let streamer = |id: &str, name: &str| BenchStreamer { id: id.into(), name: name.into(), on: true };
    bench.set_streamers(list(&[streamer("sunshine", "Sunshine"), streamer("rustshine", "USBridge Streamer")]));
    let run = BenchRun { when: "Dec 17, 16:54".into(), setup: "A machine with a long name · 1920×1080 · 120 fps · 30 s · H.265".into(), streamers: "Sunshine, USBridge Streamer, Punktfunk".into() };
    bench.set_runs(list(&[run.clone(), run]));
    open_topic(window, BenchTopic::Overview);

    let host = window.global::<Host>();
    host.set_missing("Hardware Settings".into());
    host.set_available(true);
    host.set_kvm(true);
    let users = [("Keyboard", "1 IN", ""), ("Network", "2 IN", "1 OUT"), ("Mouse", "1 IN", "")].map(|(name, share, out)| HostUse { name: name.into(), share: share.into(), share_out: out.into() });
    host.set_port(HostPort { known: true, in_used: 4, in_all: 4, out_used: 1, out_all: 4, users: list(&users) });
    host.set_form_title("Ethernet address".into());
    host.set_form_note("A wrong address can cut this connection off.".into());
    host.set_form_confirm("Apply".into());
    let field = |index, name: &str, asked| HostField { index, name: name.into(), asked, ..Default::default() };
    host.set_fields(list(&[
        HostField { options: texts(&["Automatic (DHCP)", "Fixed"]), choice: 1, ..field(0, "Address", Asked::Choice) },
        HostField { hint: "192.168.1.20".into(), ..field(1, "IP address", Asked::Text) },
        field(2, "Password", Asked::Password),
        HostField { value: "1".into(), ..field(3, "Make it the main display", Asked::Switch) },
    ]));

    let log = window.global::<AppLog>();
    let line = |level, tag: &str, text: &str| LogRow { time: "14:22:08.120".into(), level, tag: tag.into(), module: "network".into(), text: text.into() };
    log.set_rows(list(&[line(Level::Info, "INF", "connected"), line(Level::Warn, "WRN", "slow answer"), line(Level::Error, "ERR", "connection lost")]));
    log.set_modules(list(&["All modules".into()]));
}

pub fn open_topic(window: &AppWindow, topic: BenchTopic) {
    let of = |streamer: &str, by: f64| {
        let some = |v: f64| Some(v * by);
        Figures {
            streamer: streamer.into(), error: String::new(), fps: Some(120.0), low_fps: some(76.4), interval_p95: some(9.1), interval_max: some(48.0), hitches: some(4.0), stalls: Some(0.0),
            latency_p50: some(24.0), latency_p95: some(37.6), rtt: some(1.2), jitter: some(0.6), loss: Some(0.0), encode: some(3.6), bitrate: some(11.8), cpu: some(22.0), streamer_cpu: some(4.0),
            gpu_draw: some(31.0), gpu_encode: some(18.0), switch: some(2.1), startup: some(3.9),
        }
    };
    let failed = Figures { streamer: "punktfunk".into(), error: "No picture arrived.".into(), ..Default::default() };
    let report = Report { at: "2026-12-17T16:54:22Z".parse().unwrap(), machine: "A machine".into(), setup: "1920×1080 · 120 fps · 30 s · H.265".into(), fps: 120, results: vec![of("sunshine", 1.0), of("rustshine", 0.8), failed] };
    window.global::<Bench>().set_topic(topic);
    fill_benchmark(window, Some(&report));
}

/// A KVM with everything on it, and names as long as real ones get.
pub fn kvm() -> Machine {
    let device = |kind: &str| Device { kind: kind.into(), status: "connected".into(), ..Default::default() };
    let count = |input, output| EndpointCount { input, output };
    let costs = [("keyboard", count(1, 0)), ("mouse_absolute", count(1, 0)), ("usbaudio_uac1", count(0, 1)), ("rndis", count(2, 1)), ("mtp", count(3, 1)), ("drive", count(1, 1))];
    let output = |description: &str, path: &str| SystemDevice { description: description.into(), path: path.into(), connected: true, ..Default::default() };
    let file = |name: &str, kind: &str| Drive { name: name.into(), source_type: kind.into(), size: 8 << 30, ..Default::default() };
    let step = |value, label: &str| PowerStep { value, label: label.into() };
    let event = |kind: &str, text: &str| KvmEvent { timestamp: "12-22 22:08:28".into(), kind: kind.into(), short_desc: text.into(), ..Default::default() };
    let identity = |id: &str, label: &str| UsbIdentity { id: id.into(), label: label.into(), absolute: true, ..Default::default() };
    let preset = |id: &str, label: &str| EdidPreset { id: id.into(), label: label.into(), max_hz: 240, audio: true, ..Default::default() };
    let pad = Pad { id: "xinput:0".into(), name: "Xbox 360 Controller".into(), vendor: "0x045e".into(), product: "0x028e".into() };
    let mut host = Machine { pads: vec![pad], ..Machine::default() };
    let facts = &mut host.facts;
    facts.devices = DeviceInfo {
        agent_os: "USBridge".into(),
        devices: vec![device("keyboard"), device("absolute")],
        usb_endpoints: Some(UsbEndpoints { budget: count(4, 4), used: count(2, 0), costs: costs.map(|(k, v)| (k.to_owned(), v)).into(), ..Default::default() }),
        ..Default::default()
    };
    facts.video = VideoInfo { device: "card1-HDMI-A-2".into(), ..Default::default() };
    facts.monitors = vec![
        SystemDevice { name: "A monitor with a rather long name of its own".into(), path: "card1-HDMI-A-2".into(), primary: Some(true), connected: true, ..Default::default() },
        SystemDevice { name: "1920x1080@60".into(), path: "virtual:1920x1080@60".into(), primary: Some(false), connected: true, ..Default::default() },
    ];
    facts.outputs = vec![output("TU102 High Definition Audio Controller Digital Stereo (HDMI 2)", "alsa_output.pci-0000_03_00.1.pro-output-3.hdmi-stereo-extra1.monitor"), output("ahubhdmi", "hw:2")];
    facts.drives = vec![file("Windows11_Client_x64_en-us_26300_9457_with_a_very_long_name.iso", "images"), file("ubuntu-24.04.1.img", "images"), file("data", "mtp")];
    facts.snapshots = vec![Snapshot { name: "a".into(), date: "2026-12-22 21:14".into(), size: 5 << 20, files_count: 12, is_latest: true, ..Default::default() }];
    facts.identity = UsbIdentityStatus { identities: vec![identity("perixx_peripad", "Perixx PERIPAD-504 (PTP)"), identity("b", "VEIKK S640 Tablet")], kbm: "perixx_peripad".into(), ..Default::default() };
    facts.edid = EdidStatus { supported: true, presets: vec![preset("a", "ASUS ROG Swift VG259QM"), preset("b", "Dell")], selected: "a".into(), ..Default::default() };
    facts.network.ethernet = Ethernet { available: true, interface: "end1".into(), mac: "02:00:00:00:00:01".into(), ..Default::default() };
    facts.network.wifi = Wifi { available: true, interface: "wlan0".into(), connected: true, ssid: "Office_Lab_5G_with_a_long_name".into(), signal: 41, ip: "192.168.1.105".into(), ..Default::default() };
    facts.tailscale = Some(TailscaleStatus::default());
    facts.power = PowerSettings { available: true, rows: ["CPU Max (A76)", "NPU Max"].map(|l| PowerRow { key: l.into(), label: l.into(), steps: vec![step(2002, "2002 MHz"), step(1500, "1500 MHz")], value: 2002, stock: 2002 }).into() };
    facts.update = Some(UpdateStatus { version: "usbridge-wazw-1.0.10".into(), ..Default::default() });
    facts.about = vec![("Info".into(), [
        ("Temp", "46.5°C", "ok"), ("CPU", "8%", "ok"), ("Freq", "1011 MHz", ""), ("RAM", "740/1024 MB (74%)", ""), ("Version", "26-175047t", ""), ("Kernel", "FreeRTOS V11.3.0", ""), ("Uptime", "1d 4h 0m", ""),
        ("Serial", "0123456789abcdef0123456789abcdef0123456789abcdef", ""), ("Key", "f0a6-0000-0000-f6b4", ""), ("Confirm", "billing.usbridge.io", "warn"),
        ("cpul_thermal_zone", "45.9°C", "ok"), ("ddr_thermal_zone", "46.9°C", "ok"), ("npu_thermal_zone", "91.0°C", "error"), ("cpub_thermal_zone", "46.5°C", "ok"), ("gpu_thermal_zone", "46.5°C", "ok"),
    ].map(|(label, value, level)| InfoRow { label: label.into(), value: value.into(), level: level.into() }).into())];
    facts.card = SdCard { present: true, mounted: true, format_allowed: true, total_bytes: 64 << 30, used_bytes: 18 << 30, free_bytes: 46 << 30, snapshots: SnapshotTiming { quiet_period_sec: 30, max_snapshot_interval_sec: 1800, ..Default::default() }, ..Default::default() };
    facts.events = vec![event("hardware", "Mouse connected"), event("network", "wlan0 associated with Office_Lab_5G (192.168.1.105)")];
    facts.passthrough = Some(PassthroughStatus { available: true, driver_hint: "usbip-win2 is not installed.".into(), ..Default::default() });
    let input = |id: &str, name: &str| Input { id: id.into(), name: name.into() };
    host.here = Here {
        supported: Takes::all(),
        inputs: Inputs { microphones: vec![input("a", "Built-in Microphone"), input("b", "Headset Microphone (Jabra Evolve2 65)")], midi: vec![input("m", "USBridge MIDI")], cameras: vec![input("c", "USB Camera")] },
        on: ["mic".to_owned()].into(),
        ..Default::default()
    };
    let usb = |name: &str, vendor, product, kind| Found { id: name.into(), name: name.into(), vendor, product, kind, ..Default::default() };
    host.usb = vec![
        (usb("CS9711Fingerprint", 0x2541, 0x9711, Kind::Any), Stage::Off),
        (usb("Intuos S", 0x056a, 0x0374, Kind::Tablet), Stage::On),
        (usb("Razer Wolverine V2", 0x1532, 0x0a29, Kind::Gamepad), Stage::Busy(true)),
        (usb("USB 10/100 LAN adapter with a rather long name of its own", 0x1a86, 0x5394, Kind::Any), Stage::Failed("Windows uses this device with its own driver. See Driver info.".into())),
        (usb("USB Camera", 0x058e, 0x3864, Kind::Paced), Stage::Off),
        (usb("Razer Viper V3 Pro", 0x1532, 0x00c0, Kind::Protected), Stage::Off),
    ];
    host.modes = [("emulation".to_owned(), 1), ("address:ethernet".to_owned(), 1)].into();
    host
}

/// A computer, with sound outputs enough to be folded.
pub fn computer() -> Machine {
    let mut host = kvm();
    let facts = &mut host.facts;
    facts.devices.agent_os = "linux".into();
    (facts.identity, facts.edid, facts.devices.usb_endpoints) = Default::default();
    facts.video.virtual_display_supported = true;
    let outputs = facts.outputs.clone();
    facts.outputs.extend(outputs);
    host
}

pub fn open_host_page(window: &AppWindow, machine: &Machine, page: HostPage) {
    window.global::<Host>().set_page(page);
    fill_host(window, &[], &view::sections(machine, page));
}
