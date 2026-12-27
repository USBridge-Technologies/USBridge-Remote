//! Game Mode on a small window: a layout is chosen, changed, saved and used.

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use slint::{ComponentHandle, LogicalPosition, LogicalSize, Model, platform::{PointerEventButton, WindowEvent}};
use usbridge_client::{app::App, ui::*};
use usbridge_core::{game::{FILE, Library, Phase}, logs::LogBuffer, storage::Storage};

fn control(window: &AppWindow, label: &str) -> ElementHandle {
    let found = ElementHandle::find_by_accessible_label(window, label).filter(|e| e.accessible_role() != Some(AccessibleRole::Text)).last();
    found.unwrap_or_else(|| panic!("no control named {label:?}"))
}

fn middle(element: &ElementHandle) -> LogicalPosition {
    let (at, size) = (element.absolute_position(), element.size());
    LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0)
}

#[test]
fn a_layout_is_chosen_changed_and_used() {
    i_slint_backend_testing::init_no_event_loop();
    usbridge_core::init_tls();
    let data = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let window = AppWindow::new().unwrap();
    // A phone held sideways.
    window.window().set_size(LogicalSize::new(844.0, 480.0));
    let app = App::new(Storage::open(data.path()).unwrap(), LogBuffer::default(), runtime.handle().clone(), &window);
    window.show().unwrap();
    let saved = || Storage::open(data.path()).unwrap().load::<Library>(FILE);
    let settle = || i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
    let press = |label: &str| {
        control(&window, label).invoke_accessible_default_action();
        settle();
    };
    let pointer = |event: WindowEvent| {
        window.window().dispatch_event(event);
        settle();
    };
    let button = PointerEventButton::Left;
    let (session, game) = (window.global::<Session>(), window.global::<Game>());
    session.set_phase(SessionPhase::Live);
    settle();

    press("All tools");
    assert!(ElementHandle::find_by_accessible_label(&window, "Hotkeys").next().is_none(), "nothing for a phone");
    press("Game Mode");
    assert!(session.get_menu() == SessionMenu::Game && !game.get_on());
    // A game with variants opens, a variant is taken.
    press("Hollow Knight: Silksong");
    assert!(!game.get_on() && session.get_menu() == SessionMenu::Game);
    press("Gamepad");
    assert!(game.get_on() && session.get_menu() == SessionMenu::None);
    assert_eq!(saved().active.values().collect::<Vec<_>>(), ["preset-silksong-pad"]);

    // Held with the mouse, a button lights up.
    let lit = || game.get_controls().iter().filter(|c| c.lit).map(|c| c.text.to_string()).collect::<Vec<_>>();
    let position = middle(&control(&window, "Y"));
    pointer(WindowEvent::PointerPressed { position, button });
    assert_eq!(lit(), ["Y"]);
    pointer(WindowEvent::PointerReleased { position, button });
    assert!(lit().is_empty());

    // Several fingers, each on a button of its own; one above the picture is the toolkit's.
    let finger = |id, phase, at: LogicalPosition| usbridge_client::touched(&app, &window, id, phase, (at.x, at.y));
    let (y, x) = (middle(&control(&window, "Y")), middle(&control(&window, "X")));
    assert!(finger(1, Phase::Down, y) && finger(2, Phase::Down, x));
    assert_eq!(lit().len(), 2);
    assert!(!finger(3, Phase::Down, LogicalPosition::new(422.0, 10.0)) && !finger(3, Phase::Up, y));
    assert!(finger(1, Phase::Up, y));
    assert_eq!(lit(), ["X"]);
    assert!(finger(2, Phase::Up, x) && lit().is_empty());

    // The button over the picture, which needs an event loop to open its menu.
    session.set_menu(SessionMenu::GameQuick);
    settle();
    press("Hide controls");
    assert!(game.get_folded() && game.get_controls().row_count() == 1);
    session.set_menu(SessionMenu::GameQuick);
    settle();
    press("Show controls");
    let controls = game.get_controls().row_count();
    assert!(controls > 10);

    // The editor: one is moved, made larger and stands for something else.
    game.invoke_edit();
    settle();
    assert!(game.get_editing());
    let from = middle(&control(&window, "Y"));
    let to = LogicalPosition::new(from.x - 200.0, from.y - 40.0);
    pointer(WindowEvent::PointerPressed { position: from, button });
    pointer(WindowEvent::PointerMoved { position: LogicalPosition::new(from.x - 90.0, from.y) });
    pointer(WindowEvent::PointerMoved { position: to });
    pointer(WindowEvent::PointerReleased { position: to, button });
    let now = middle(&control(&window, "Y"));
    assert!((now.x - to.x).abs() < 1.5 && (now.y - to.y).abs() < 1.5, "{now:?} is not {to:?}");
    game.invoke_change(GameSetting::Mapping, 1);
    assert_eq!(game.get_board().row_data(game.get_selected() as usize).unwrap().text, "B");
    press("Control settings");
    press("Close");
    game.invoke_add(GameAdd::Button);
    settle();
    press("Space".to_uppercase().as_str());
    press("Save");
    assert!(!game.get_editing() && game.get_on() && game.get_own());
    assert_eq!(game.get_controls().row_count(), controls + 1);
    assert_eq!(saved().layouts.len(), 1, "a copy; the preset stays");

    // Undone, and left without saving.
    game.invoke_edit();
    game.invoke_select(0);
    settle();
    press("Remove");
    assert_eq!(game.get_board().row_count(), controls);
    press("Undo all changes");
    assert_eq!(game.get_board().row_count(), controls + 1);
    // Another layout: asked about changes, and only then.
    let own = game.get_layout();
    let other = own + 1;
    game.invoke_edit_other(other);
    assert!(!game.get_asks() && game.get_layout() == other);
    game.invoke_edit_other(own);
    game.invoke_select(0);
    settle();
    press("Remove");
    game.invoke_edit_other(other);
    assert!(game.get_asks() && game.get_layout() == own);
    press("Close");
    assert!(!game.get_asks() && game.get_board().row_count() == controls, "still being changed");
    game.invoke_edit_other(other);
    press("Discard");
    assert!(game.get_editing() && game.get_layout() == other && saved().layouts[0].controls.len() == controls + 1);
    game.invoke_edit_other(own);
    game.invoke_select(0);
    settle();
    press("Remove");
    game.invoke_edit_other(other);
    press("Save changes");
    assert!(game.get_layout() == other && saved().layouts.len() == 1 && saved().layouts[0].controls.len() == controls);
    press("Cancel");
    assert!(!game.get_editing() && saved().layouts.len() == 1);

    session.set_menu(SessionMenu::GameQuick);
    settle();
    press("Exit Game Mode");
    assert!(!game.get_on());

    // A tablet is as wide as a desktop.
    window.window().set_size(LogicalSize::new(1280.0, 800.0));
    settle();
    press("All tools");
    assert!(ElementHandle::find_by_accessible_label(&window, "Hotkeys").next().is_some());
    press("Game Mode");
    assert!(session.get_menu() == SessionMenu::Game);
}
