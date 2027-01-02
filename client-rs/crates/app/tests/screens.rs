//! Draws every page at desktop and phone width with sample data. Set
//! `USBRIDGE_SCREENSHOTS` to a folder to keep the pictures.

mod common;
mod sample;

use std::{fs::File, io::BufWriter, path::Path};

use slint::{ComponentHandle, LogicalPosition, platform::{PointerEventButton, WindowEvent, software_renderer::PremultipliedRgbaColor}};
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
    for (size, suffix) in [((1280, 800), ""), ((390, 800), "-phone"), ((844, 390), "-sideways")] {
        let shot = |name: &str| {
            let pixels = common::draw(&surface, size.0, size.1);
            let first = pixels[0];
            let drawn = pixels.iter().filter(|p| (p.red, p.green, p.blue) != (first.red, first.green, first.blue)).count();
            assert!(drawn > pixels.len() / 200, "{name}{suffix} is blank");
            if let Some(folder) = &folder {
                save(Path::new(folder), &format!("{name}{suffix}"), &pixels, size);
            }
        };
        let (session, game) = (window.global::<Session>(), window.global::<Game>());
        session.set_phase(SessionPhase::Live);
        for (menu, name) in [(SessionMenu::Game, "game"), (SessionMenu::GameQuick, "game-quick")] {
            game.invoke_choose("game:GTA V".into());
            game.invoke_choose("preset-silksong-pad".into());
            session.set_menu(menu);
            shot(name);
        }
        session.set_menu(SessionMenu::None);
        shot("game-controls");
        game.invoke_edit();
        shot("game-editor");
        game.invoke_select(6);
        shot("game-editor-selected");
        game.invoke_finish(false);
        game.invoke_switch(false);
        if suffix == "-sideways" {
            window.global::<Host>().set_page(HostPage::Control);
            for (menu, name) in [(SessionMenu::Mouse, "session-mouse"), (SessionMenu::Tools, "session-tools"), (SessionMenu::Game, "session-game")] {
                session.set_menu_x(420.0);
                session.set_menu_centered(true);
                session.set_menu(menu);
                shot(name);
            }
            session.set_menu(SessionMenu::None);
            window.global::<Host>().set_drawer(true);
            shot("session-drawer");
            window.global::<Host>().set_drawer(false);
            for (dialog, name) in [(Dialog::VideoSettings, "dialog-video"), (Dialog::Appearance, "dialog-appearance")] {
                shell.set_dialog(dialog);
                shot(name);
            }
            shell.set_dialog(Dialog::None);
        }
        session.set_phase(SessionPhase::Closed);
        if suffix == "-sideways" {
            // Only a picture is looked at that way.
            continue;
        }
        for (page, name) in sample::PAGES {
            shell.set_page(page);
            shot(name);
        }
        sample::activity(&window);
        shell.set_page(Page::Activity);
        shot("activity");
        window.global::<User>().set_sync_ready(false);
        shell.set_page(Page::UserManager);
        shot("user-passphrase");
        window.global::<User>().set_sync_ready(true);
        shell.set_page(Page::Connections);
        for (dialog, name) in sample::DIALOGS {
            shell.set_dialog(dialog);
            shot(name);
        }
        // The menu of Tailscale, with a login and without.
        shell.set_dialog(Dialog::None);
        let click = |x, y| {
            let position = LogicalPosition::new(x, y);
            window.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
            window.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
        };
        let (x, y) = if suffix.is_empty() { (945.0, 48.0) } else { (290.0, 24.0) };
        for (logged_in, name) in [(true, "connections-tailscale"), (false, "connections-tailscale-out")] {
            window.global::<Machines>().set_tailscale_logged_in(logged_in);
            window.global::<Machines>().set_tailscale_login(if logged_in { "felix@usbridge.io" } else { "" }.into());
            click(x, y);
            shot(name);
            // Beside the menu, which closes it.
            click(20.0, 700.0);
        }
        window.global::<Machines>().set_tailscale_logged_in(true);
        let session = window.global::<Session>();
        session.set_attempt("A KVM with a rather long name that has to be cut".into());
        shell.set_dialog(Dialog::None);
        shot("connecting");
        session.set_attempt_error("The machine does not answer. Check that it is switched on and that this device is in the same network, or connect through Tailscale.".into());
        shot("connecting-failed");
        session.set_attempt("".into());
        session.set_attempt_error("".into());
        sample::sharing(&window, true);
        shell.set_dialog(Dialog::Share);
        shot("dialog-share-guests");
        sample::sharing(&window, false);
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
        session.set_menu(SessionMenu::More);
        for (menu, name) in [(SessionMenu::KeepAlive, "session-more-keep-alive"), (SessionMenu::Note, "session-more-stats")] {
            session.set_submenu(menu);
            shot(name);
        }
        session.set_submenu(SessionMenu::None);
        session.set_menu(SessionMenu::None);
        for (topic, name) in sample::TOPICS {
            window.global::<Host>().set_page(HostPage::Benchmark);
            sample::open_topic(&window, topic);
            shot(name);
        }
        window.global::<Host>().set_page(HostPage::Control);
        for (menu, name) in [(SessionMenu::Size, "session-menu"), (SessionMenu::Display, "session-display"), (SessionMenu::Layout, "session-layout"), (SessionMenu::Mouse, "session-mouse"), (SessionMenu::Clipboard, "session-clipboard"), (SessionMenu::Wifi, "session-wifi"), (SessionMenu::More, "session-more"), (SessionMenu::Tools, "session-tools"), (SessionMenu::KeepAlive, "session-keep-alive"), (SessionMenu::Note, "session-stats")] {
            session.set_menu(menu);
            shot(name);
        }
        let host = window.global::<Host>();
        host.set_kvm(true);
        sample::hardware(&window);
        for (menu, name) in [(SessionMenu::None, "kvm-bar"), (SessionMenu::Network, "kvm-network"), (SessionMenu::Card, "kvm-card"), (SessionMenu::Tools, "kvm-tools")] {
            session.set_menu(menu);
            shot(name);
        }
        host.set_kvm(false);
        session.set_menu(SessionMenu::None);
        session.set_keyboard(true);
        shot("session-keyboard");
        session.set_keyboard(false);
        for (page, name) in sample::HOST_PAGES {
            sample::open_host_page(&window, &kvm, page);
            shot(&format!("host-{name}"));
        }
        sample::open_host_page(&window, &sample::computer(), HostPage::Overview);
        shot("host-computer");
        for (page, name) in [(HostPage::Storage, "host-computer-storage"), (HostPage::Profile, "host-computer-profile")] {
            sample::open_host_page(&window, &sample::computer(), page);
            shot(name);
        }
        host.set_page(HostPage::Control);
        host.set_drawer(true);
        shot("session-drawer");
        host.set_drawer(false);
        for (dialog, name) in sample::SESSION_DIALOGS {
            shell.set_dialog(dialog);
            shot(name);
        }
        // The bar is at its widest, and the window with it.
        window.global::<Session>().invoke_choose_preset(2);
        shell.set_dialog(Dialog::Appearance);
        shot("dialog-appearance-all");
        window.global::<Session>().invoke_choose_preset(1);
        sample::hardware(&window);
        shell.set_dialog(Dialog::Scripts);
        for (view, name) in [(ScriptView::Edit, "dialog-scripts-edit"), (ScriptView::Log, "dialog-scripts-log")] {
            sample::scripts(&window, view);
            shot(name);
        }
        sample::scripts(&window, ScriptView::Edit);
        window.global::<Scripts>().set_fresh(true);
        window.global::<Scripts>().set_leaving(true);
        shot("dialog-scripts-new");
        window.global::<Scripts>().set_leaving(false);
        sample::scripts(&window, ScriptView::List);
        let mcp = window.global::<Mcp>();
        for on in [false, true] {
            mcp.set_running(on);
            mcp.set_vision(false);
            mcp.set_models(on);
            mcp.set_models_note(if on { "Downloading… 34%" } else { "" }.into());
            mcp.set_models_failed(false);
            shell.set_dialog(Dialog::Mcp);
            shot(if on { "dialog-mcp-running" } else { "dialog-mcp-stopped" });
        }
        shell.set_dialog(Dialog::None);
        session.set_phase(SessionPhase::Closed);
    }
}
