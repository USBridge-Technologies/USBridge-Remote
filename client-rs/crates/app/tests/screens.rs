//! Draws every page at desktop and phone width with sample data. Set
//! `USBRIDGE_SCREENSHOTS` to a folder to keep the pictures.

mod common;

use std::{fs::File, io::BufWriter, path::Path};

use slint::{ComponentHandle, ModelRc, SharedString, platform::software_renderer::PremultipliedRgbaColor};
use usbridge_client::{app::App, ui::*};
use usbridge_core::{logs::LogBuffer, storage::Storage};

fn list<T: Clone + 'static>(items: &[T]) -> ModelRc<T> {
    items.into()
}

fn gauge(share: f32, text: &str) -> Gauge {
    Gauge { known: true, share, text: text.into() }
}

fn sample(window: &AppWindow) {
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

    let log = window.global::<AppLog>();
    let line = |level, tag: &str, text: &str| LogRow { time: "14:22:08.120".into(), level, tag: tag.into(), module: "network".into(), text: text.into() };
    log.set_rows(list(&[line(Level::Info, "INFO", "connected"), line(Level::Warn, "WARN", "slow answer"), line(Level::Error, "ERROR", "connection lost")]));
    log.set_modules(list(&["All modules".into()]));
}

fn save(folder: &Path, name: &str, pixels: &[PremultipliedRgbaColor], (width, height): (u32, u32)) {
    let file = BufWriter::new(File::create(folder.join(format!("{name}.png"))).unwrap());
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.red, p.green, p.blue]).collect();
    encoder.write_header().unwrap().write_image_data(&bytes).unwrap();
}

#[test]
fn every_page_draws_at_both_widths() {
    usbridge_core::init_tls();
    let surface = common::install();
    let data = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let window = AppWindow::new().unwrap();
    let _app = App::new(Storage::open(data.path()).unwrap(), LogBuffer::default(), runtime.handle().clone(), &window);
    window.show().unwrap();
    sample(&window);
    let folder = std::env::var_os("USBRIDGE_SCREENSHOTS");
    let shell = window.global::<Shell>();
    let pages = [
        (Page::Connections, "connections"), (Page::Fleet, "fleet"), (Page::Activity, "activity"), (Page::Application, "application"), (Page::General, "general"),
        (Page::UserManager, "user"), (Page::SoftwareAgent, "agent"), (Page::Kvm, "kvm"), (Page::ResourceHub, "resources"),
    ];
    let dialogs = [(Dialog::Machine, "dialog-machine"), (Dialog::DeleteMachine, "dialog-delete"), (Dialog::PasteLink, "dialog-link"), (Dialog::Passphrase, "dialog-passphrase")];
    for (size, suffix) in [((1280, 800), ""), ((390, 800), "-phone")] {
        let shot = |name: &str| {
            let pixels = common::draw(&surface, size.0, size.1);
            let first = pixels[0];
            let drawn = pixels.iter().filter(|p| (p.red, p.green, p.blue) != (first.red, first.green, first.blue)).count();
            assert!(drawn > pixels.len() / 200, "{name}{suffix} is blank");
            if let Some(folder) = &folder {
                save(Path::new(folder), &format!("{name}{suffix}"), &pixels, size);
            }
        };
        for (page, name) in pages {
            shell.set_page(page);
            shot(name);
        }
        shell.set_page(Page::Connections);
        for (dialog, name) in dialogs {
            shell.set_dialog(dialog);
            shot(name);
        }
        shell.set_dialog(Dialog::None);
    }
}
