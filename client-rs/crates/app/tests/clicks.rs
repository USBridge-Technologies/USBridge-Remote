//! Drives the real window through its accessibility tree.

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use slint::{ComponentHandle, LogicalSize, Model};
use usbridge_client::{app::App, ui::*};
use usbridge_core::{logs::LogBuffer, storage::Storage};

fn press(window: &AppWindow, label: &str) {
    // The last match is on top: a dialog and the page can share a name.
    let element = ElementHandle::find_by_accessible_label(window, label)
        .filter(|e| e.accessible_role() != Some(AccessibleRole::Text))
        .last()
        .unwrap_or_else(|| panic!("no control named {label:?}"));
    element.invoke_accessible_default_action();
}

#[test]
fn adding_editing_and_deleting_a_machine() {
    i_slint_backend_testing::init_no_event_loop();
    usbridge_core::init_tls();
    let data = tempfile::tempdir().unwrap();
    let storage = Storage::open(data.path()).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let window = AppWindow::new().unwrap();
    window.window().set_size(LogicalSize::new(1280.0, 800.0));
    let _app = App::new(storage, LogBuffer::default(), runtime.handle().clone(), &window);
    // Change callbacks, which note the new width, run with the clock.
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
    let (shell, machines) = (window.global::<Shell>(), window.global::<Machines>());

    // A note slides in from the bottom, stays a while, and slides out again.
    let wait = |ms| i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
    let note = || ElementHandle::find_by_accessible_label(&window, "Link copied").next().map_or(f32::MAX, |e| e.absolute_position().y);
    // As drawing the page does: only what was seen before moves.
    assert_eq!(note(), f32::MAX);
    shell.set_notice("Link copied".into());
    wait(10);
    let start = note();
    wait(150);
    let halfway = note();
    wait(400);
    let rest = note();
    assert!(start > halfway && halfway > rest && rest < 800.0 && rest > 700.0, "{start} {halfway} {rest}");
    wait(4000);
    assert!((note() - rest).abs() < 1.0 && !shell.get_notice().is_empty(), "not yet");
    wait(600);
    wait(1000);
    assert!(shell.get_notice().is_empty() && note() > 800.0);

    // Tailscale turns on only with a login; until then its toggle is locked.
    let asked = std::rc::Rc::new(std::cell::Cell::new(None));
    let heard = asked.clone();
    machines.on_set_tailscale(move |on| heard.set(Some(on)));
    let toggle = || ElementHandle::find_by_accessible_label(&window, "Tailscale").find(|e| e.accessible_role() == Some(AccessibleRole::Switch)).unwrap();
    machines.set_tailscale_logged_in(false);
    machines.set_tailscale_on(false);
    toggle().invoke_accessible_default_action();
    assert_eq!((asked.get(), toggle().accessible_checked()), (None, Some(false)));
    machines.set_tailscale_logged_in(true);
    toggle().invoke_accessible_default_action();
    assert_eq!(asked.get(), Some(true));

    // Logging in is offered on every page until it is done.
    let offers = || ElementHandle::find_by_accessible_label(&window, "Log in").count() > 0;
    assert!(offers());
    window.global::<User>().set_email("a@b.c".into());
    assert!(!offers());
    shell.set_page(Page::UserManager);
    press(&window, "Delete account");
    assert!(shell.get_dialog() == Dialog::DeleteAccount);
    shell.set_dialog(Dialog::None);
    window.global::<User>().set_email("".into());
    assert!(offers());
    shell.set_page(Page::Connections);

    machines.invoke_add();
    assert!(shell.get_dialog() == Dialog::Machine);
    press(&window, "Save");
    assert!(shell.get_dialog() == Dialog::Machine, "nothing is saved without an address and a token");
    // Only what is not in the tailnet yet can be added to it.
    let offered = || ElementHandle::find_by_accessible_label(&window, "Auto-registration").any(|e| e.accessible_role() == Some(AccessibleRole::Switch) && e.accessible_checked() == Some(true));
    assert!(offered(), "on unless it is turned off");
    machines.set_form_tailscale("100.64.0.7".into());
    assert!(!offered());
    machines.set_form_tailscale("".into());
    machines.set_form_lan("10.0.0.7".into());
    machines.set_form_token("secret-token".into());
    press(&window, "Save");
    assert!(shell.get_dialog() == Dialog::None);
    let row = machines.get_rows().row_data(0).unwrap();
    assert_eq!((row.lan.as_str(), row.via_tailscale, row.synced), ("10.0.0.7", false, false));
    assert_eq!(machines.get_count(), "1 machine");

    assert!(row.auto_register);
    // What it is shows after the first connection, which can be tried any time.
    let named = |label: &str| ElementHandle::find_by_accessible_label(&window, label).count() > 0;
    assert!(row.kind.is_empty() && !named("·  Agent") && !named("·  KVM"));
    machines.set_rows(slint::ModelRc::new(slint::VecModel::from(vec![MachineRow { presence: Presence::Offline, ..row.clone() }])));
    // The page stays while it is tried, which can be given up.
    let session = window.global::<Session>();
    press(&window, "Connect");
    assert_eq!(session.get_attempt(), row.name);
    assert!(!row.name.is_empty() && session.get_phase() == SessionPhase::Closed);
    press(&window, "Cancel");
    assert!(session.get_attempt().is_empty() && !named("Cancel"));
    // A failure says why, and can be tried again or closed.
    press(&window, "Connect");
    session.set_attempt_error("It does not answer.".into());
    assert!(named("It does not answer."));
    press(&window, "Try again");
    assert!(session.get_attempt_error().is_empty() && named("Cancel"));
    press(&window, "Cancel");
    let tried = std::rc::Rc::new(std::cell::Cell::new(None));
    let heard = tried.clone();
    machines.on_connect(move |row| heard.set(Some(row)));
    press(&window, "Connect");
    assert_eq!(tried.get(), Some(0));
    machines.invoke_edit(0);
    machines.set_form_name("Studio".into());
    press(&window, "Save");
    assert_eq!(machines.get_rows().row_data(0).unwrap().name, "Studio");

    // The list is looked through every few seconds, which leaves its menus open.
    // Sharing begins with an operator's rights, which can be changed one by one.
    let sharing = window.global::<Sharing>();
    let rights = || sharing.get_rights().iter().collect::<Vec<_>>();
    sharing.invoke_open(0);
    assert!(shell.get_dialog() == Dialog::Share && sharing.get_name() == "Studio" && sharing.get_preset() == 1);
    assert_eq!(rights().iter().filter(|on| **on).count(), 6);
    press(&window, "Gamepads");
    assert!(rights()[4] && sharing.get_preset() == -1);
    press(&window, "Gamepads");
    assert_eq!(sharing.get_preset(), 1);
    press(&window, "Viewer");
    assert_eq!(rights().iter().position(|on| !on), Some(2));
    // Nothing is sent before the machine answered and there is an address.
    let sent = std::rc::Rc::new(std::cell::Cell::new(0));
    let heard = sent.clone();
    sharing.on_invite(move || heard.set(heard.get() + 1));
    press(&window, "Send invitation");
    sharing.set_known(true);
    sharing.set_full(false);
    press(&window, "Send invitation");
    assert_eq!(sent.get(), 0);
    sharing.set_email("a@b.c".into());
    press(&window, "Send invitation");
    assert_eq!(sent.get(), 1);
    sharing.set_full(true);
    press(&window, "Send invitation");
    assert_eq!(sent.get(), 1);
    shell.set_dialog(Dialog::None);

    let menu = || ElementHandle::find_by_accessible_label(&window, "Share…").count() > 0;
    assert!(!menu());
    press(&window, "More");
    wait(50);
    assert!(menu());
    machines.invoke_set_filter(0);
    wait(50);
    assert!(menu(), "closed by itself");
    window.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: slint::platform::Key::Escape.into() });
    wait(50);
    assert!(!menu());
    // Only what is not in the tailnet yet can be registered there.
    for (address, registers) in [("", true), ("100.64.0.7", false)] {
        let row = MachineRow { tailscale: address.into(), ..machines.get_rows().row_data(0).unwrap() };
        machines.set_rows(slint::ModelRc::new(slint::VecModel::from(vec![row])));
        press(&window, "More");
        wait(50);
        assert!(menu() && named("TS Auto-registration") == registers, "{address:?}");
        window.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: slint::platform::Key::Escape.into() });
        wait(50);
    }
    machines.invoke_set_filter(0);

    machines.invoke_add_link();
    assert_eq!(machines.get_form_name(), "", "nothing is left of the last form");
    assert!(offered());
    machines.set_link("https://example.com".into());
    press(&window, "Save");
    assert!(!shell.get_dialog_error().is_empty());
    machines.set_link("usbridge://connect?internal_host=10.0.0.8&tailscale_host=100.64.0.8&token=t".into());
    assert!(!offered(), "the link says where it is in the tailnet");
    machines.set_form_name("Linked".into());
    machines.set_link("usbridge://connect?host=10.0.0.8&token=t".into());
    press(&window, "Save");
    assert_eq!(machines.get_rows().row_data(1).unwrap().name, "Linked");

    machines.invoke_set_filter(2);
    assert_eq!(machines.get_rows().row_count(), 0, "none is a KVM");
    machines.invoke_set_filter(0);
    machines.invoke_set_online_only(true);
    assert_eq!(machines.get_rows().row_count(), 0, "none answers");
    machines.invoke_set_online_only(false);

    machines.invoke_ask_delete(1);
    press(&window, "Delete");

    machines.invoke_ask_delete(0);
    press(&window, "Delete");
    assert_eq!(machines.get_rows().row_count(), 0);

    press(&window, "Logs");
    press(&window, "Activity");
    let actions: Vec<String> = window.global::<Activity>().get_rows().iter().map(|r| r.action.into()).collect();
    assert_eq!(actions, ["Deleted connection", "Deleted connection", "Added connection from a link", "Edited connection", "Added connection"]);
    let saved = std::fs::read_to_string(data.path().join("activity.json")).unwrap();
    assert!(!saved.contains("secret-token"));
}

