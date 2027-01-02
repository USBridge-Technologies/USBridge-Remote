//! The menu "More" of a session: everything in it is there and does something.

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use slint::{ComponentHandle, LogicalSize};
use usbridge_client::{app::App, ui::{self, *}};
use usbridge_core::{logs::LogBuffer, settings::{self, Cursors, KeyboardMode, Nudge, Settings, Toolbar}, storage::Storage};

fn control(window: &AppWindow, label: &str) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(window, label).filter(|e| e.accessible_role() != Some(AccessibleRole::Text)).last()
}

#[test]
fn every_entry_does_something() {
    i_slint_backend_testing::init_no_event_loop();
    usbridge_core::init_tls();
    let data = tempfile::tempdir().unwrap();
    let storage = Storage::open(data.path()).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    // Switched on by an earlier visit, so nothing is loaded for it here.
    storage.save(settings::FILE, &Settings { local_models: true, ..Settings::default() }).unwrap();
    let window = AppWindow::new().unwrap();
    window.window().set_size(LogicalSize::new(1280.0, 800.0));
    let _app = App::new(storage.clone(), LogBuffer::default(), runtime.handle().clone(), &window);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
    let (shell, session, host) = (window.global::<Shell>(), window.global::<Session>(), window.global::<Host>());
    session.set_phase(SessionPhase::Live);
    host.set_available(true);
    let press = |label: &str| control(&window, label).unwrap_or_else(|| panic!("no control named {label:?}")).invoke_accessible_default_action();
    let saved = || storage.load::<Settings>(settings::FILE);

    for (entry, dialog) in [
        ("MCP", Dialog::Mcp), ("Hotkeys", Dialog::Hotkeys), ("Appearance", Dialog::Appearance),
        // This machine is no KVM, which is said rather than hidden.
        ("Scripts", Dialog::KvmOnly), ("Snapshots", Dialog::KvmOnly), ("Hardware Settings", Dialog::KvmOnly), ("Power Reset", Dialog::KvmOnly),
    ] {
        press("More");
        press(entry);
        assert!(shell.get_dialog() == dialog && session.get_menu() == SessionMenu::None, "{entry}");
        shell.set_dialog(Dialog::None);
    }
    assert_eq!(host.get_missing(), "Power Reset");
    // The results come first; a benchmark is started from there.
    window.global::<Bench>().set_topic(BenchTopic::History);
    press("More");
    press("Benchmark");
    assert!(host.get_page() == HostPage::Benchmark && window.global::<Bench>().get_topic() == BenchTopic::Overview && shell.get_dialog() == Dialog::None);
    host.set_page(HostPage::Control);
    // It lights up each time, and not for good.
    let lit = || ElementHandle::find_by_element_id(&window, "IconButton::glow").any(|glow| glow.computed_opacity() > 0.0);
    let wait = |ms| i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
    for _ in 0..2 {
        assert!(!lit());
        press("Take screenshot");
        wait(100);
        assert!(lit());
        // In steps, as the timer comes before the fading.
        (0..15).for_each(|_| wait(100));
    }
    assert!(!lit());
    // Says at the bottom where it was saved, with the picture cut out there.
    let left_out = std::rc::Rc::new(std::cell::Cell::new(None));
    session.on_cover({
        let left_out = left_out.clone();
        move |which, open, x, y, width, height| if which == 3 { left_out.set(open.then_some([x, y, width, height])) }
    });
    shell.set_notice("Saved to C:\\Downloads\\usbridge-screenshot.png".into());
    (0..10).for_each(|_| wait(100));
    let [x, y, width, height] = left_out.get().expect("the picture covers the note");
    assert!(x > 0.0 && x + width < 1280.0 && y > 700.0 && y + height < 800.0, "{x} {y} {width} {height}");
    (0..80).for_each(|_| wait(100));
    assert!(shell.get_notice().is_empty() && left_out.get().is_none(), "it leaves by itself");
    let mcp = window.global::<Mcp>();
    shell.set_dialog(Dialog::Mcp);
    assert!(mcp.get_models() && !mcp.get_vision() && !mcp.get_running() && control(&window, "Start").is_some());
    assert!(control(&window, "AI Vision overlay").is_some());
    press("Local models");
    assert!(!saved().local_models && !mcp.get_models());
    shell.set_dialog(Dialog::None);
    host.set_kvm(true);
    press("More");
    press("Hardware Settings");
    assert!(host.get_page() == HostPage::Network);
    host.set_page(HostPage::Control);
    press("More");
    press("Snapshots");
    assert!(shell.get_dialog() == Dialog::Snapshots && host.get_page() == HostPage::Control);
    press("Close");
    assert!(shell.get_dialog() == Dialog::None);
    press("More");
    press("Scripts");
    assert!(shell.get_dialog() == Dialog::Scripts && host.get_page() == HostPage::Control, "a window, not a page");
    let scripts = window.global::<Scripts>();
    scripts.set_loading(false);
    scripts.invoke_create(0);
    assert!(scripts.get_view() == ScriptView::Edit && scripts.get_chosen().path == "/mnt/emmc/scripts/Custom_Script_1.star");
    // Nothing was typed, so nothing is lost.
    press("Back");
    assert!(scripts.get_view() == ScriptView::List);
    scripts.invoke_create(0);
    scripts.invoke_rename("Enter BIOS".into());
    assert!(scripts.get_code().starts_with("# name: Enter BIOS\n"));
    press("Back");
    assert!(scripts.get_leaving() && scripts.get_view() == ScriptView::Edit, "a name is a change");
    press("Discard");
    assert!(scripts.get_view() == ScriptView::List);
    scripts.invoke_create(1);
    scripts.set_code("main()".into());
    press("Close");
    assert!(scripts.get_leaving() && shell.get_dialog() == Dialog::Scripts);
    press("Keep editing");
    assert!(!scripts.get_leaving() && scripts.get_code() == "main()");
    press("Close");
    press("Discard");
    assert!(shell.get_dialog() == Dialog::None);

    press("More");
    press("Keep-alive");
    assert!(session.get_menu() == SessionMenu::More && session.get_submenu() == SessionMenu::KeepAlive);
    press("Keep awake: press Shift");
    let awake = saved().keep_alive;
    assert_eq!((awake.nudge, awake.idle_seconds), (Nudge::Shift, 30), "choosing how turns it on");
    press("After 5 min idle");
    assert_eq!((saved().keep_alive.idle_seconds, session.get_keep_alive()), (300, 4));
    press("After 5 min idle");
    assert_eq!(saved().keep_alive.idle_seconds, 0, "the same again turns it off");

    press("Stats Overlay Settings");
    assert!(session.get_submenu() == SessionMenu::Note && control(&window, "Keep awake: press Shift").is_none());
    session.invoke_size_note(22);
    session.invoke_shade_note(0);
    let stats = saved().stats;
    assert_eq!((stats.size, stats.background, session.get_note_size()), (150, 0, 22));
    // A new visit starts without the second menu.
    press("More");
    press("More");
    assert!(session.get_menu() == SessionMenu::More && session.get_submenu() == SessionMenu::None);
    session.set_menu(SessionMenu::None);

    press("All tools");
    assert!(session.get_menu() == SessionMenu::Tools);
    press("Layout");
    assert!(session.get_menu() == SessionMenu::Layout);
    press("Characters (Local Layout)");
    assert!(saved().keyboard_mode == KeyboardMode::Characters && session.get_keyboard_mode() == ui::KeyboardMode::Characters && session.get_menu() == SessionMenu::None);
    session.set_shares_clipboard(true);
    let sync = saved().clipboard_sync;
    press("Clipboard sync");
    press("Auto Sync (Both Ways)");
    assert_eq!((saved().clipboard_sync, session.get_clipboard_sync()), (!sync, !sync));
    session.set_menu(SessionMenu::None);
    press("Mouse mode");
    assert!(control(&window, "Absolute").is_some());
    assert!(control(&window, "Local Cursor").is_none(), "a KVM's picture always has the machine's");
    host.set_kvm(false);
    for (choice, chosen, seen) in [("Both Cursors", Cursors::Both, ui::Cursors::Both), ("Remote Cursor", Cursors::Remote, ui::Cursors::Remote), ("Local Cursor", Cursors::Local, ui::Cursors::Local)] {
        session.set_menu(SessionMenu::Mouse);
        press(choice);
        assert!(saved().cursors() == chosen && session.get_cursors() == seen && session.get_menu() == SessionMenu::None, "{choice}");
    }
    session.set_mouse_captured(true);
    session.set_menu(SessionMenu::Mouse);
    press("Both Cursors");
    assert_eq!(saved().cursors(), Cursors::Local, "a captured mouse has only the machine's");
    session.set_mouse_captured(false);
    host.set_kvm(true);
    session.set_menu(SessionMenu::None);
    press("Virtual keyboard");
    assert!(session.get_keyboard() && control(&window, "F12").is_some());
    session.set_held(HeldKeys { control: true, ..Default::default() });
    press("Q");
    press("Close");
    assert!(!session.get_keyboard());

    press("Mute");
    assert!(saved().audio_muted && control(&window, "Unmute").is_some());
    press("Display");
    assert!(session.get_menu() == SessionMenu::Display);
    session.set_menu(SessionMenu::None);

    press("Statistics over the picture");
    assert!(saved().stats.shown && session.get_note());

    // The bar has what was chosen, and changes at once.
    assert!(control(&window, "Resolution").is_some() && control(&window, "Keep-alive").is_none());
    shell.set_dialog(Dialog::Appearance);
    press("Show All");
    shell.set_dialog(Dialog::None);
    assert_eq!(saved().toolbar, Toolbar::EVERYTHING);
    press("Keep-alive");
    assert!(session.get_menu() == SessionMenu::KeepAlive);
    session.set_menu(SessionMenu::None);
    shell.set_dialog(Dialog::Appearance);
    press("Resolution");
    shell.set_dialog(Dialog::None);
    assert_eq!(saved().toolbar, Toolbar { size: false, ..Toolbar::EVERYTHING });
    assert!(control(&window, "Resolution").is_none() && session.get_tools_preset() == -1);
    shell.set_dialog(Dialog::Appearance);
    press("Reset to Universal");
    assert_eq!(saved().toolbar, Toolbar::UNIVERSAL);

    // The tools of the bar change places, by the keyboard and by dragging.
    use settings::InputTool as Tool;
    let order = || saved().toolbar.inputs().0;
    control(&window, "Place of Virtual Keyboard").unwrap().invoke_accessible_increment_action();
    assert_eq!(order()[..2], [Tool::Layout, Tool::Keyboard]);
    press("Hotkeys (Ctrl+Esc)");
    assert_eq!((order().len(), order()[13]), (14, Tool::Hotkeys));
    assert!(control(&window, "Place of Keep-alive").is_none(), "only what the bar has");
    let grip = control(&window, "Place of MCP Proxy").unwrap();
    let (at, size) = (grip.absolute_position(), grip.size());
    let position = |rows: f32| slint::LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0 - rows * 32.0);
    let button = slint::platform::PointerEventButton::Left;
    use slint::platform::WindowEvent;
    window.window().dispatch_event(WindowEvent::PointerPressed { position: position(0.0), button });
    window.window().dispatch_event(WindowEvent::PointerMoved { position: position(2.0) });
    window.window().dispatch_event(WindowEvent::PointerMoved { position: position(8.1) });
    window.window().dispatch_event(WindowEvent::PointerReleased { position: position(8.1), button });
    assert_eq!(order()[..3], [Tool::Layout, Tool::Mcp, Tool::Keyboard]);
    assert_eq!(session.get_tools_preset(), -1);
    press("Mouse Mode");
    assert!(!order().contains(&Tool::Mouse));
    shell.set_dialog(Dialog::None);

    // About the picture, so it leads back to it.
    window.global::<Host>().set_page(HostPage::Overview);
    press("Virtual keyboard");
    assert!(session.get_keyboard() && window.global::<Host>().get_page() == HostPage::Control);
}
