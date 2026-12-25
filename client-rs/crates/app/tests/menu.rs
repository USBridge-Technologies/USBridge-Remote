//! The menu of a session on a phone leads to every page and back.

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use slint::{ComponentHandle, LogicalSize};
use usbridge_client::{app::App, ui::*};
use usbridge_core::{logs::LogBuffer, storage::Storage};

fn control(window: &AppWindow, label: &str) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(window, label).filter(|e| e.accessible_role() != Some(AccessibleRole::Text)).last()
}

#[test]
fn every_page_is_a_press_away() {
    i_slint_backend_testing::init_no_event_loop();
    usbridge_core::init_tls();
    let data = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let window = AppWindow::new().unwrap();
    window.window().set_size(LogicalSize::new(360.0, 780.0));
    let _app = App::new(Storage::open(data.path()).unwrap(), LogBuffer::default(), runtime.handle().clone(), &window);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
    // The phone's Back closes a menu, and does nothing else.
    control(&window, "Add").unwrap().invoke_accessible_default_action();
    assert!(control(&window, "Paste Link").is_some());
    // Built for a desktop here: a KVM's cable, and a camera on Windows.
    assert!(control(&window, "Over USB").is_some() && control(&window, "Scan QR Code").is_some() == cfg!(windows));
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
    let back = slint::platform::WindowEvent::KeyPressed { text: slint::platform::Key::Back.into() };
    let answer = window.window().dispatch_event_with_result(back).unwrap();
    assert_eq!(answer, slint::platform::WindowEventDispatchResult::Accepted, "Android leaves the app otherwise");
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
    assert!(control(&window, "Paste Link").is_none());

    // A dialog opened from a menu gets the keys, too.
    control(&window, "Add").unwrap().invoke_accessible_default_action();
    let item = control(&window, "Paste Link").unwrap();
    // A menu's own parts are placed from its corner, below the button.
    let (at, size) = (item.absolute_position(), item.size());
    let (add, below) = (control(&window, "Add").unwrap(), 6.0);
    let corner = (add.absolute_position().x + add.size().width - 224.0, add.absolute_position().y + add.size().height + below);
    let position = slint::LogicalPosition::new(corner.0 + at.x + size.width / 2.0, corner.1 + at.y + size.height / 2.0);
    let button = slint::platform::PointerEventButton::Left;
    window.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
    window.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
    assert!(window.global::<Shell>().get_dialog() == Dialog::PasteLink);
    assert!(control(&window, "Paste Link").is_none(), "the menu is gone");
    let back = slint::platform::WindowEvent::KeyPressed { text: slint::platform::Key::Back.into() };
    let answer = window.window().dispatch_event_with_result(back).unwrap();
    assert_eq!(answer, slint::platform::WindowEventDispatchResult::Accepted);
    assert!(window.global::<Shell>().get_dialog() == Dialog::None);

    let (session, host) = (window.global::<Session>(), window.global::<Host>());
    session.set_phase(SessionPhase::Live);
    host.set_available(true);
    let press = |label: &str| control(&window, label).unwrap_or_else(|| panic!("no control named {label:?}")).invoke_accessible_default_action();

    press("Menu");
    assert!(host.get_drawer());
    assert!(control(&window, "Device Profile").is_none(), "closed until it is asked for");
    press("Devices");
    assert!(control(&window, "Device Profile").is_some());
    let shell = window.global::<Shell>();
    press("Scripts");
    assert!(shell.get_dialog() == Dialog::KvmOnly && host.get_missing() == "Scripts", "a computer is told what a KVM has");
    for (name, dialog) in [("MCP", Dialog::Mcp), ("Appearance", Dialog::Appearance)] {
        shell.set_dialog(Dialog::None);
        press("Menu");
        press(name);
        assert!(shell.get_dialog() == dialog && !host.get_drawer(), "{name}");
    }
    shell.set_dialog(Dialog::None);
    press("Menu");
    press("Benchmark");
    press("System Load");
    assert!(host.get_page() == HostPage::Benchmark && window.global::<Bench>().get_topic() == BenchTopic::Load);
    host.set_page(HostPage::Control);
    host.set_kvm(true);
    host.set_drawer(false);
    let pages = [
        ("Overview", HostPage::Overview), ("USB-Passthrough", HostPage::Usb), ("Storage & Backups", HostPage::Storage), ("Device Profile", HostPage::Profile),
        ("Scripts", HostPage::Scripts), ("Snapshots", HostPage::Snapshots), ("Network", HostPage::Network), ("System", HostPage::System),
        ("Storage (SD Card)", HostPage::SdCard), ("Event Log", HostPage::Events),
    ];
    for (name, page) in pages {
        press("Menu");
        for group in ["Devices", "Hardware Settings"] {
            if control(&window, name).is_none() {
                press(group);
            }
        }
        press(name);
        assert!(host.get_page() == page && !host.get_drawer(), "{name}");
    }
    press("To Control");
    assert!(host.get_page() == HostPage::Control);
    press("Menu");
    press("Disconnect");
    assert!(session.get_phase() == SessionPhase::Closed && !host.get_drawer() && !host.get_available());
}
