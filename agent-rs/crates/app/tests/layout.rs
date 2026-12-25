//! Nothing sticks out sideways, of the window or of a dialog's card.

mod sample;

use std::sync::Arc;

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::{ComponentHandle, LogicalSize};
use usbridge_agent::{app::App, show, snapshot::Snapshot, ui::*, words};
use usbridge_agent_admin::{Admin, fake::Fake};
use usbridge_agent_host::autostart::Pretend;

const WIDTHS: [f32; 6] = [360.0, 390.0, 600.0, 999.0, 1080.0, 1920.0];
const ROUNDING: f32 = 0.6;

fn span(element: &ElementHandle) -> (f32, f32) {
    let left = element.absolute_position().x;
    (left, left + element.size().width)
}

fn check(window: &AgentWindow, name: &str, width: f32, found: &mut Vec<String>) {
    // The line between them goes from edge to edge; both keep their padding free.
    let parts = ["Modal::body", "Modal::buttons"].map(|id| ElementHandle::find_by_element_id(window, id).last());
    let in_card = parts.into_iter().flatten().flat_map(|part| {
        let (left, right) = span(&part);
        part.query_descendants().find_all().into_iter().map(move |e| (e, (left + 24.0, right - 24.0)))
    });
    let all = ElementQuery::from_root(window).match_descendants().find_all().into_iter().map(|e| (e, (0.0, width)));
    for (element, (from, to)) in all.chain(in_card) {
        let (left, right) = span(&element);
        if element.accessible_role().is_some() && right > left && (left < from - ROUNDING || right > to + ROUNDING) {
            let what = element.accessible_label().or(element.id()).unwrap_or_default();
            found.push(format!("{name} at {width}: {} {what:?} takes {left}..{right} of {from}..{to}", element.type_name().unwrap_or_default()));
        }
    }
}

#[test]
fn nothing_sticks_out() {
    i_slint_backend_testing::init_no_event_loop();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _inside = runtime.enter();
    let engine = Fake::start("layout");
    sample::fill(&engine);
    sample::waiting(&engine);
    let window = AgentWindow::new().unwrap();
    let admin = Admin::new(engine.path().to_owned());
    let app = App::new(admin.clone(), Arc::new(Pretend::default()), runtime.handle().clone(), &window);
    let snapshot = runtime.block_on(Snapshot::read(&admin, None)).unwrap();
    app.show(&window, snapshot.clone());
    window.show().unwrap();
    let (shell, mut found) = (window.global::<Shell>(), Vec::new());
    let languages = 0..words::LANGUAGES.len();
    for (language, width) in languages.flat_map(|l| WIDTHS.map(|w| (l, w))) {
        words::choose(language).unwrap();
        show::snapshot(&window, None, &snapshot);
        window.window().set_size(LogicalSize::new(width, 800.0));
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
        let mut check = |name: &str| check(&window, &format!("{name} in {}", words::LANGUAGES[language].1), width, &mut found);
        for (page, name) in sample::PAGES {
            shell.set_page(page);
            check(name);
        }
        for (dialog, name) in sample::DIALOGS {
            shell.set_dialog(dialog);
            check(name);
        }
        window.global::<Access>().invoke_add();
        check("dialog-share");
        window.global::<Apps>().invoke_edit("2".into());
        check("dialog-app");
        shell.set_dialog(Dialog::None);
        let mut other = snapshot.clone();
        other.guests = snapshot.waiting.clone();
        assert!(show::locked(&window, &other, false));
        check("locked");
        show::locked(&window, &other, true);
        shell.set_connected(false);
        check("disconnected");
        shell.set_connected(true);
    }
    found.sort();
    found.dedup();
    assert!(found.is_empty(), "{}", found.join("\n"));
}
