//! Every page and dialog, filled with something to show.

use slint::{ComponentHandle, ModelRc, SharedString};
use usbridge_client::ui::*;

pub const PAGES: [(Page, &str); 9] = [
    (Page::Connections, "connections"), (Page::Fleet, "fleet"), (Page::Activity, "activity"), (Page::Application, "application"), (Page::General, "general"),
    (Page::UserManager, "user"), (Page::SoftwareAgent, "agent"), (Page::Kvm, "kvm"), (Page::ResourceHub, "resources"),
];
pub const DIALOGS: [(Dialog, &str); 7] = [
    (Dialog::Machine, "dialog-machine"), (Dialog::DeleteMachine, "dialog-delete"), (Dialog::PasteLink, "dialog-link"), (Dialog::Share, "dialog-share"),
    (Dialog::Passphrase, "dialog-passphrase"), (Dialog::ResetPassphrase, "dialog-reset"), (Dialog::DeleteAccount, "dialog-account"),
];
pub const SESSION_DIALOGS: [(Dialog, &str); 3] = [(Dialog::StartStream, "dialog-start"), (Dialog::VideoSettings, "dialog-video"), (Dialog::Host, "dialog-host")];

fn list<T: Clone + 'static>(items: &[T]) -> ModelRc<T> {
    items.into()
}

fn gauge(share: f32, text: &str) -> Gauge {
    Gauge { known: true, share, text: text.into() }
}

pub fn sample(window: &AppWindow) {
    let machine = |name: &str, os, presence, status: &str, kind: &str, guests, lan: &str, ts: &str, via| MachineRow {
        name: name.into(), os, presence, status: status.into(), kind: kind.into(), guests, lan: lan.into(), tailscale: ts.into(), via_tailscale: via, synced: true, auto_register: true,
    };
    let machines = window.global::<Machines>();
    machines.set_count("5 machines".into());
    machines.set_rows(list(&[
        machine("Connection 6", Os::Macos, Presence::Online, "Online", "Agent", 1, "192.168.200.42", "100.104.80.51", true),
        machine("Connection 4", Os::Linux, Presence::HighLoad, "Online", "Agent", 2, "192.168.200.29:8081", "100.127.250.21:8081", false),
        machine("Connection 2", Os::Windows, Presence::Offline, "Offline · 2h ago", "Agent", 0, "192.168.1.101", "100.115.234.46", true),
        machine("A machine with a rather long name that has to be cut", Os::Windows, Presence::Online, "Online", "Agent", 0, "192.168.200.15", "100.103.193.52", true),
        machine("Connection 5", Os::Kvm, Presence::Online, "Online", "KVM", 1, "192.168.200.46", "", false),
    ]));
    let user = window.global::<User>();
    user.set_email("felix@usbridge.io".into());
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

    let activity = window.global::<Activity>();
    let details = list(&[Detail { name: "Old value".into(), value: "Auto".into() }, Detail { name: "New value".into(), value: "Vulkan".into() }]);
    let entry = |action: &str| ActivityRow { time: "Dec 16, 14:22:08".into(), action: action.into(), category: "Settings".into(), actor: "User".into(), target: "Connection 4".into(), details: details.clone() };
    activity.set_rows(list(&[entry("Changed video renderer"), entry("Added connection")]));
    activity.set_targets(list(&["All targets".into()]));
    activity.set_expanded(0);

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
    session.set_refresh_rates(texts(&["60 Hz"]));
    session.set_codecs(texts(&["H.265"]));
    session.set_bitrates(texts(&["20 Mbit/s"]));
    session.set_can_virtual(true);
    session.set_can_be_main(true);
    session.set_can_be_only(true);
    session.set_hdr_available(true);

    let host = window.global::<Host>();
    host.set_available(true);
    host.set_kvm(true);
    let row = |sign, title: &str, note: &str, control| HostRow { id: title.into(), sign, title: title.into(), note: note.into(), control, ..Default::default() };
    let long = "Needs 2 IN + 1 OUT of the KVM's USB port, 1 IN free. Turn another device off first.";
    host.set_sections(list(&[
        HostSection {
            title: "Keyboard and mouse".into(),
            note: SharedString::default(),
            rows: list(&[
                HostRow { on: true, ..row(Sign::Keyboard, "Keyboard", "", Control::Switch) },
                HostRow { options: texts(&["Absolute", "Relative"]), ..row(Sign::Mouse, "Mouse", "", Control::Switch) },
            ]),
        },
        HostSection {
            title: "Screens".into(),
            note: "The one selected is streamed.".into(),
            rows: list(&[
                HostRow { on: true, badge: "Main".into(), menu: texts(&["Turn off"]), ..row(Sign::Monitor, "A monitor with a rather long name", "card1-HDMI-A-2", Control::Radio) },
                HostRow { menu: texts(&["Remove"]), ..row(Sign::Monitor, "1920x1080@60", "Virtual display", Control::Radio) },
                HostRow { action: "Add…".into(), ..row(Sign::None, "Virtual display", "A screen that exists only for you, at any size.", Control::Button) },
            ]),
        },
        HostSection {
            title: "Others".into(),
            note: SharedString::default(),
            rows: list(&[
                HostRow { locked: true, options: texts(&["Automatic", "Share Wi-Fi"]), ..row(Sign::Network, "Network card", long, Control::Switch) },
                HostRow { badge: "2/4 IN · 0/4 OUT".into(), ..row(Sign::None, "In use", long, Control::None) },
                HostRow { options: texts(&["UAC1", "UAC2"]), ..row(Sign::Sound, "USB sound card", "", Control::Radio) },
                HostRow { action: "Format…".into(), ..row(Sign::Drive, "3.1 GB of 29.7 GB used", "26.6 GB free", Control::Danger) },
            ]),
        },
    ]));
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
    log.set_rows(list(&[line(Level::Info, "INFO", "connected"), line(Level::Warn, "WARN", "slow answer"), line(Level::Error, "ERROR", "connection lost")]));
    log.set_modules(list(&["All modules".into()]));
}