#[test]
fn an_app_from_a_store_names_no_price() {
    i_slint_backend_testing::init_no_event_loop();
    usbridge_core::init_tls();
    let data = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let window = AppWindow::new().unwrap();
    window.window().set_size(LogicalSize::new(1280.0, 1600.0));
    let _app = App::new(Storage::open(data.path()).unwrap(), LogBuffer::default(), runtime.handle().clone(), &window);
    let (shell, user) = (window.global::<Shell>(), window.global::<User>());
    user.set_email("me@example.com".into());
    let shown = |page: Page, label: &str| {
        shell.set_page(page);
        ElementHandle::find_by_accessible_label(&window, label).next().is_some()
    };
    for sells in [true, false] {
        shell.set_sells(sells);
        for (page, label) in [(Page::SoftwareAgent, "Get Pro"), (Page::SoftwareAgent, "Pro"), (Page::SoftwareAgent, "Learn more"), (Page::UserManager, "License Manager")] {
            assert_eq!(shown(page, label), sells, "{label}");
        }
        assert!(shown(Page::SoftwareAgent, "USBridge Streamer"));
        assert!(shown(Page::UserManager, "Delete account"));
    }
}

/// A note is as wide as its text, or as high, and can be read to its end.
#[test]
fn a_note_has_room_for_its_text() {
    i_slint_backend_testing::init_no_event_loop();
    let window = AppWindow::new().unwrap();
    window.show().unwrap();
    let shell = window.global::<Shell>();
    let wait = || (0..10).for_each(|_| i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(100)));
    for width in [360.0, 1280.0] {
        window.window().set_size(LogicalSize::new(width, 800.0));
        for text in ["Link copied", "Sign in and set a sync passphrase in User Manager first.", "Link copied"] {
            shell.set_notice("".into());
            wait();
            shell.set_notice(text.into());
            wait();
            let note = ElementHandle::find_by_accessible_label(&window, text).next().expect("the note is there").size();
            // The long one takes one line on a desktop, and two on a phone.
            let long = text.len() > 20;
            assert_eq!(note.width > 250.0, long && width > 400.0, "{text} at {width}: {note:?}");
            assert_eq!(note.height > 29.0, long && width < 400.0, "{text} at {width}: {note:?}");
        }
    }
}

