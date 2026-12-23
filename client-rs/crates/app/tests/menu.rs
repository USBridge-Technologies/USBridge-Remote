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
    let (session, host) = (window.global::<Session>(), window.global::<Host>());
    session.set_phase(SessionPhase::Live);
    host.set_available(true);
    let press = |label: &str| control(&window, label).unwrap_or_else(|| panic!("no control named {label:?}")).invoke_accessible_default_action();

    press("Menu");
    assert!(host.get_drawer());
    assert!(control(&window, "Device Profile").is_none(), "a computer has none");
    host.set_kvm(true);
    host.set_drawer(false);
    let pages = [
        ("Overview", HostPage::Overview), ("Storage & Backups", HostPage::Storage), ("Device Profile", HostPage::Profile), ("Network", HostPage::Network),
        ("System", HostPage::System), ("Storage (SD Card)", HostPage::SdCard), ("Event Log", HostPage::Events), ("Power", HostPage::Power),
    ];
    for (name, page) in pages {
        press("Menu");
        press(name);
        assert!(host.get_page() == page && !host.get_drawer(), "{name}");
    }
    press("To Control");
    assert!(host.get_page() == HostPage::Control);
    press("Menu");
    press("Disconnect");
    assert!(session.get_phase() == SessionPhase::Closed && !host.get_drawer() && !host.get_available());
}
