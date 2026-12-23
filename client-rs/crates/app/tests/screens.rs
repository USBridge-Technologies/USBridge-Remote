//! Draws every page at desktop and phone width with sample data. Set
//! `USBRIDGE_SCREENSHOTS` to a folder to keep the pictures.

mod common;
mod sample;

use std::{fs::File, io::BufWriter, path::Path};

use slint::{ComponentHandle, platform::software_renderer::PremultipliedRgbaColor};
use usbridge_client::{app::App, ui::*};
use usbridge_core::{logs::LogBuffer, storage::Storage};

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
    sample::sample(&window);
    let folder = std::env::var_os("USBRIDGE_SCREENSHOTS");
    let (shell, kvm) = (window.global::<Shell>(), sample::kvm());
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
        for (page, name) in sample::PAGES {
            shell.set_page(page);
            shot(name);
        }
        shell.set_page(Page::Connections);
        for (dialog, name) in sample::DIALOGS {
            shell.set_dialog(dialog);
            shot(name);
        }
        window.global::<Machines>().set_over_usb(true);
        shell.set_dialog(Dialog::Machine);
        shot("dialog-over-usb");
        window.global::<Machines>().set_over_usb(false);
        shell.set_dialog(Dialog::None);

        let session = window.global::<Session>();
        for (phase, name) in [(SessionPhase::Connecting, "session-connecting"), (SessionPhase::Failed, "session-failed"), (SessionPhase::Live, "session-live")] {
            session.set_phase(phase);
            session.set_pin(if phase == SessionPhase::Connecting { "0417" } else { "" }.into());
            shot(name);
        }
        for (menu, name) in [(SessionMenu::Size, "session-menu"), (SessionMenu::More, "session-more"), (SessionMenu::Tools, "session-tools")] {
            session.set_menu(menu);
            shot(name);
        }
        session.set_menu(SessionMenu::None);
        let host = window.global::<Host>();
        for (page, name) in sample::HOST_PAGES {
            sample::open_host_page(&window, &kvm, page);
            shot(&format!("host-{name}"));
        }
        sample::open_host_page(&window, &sample::computer(), HostPage::Overview);
        shot("host-computer");
        host.set_page(HostPage::Control);
        host.set_drawer(true);
        shot("session-drawer");
        host.set_drawer(false);
        for (dialog, name) in sample::SESSION_DIALOGS {
            shell.set_dialog(dialog);
            shot(name);
        }
        shell.set_dialog(Dialog::None);
        session.set_phase(SessionPhase::Closed);
    }
}