/// A finger need not hit the switch: what stands beside it does the same.
#[test]
fn a_tap_on_the_text_switches() {
    i_slint_backend_testing::init_no_event_loop();
    let window = AppWindow::new().unwrap();
    window.show().unwrap();
    window.window().set_size(LogicalSize::new(390.0, 1600.0));
    let wait = || (0..5).for_each(|_| i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(100)));
    let tap = |text: &str| {
        wait();
        let label = ElementHandle::find_by_accessible_label(&window, text).find(|e| e.accessible_role() == Some(AccessibleRole::Text));
        label.unwrap_or_else(|| panic!("no text {text:?}")).mock_single_click(slint::platform::PointerEventButton::Left);
        wait();
    };
    let (shell, preferences, machines, user, session) =
        (window.global::<Shell>(), window.global::<Preferences>(), window.global::<Machines>(), window.global::<User>(), window.global::<Session>());

    let swapped = std::rc::Rc::new(std::cell::Cell::new(0));
    let heard = swapped.clone();
    preferences.on_set_swap_win_alt(move |on| heard.set(heard.get() + if on { 1 } else { 100 }));
    shell.set_page(Page::General);
    tap("Swap Win and Alt");
    assert_eq!(swapped.get(), 1, "once, and on");

    user.set_sync_ready(true);
    shell.set_dialog(Dialog::Machine);
    tap("Sync to my account");
    assert!(machines.get_form_sync());
    tap("Adds the machine to your tailnet after you connect.");
    assert!(machines.get_form_register());

    // Tools that are on can be dragged by their names too, where nothing scrolls.
    window.window().set_size(LogicalSize::new(1280.0, 800.0));
    let switched = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let heard = switched.clone();
    session.on_switch_tool(move |tool, on| heard.borrow_mut().push((tool, on)));
    let tools = [(InputTool::Mouse, true), (InputTool::Scripts, true), (InputTool::Mcp, false)];
    session.set_input_tools(slint::ModelRc::new(slint::VecModel::from(tools.map(|(tool, on)| ToolChoice { tool, on }).to_vec())));
    session.set_input_tools_on(2);
    shell.set_dialog(Dialog::Appearance);
    tap("Scripts");
    tap("MCP Proxy");
    assert_eq!(*switched.borrow(), [(InputTool::Scripts, false), (InputTool::Mcp, true)]);
    let moved = std::rc::Rc::new(std::cell::Cell::new(None));
    let heard = moved.clone();
    session.on_move_tool(move |from, to| heard.set(Some((from, to))));
    let mouse = ElementHandle::find_by_accessible_label(&window, "Mouse Mode").find(|e| e.accessible_role() == Some(AccessibleRole::Text)).unwrap();
    let to = mouse.absolute_position();
    mouse.mock_drag(slint::LogicalPosition::new(to.x + 10.0, to.y + 42.0), slint::platform::PointerEventButton::Left);
    wait();
    assert_eq!((moved.get(), switched.borrow().len()), (Some((0, 1)), 2), "dragging does not switch");
}

