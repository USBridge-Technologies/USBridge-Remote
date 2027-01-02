//! Nothing sticks out sideways, of the window or of a dialog's card.

mod sample;

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::{ComponentHandle, LogicalSize, Model};
use usbridge_client::{app::App, ui::*};
use usbridge_core::{logs::LogBuffer, storage::Storage};

/// The narrowest window, phones, both sides of the change of layout, and desktops.
const WIDTHS: [f32; 8] = [360.0, 390.0, 600.0, 999.0, 1000.0, 1199.0, 1200.0, 1920.0];
const ROUNDING: f32 = 0.6;

fn span(element: &ElementHandle) -> (f32, f32) {
    let left = element.absolute_position().x;
    (left, left + element.size().width)
}

fn check(window: &AppWindow, name: &str, width: f32, found: &mut Vec<String>) {
    // The line between them goes from edge to edge; both keep their padding free.
    let parts = ["Modal::body", "Modal::buttons"].map(|id| ElementHandle::find_by_element_id(window, id).last());
    let in_card = parts.into_iter().flatten().flat_map(|part| {
        let (left, right) = span(&part);
        part.query_descendants().find_all().into_iter().map(move |e| (e, (left + 24.0, right - 24.0)))
    });
    // The tools of a phone's bar are moved under its edges.
    let place = |e: &ElementHandle| (e.absolute_position().x.to_bits(), e.absolute_position().y.to_bits(), e.size().width.to_bits(), e.size().height.to_bits());
    let moved: std::collections::HashSet<_> = ElementHandle::find_by_element_id(window, "PhoneTools::entries").flat_map(|bar| {
        let inside = bar.query_descendants().find_all();
        inside.into_iter().chain([bar])
    }).map(|e| place(&e)).collect();
    let all = ElementQuery::from_root(window).match_descendants().find_all().into_iter().map(|e| (e, (0.0, width)));
    for (element, (from, to)) in all.chain(in_card) {
        let (left, right) = span(&element);
        // Layouts and touch areas only repeat what the visible part says.
        if element.accessible_role().is_none() || moved.contains(&place(&element)) {
            continue;
        }
        if right > left && (left < from - ROUNDING || right > to + ROUNDING) {
            let what = element.accessible_label().or(element.id()).unwrap_or_default();
            found.push(format!("{name} at {width}: {} {what:?} takes {left}..{right} of {from}..{to}", element.type_name().unwrap_or_default()));
        }
    }
}

/// The explanation of a setting keeps its distance to the lines of the card.
fn check_room(window: &AppWindow, name: &str, width: f32, found: &mut Vec<String>) {
    for row in ElementHandle::find_by_element_type_name(window, "SettingRow") {
        let (top, bottom) = (row.absolute_position().y, row.absolute_position().y + row.size().height);
        for text in row.query_descendants().match_inherits("Text").find_all() {
            let (from, to) = (text.absolute_position().y, text.absolute_position().y + text.size().height);
            if from < top + 20.0 - ROUNDING || to > bottom - 20.0 + ROUNDING {
                found.push(format!("{name} at {width}: {:?} takes {from}..{to} of {top}..{bottom}", text.accessible_label().unwrap_or_default()));
            }
        }
    }
}