/// An entry of the log opens only if there is something in it.
#[test]
fn only_entries_with_details_open() {
    i_slint_backend_testing::init_no_event_loop();
    let window = AppWindow::new().unwrap();
    window.show().unwrap();
    let (shell, activity) = (window.global::<Shell>(), window.global::<Activity>());
    let entry = |action: &str, details: Vec<Detail>| ActivityRow { action: action.into(), details: slint::ModelRc::new(slint::VecModel::from(details)), ..Default::default() };
    activity.set_rows(slint::ModelRc::new(slint::VecModel::from(vec![entry("Empty", vec![]), entry("Full", vec![Detail { name: "Name".into(), value: "a value".into() }])])));
    let weak = window.as_weak();
    activity.on_expand(move |index| weak.unwrap().global::<Activity>().set_expanded(index));
    for width in [390.0, 1280.0] {
        window.window().set_size(LogicalSize::new(width, 800.0));
        shell.set_page(Page::Activity);
        activity.set_expanded(-1);
        let text = |text: &str| {
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(100));
            ElementHandle::find_by_accessible_label(&window, text).next()
        };
        let tap = |label: &str| text(label).unwrap().mock_single_click(slint::platform::PointerEventButton::Left);
        tap("Empty");
        assert_eq!(activity.get_expanded(), -1, "nothing to open at {width}");
        tap("Full");
        assert!(activity.get_expanded() == 1 && text("a value").is_some(), "at {width}");
    }
}

/// On a phone the button is below the passphrase, and both are as wide as the card.
#[test]
fn the_passphrase_has_a_line_of_its_own_on_a_phone() {
    i_slint_backend_testing::init_no_event_loop();
    let window = AppWindow::new().unwrap();
    window.show().unwrap();
    window.global::<User>().set_email("me@example.com".into());
    window.global::<Shell>().set_page(Page::UserManager);
    for (width, below) in [(390.0, true), (1280.0, false)] {
        window.window().set_size(LogicalSize::new(width, 1200.0));
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(100));
        let place = |kind: &str| {
            let element = ElementHandle::find_by_element_type_name(&window, kind).next().unwrap_or_else(|| panic!("no {kind}"));
            (element.absolute_position(), element.size())
        };
        let ((field, field_size), (button, button_size)) = (place("PassphraseField"), place("SavePassphrase"));
        assert_eq!(button.y >= field.y + field_size.height, below, "at {width}");
        assert_eq!(field_size.width == button_size.width && field_size.width > 250.0, below, "at {width}: {field_size:?} {button_size:?}");
    }
}