#[test]
fn nothing_sticks_out() {
    i_slint_backend_testing::init_no_event_loop();
    usbridge_core::init_tls();
    let data = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let window = AppWindow::new().unwrap();
    let _app = App::new(Storage::open(data.path()).unwrap(), LogBuffer::default(), runtime.handle().clone(), &window);
    sample::sample(&window);
    window.show().unwrap();
    let (shell, session) = (window.global::<Shell>(), window.global::<Session>());
    let (kvm, computer, mut found) = (sample::kvm(), sample::computer(), Vec::new());
    for width in WIDTHS {
        window.window().set_size(LogicalSize::new(width, 800.0));
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
        for page in [Page::General, Page::UserManager] {
            shell.set_page(page);
            check_room(&window, "settings", width, &mut found);
        }
        let mut check = |name: &str| check(&window, name, width, &mut found);
        for (page, name) in sample::PAGES {
            shell.set_page(page);
            check(name);
        }
        window.global::<User>().set_sync_ready(false);
        shell.set_page(Page::UserManager);
        check("user-passphrase");
        window.global::<User>().set_sync_ready(true);
        shell.set_page(Page::Connections);
        window.global::<Machines>().set_tailscale_logged_in(false);
        check("connections-signed-out");
        window.global::<Machines>().set_tailscale_logged_in(true);
        for (dialog, name) in sample::DIALOGS {
            shell.set_dialog(dialog);
            check(name);
        }
        session.set_attempt("A KVM with a rather long name that has to be cut".into());
        shell.set_dialog(Dialog::None);
        check("connecting");
        session.set_attempt_error("The machine does not answer. Check that it is switched on and that this device is in the same network, or connect through Tailscale.".into());
        check("connecting-failed");
        session.set_attempt("".into());
        session.set_attempt_error("".into());
        sample::sharing(&window, true);
        shell.set_dialog(Dialog::Share);
        check("dialog-share-guests");
        sample::sharing(&window, false);
        window.global::<Machines>().set_over_usb(true);
        shell.set_dialog(Dialog::Machine);
        check("dialog-over-usb");
        window.global::<Machines>().set_over_usb(false);
        shell.set_dialog(Dialog::None);
        for (phase, name) in [(SessionPhase::Connecting, "session-connecting"), (SessionPhase::Failed, "session-failed"), (SessionPhase::Live, "session-live")] {
            session.set_phase(phase);
            check(name);
        }
        let host = window.global::<Host>();
        for (page, name) in sample::HOST_PAGES {
            sample::open_host_page(&window, &kvm, page);
            check(name);
        }
        sample::open_host_page(&window, &computer, HostPage::Overview);
        check("overview-computer");
        for (page, name) in [(HostPage::Storage, "storage-computer"), (HostPage::Profile, "profile-computer")] {
            sample::open_host_page(&window, &computer, page);
            check(name);
        }
        host.set_page(HostPage::Control);
        host.set_drawer(true);
        check("session-drawer");
        host.set_drawer(false);
        session.set_menu(SessionMenu::More);
        for (menu, name) in [(SessionMenu::KeepAlive, "session-more-keep-alive"), (SessionMenu::Note, "session-more-stats")] {
            session.set_submenu(menu);
            check(name);
        }
        session.set_submenu(SessionMenu::None);
        session.set_menu(SessionMenu::None);
        for (topic, name) in sample::TOPICS {
            window.global::<Host>().set_page(HostPage::Benchmark);
            sample::open_topic(&window, topic);
            check(name);
        }
        window.global::<Host>().set_page(HostPage::Control);
        for (menu, name) in [(SessionMenu::More, "session-more"), (SessionMenu::Tools, "session-tools"), (SessionMenu::KeepAlive, "session-keep-alive"), (SessionMenu::Note, "session-stats"), (SessionMenu::Layout, "session-layout"), (SessionMenu::Mouse, "session-mouse"), (SessionMenu::Clipboard, "session-clipboard"), (SessionMenu::Wifi, "session-wifi")] {
            session.set_menu(menu);
            check(name);
        }
        host.set_kvm(true);
        sample::hardware(&window);
        // The same place, whichever menu was open before.
        let places = [SessionMenu::None, SessionMenu::Tools, SessionMenu::Mouse].map(|before| {
            for menu in [before, SessionMenu::Card] {
                session.set_menu(menu);
                i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
                // Drawing asks for the places, as on a real screen.
                let _ = ElementQuery::from_root(&window).match_descendants().find_all().iter().map(span).count();
            }
            span(&ElementHandle::find_by_accessible_label(&window, "Card settings").last().unwrap())
        });
        assert!(places.iter().all(|place| *place == places[0]), "at {width}: {places:?}");
        for (menu, name) in [(SessionMenu::None, "kvm-bar"), (SessionMenu::Network, "kvm-network"), (SessionMenu::Card, "kvm-card"), (SessionMenu::Tools, "kvm-tools")] {
            session.set_menu(menu);
            check(name);
        }
        host.set_kvm(false);
        session.set_menu(SessionMenu::None);
        for (dialog, name) in sample::SESSION_DIALOGS {
            shell.set_dialog(dialog);
            check(name);
        }
        shell.set_dialog(Dialog::Scripts);
        for (view, name) in [(ScriptView::Edit, "dialog-scripts-edit"), (ScriptView::Log, "dialog-scripts-log")] {
            sample::scripts(&window, view);
            check(name);
        }
        sample::scripts(&window, ScriptView::Edit);
        window.global::<Scripts>().set_fresh(true);
        window.global::<Scripts>().set_leaving(true);
        check("dialog-scripts-new");
        window.global::<Scripts>().set_leaving(false);
        sample::scripts(&window, ScriptView::List);
        shell.set_dialog(Dialog::None);
        let game = window.global::<Game>();
        for menu in [SessionMenu::Game, SessionMenu::GameQuick] {
            session.set_menu(menu);
            check("session-game");
        }
        session.set_menu(SessionMenu::None);
        game.invoke_switch(true);
        check("session-game-controls");
        game.invoke_edit();
        for control in 0..game.get_board().row_count() as i32 {
            game.invoke_select(control);
            check("game-editor");
        }
        game.invoke_finish(false);
        game.invoke_switch(false);
        session.set_keyboard(true);
        check("session-keyboard");
        session.set_keyboard(false);
        // The fullest bar there can be.
        session.invoke_choose_preset(2);
        check("session-everything");
        session.invoke_choose_preset(1);
        session.set_phase(SessionPhase::Closed);
    }
    found.sort();
    found.dedup();
    assert!(found.is_empty(), "{} places:\n{}", found.len(), found.join("\n"));
}