/// What is chosen for the bar of a phone is in it, and a long list of sizes is folded.
#[test]
fn a_phone_has_the_tools_and_sizes_that_were_asked_for() {
    i_slint_backend_testing::init_no_event_loop();
    usbridge_core::init_tls();
    let data = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let window = AppWindow::new().unwrap();
    window.show().unwrap();
    window.window().set_size(LogicalSize::new(390.0, 800.0));
    let _app = App::new(Storage::open(data.path()).unwrap(), LogBuffer::default(), runtime.handle().clone(), &window);
    let (shell, session) = (window.global::<Shell>(), window.global::<Session>());
    session.set_phase(SessionPhase::Live);
    let has = |label: &str| {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(100));
        ElementHandle::find_by_accessible_label(&window, label).any(|e| e.accessible_role() != Some(AccessibleRole::Text))
    };
    for (preset, mouse, screenshot, more) in [("Minimal", false, false, false), ("Universal", true, true, true), ("Show All", true, true, true)] {
        shell.set_dialog(Dialog::Appearance);
        press(&window, preset);
        assert!(has("Mouse Mode") && has("Done"), "every tool is listed");
        let right = |label: &str| {
            let it = ElementHandle::find_by_accessible_label(&window, label).filter(|e| e.accessible_role() != Some(AccessibleRole::Text)).last().unwrap();
            it.absolute_position().x + it.size().width
        };
        assert!(right("Mouse Mode") > 340.0, "{preset}: as wide as the window lets it");
        shell.set_dialog(Dialog::None);
        assert!(right("Fullscreen") > if more { 320.0 } else { 360.0 }, "{preset}: at the end of the bar");
        assert_eq!((has("Mouse mode"), has("Take screenshot"), has("All tools")), (mouse, screenshot, more), "{preset}");
        assert!(has("Fullscreen"));
    }
    shell.set_dialog(Dialog::Appearance);
    press(&window, "Mouse Mode");
    shell.set_dialog(Dialog::None);
    assert!(!has("Mouse mode"));

    // Held sideways the last buttons are at the end too, and a menu is not as wide as the phone.
    window.window().set_size(LogicalSize::new(844.0, 390.0));
    for preset in ["Minimal", "Universal"] {
        shell.set_dialog(Dialog::Appearance);
        press(&window, preset);
        shell.set_dialog(Dialog::None);
        assert!(has("Fullscreen"));
        let last = ElementHandle::find_by_accessible_label(&window, "Fullscreen").last().unwrap();
        assert!(last.absolute_position().x > 740.0, "{preset}: {:?}", last.absolute_position());
    }
    press(&window, "Mouse mode");
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(100));
    let widest = ElementHandle::find_by_element_type_name(&window, "MenuItem").map(|e| e.size().width).fold(0.0, f32::max);
    assert!((200.0..=360.0).contains(&widest), "{widest}");
    session.set_menu(SessionMenu::None);
    window.window().set_size(LogicalSize::new(390.0, 800.0));

    let sizes: Vec<slint::SharedString> = (1..=9).map(|n| format!("{n}00×{n}0").into()).collect();
    session.set_sizes(slint::ModelRc::new(slint::VecModel::from(sizes)));
    session.set_size(0);
    shell.set_dialog(Dialog::VideoSettings);
    assert!(has("600×60") && !has("700×70"));
    press(&window, "More resolutions");
    assert!(has("900×90"));
    press(&window, "Fewer resolutions");
    assert!(!has("700×70"));
    // The chosen one is never hidden.
    shell.set_dialog(Dialog::None);
    session.set_size(8);
    assert!(!has("900×90"));
    shell.set_dialog(Dialog::VideoSettings);
    assert!(has("900×90"));

    // The switches of a phone are on the right, and its button is below them.
    shell.set_dialog(Dialog::Mcp);
    assert!(has("Start"));
    let place = |label: &str| {
        let it = ElementHandle::find_by_accessible_label(&window, label).find(|e| e.accessible_role() != Some(AccessibleRole::Text)).unwrap();
        (it.absolute_position(), it.size())
    };
    let ((switch, _), (start, size)) = (place("AI Vision overlay"), place("Start"));
    assert!(switch.x > 195.0 && start.y > switch.y && size.width > 250.0, "{switch:?} {start:?} {size:?}");
}
