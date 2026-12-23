//! Uses the window like a person would, with an engine that remembers.

#[path = "../../../../client-rs/crates/app/tests/common/mod.rs"]
mod common;
mod sample;

use std::{sync::Arc, time::{Duration, Instant}};

use serde_json::json;
use slint::{ComponentHandle, Model};
use usbridge_agent::{app::App, ui::*};
use usbridge_agent_admin::{Admin, fake::Fake};
use usbridge_agent_host::autostart::Pretend;

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "{what} did not happen");
        common::pump();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_day_at_the_agent() {
    let surface = common::install();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _inside = runtime.enter();
    let engine = Fake::start("clicks");
    sample::fill(&engine);
    sample::waiting(&engine);
    let window = AgentWindow::new().unwrap();
    let app = App::new(Admin::new(engine.path().to_owned()), Arc::new(Pretend::default()), runtime.handle().clone(), &window);
    window.show().unwrap();
    common::draw(&surface, 1080, 720);
    app.start();
    let (shell, access, overview) = (window.global::<Shell>(), window.global::<Access>(), window.global::<Overview>());
    until("connecting", || shell.get_connected());
    assert_eq!((shell.get_machine().as_str(), overview.get_lan().as_str()), ("studio-pc", "192.168.1.40:18080"));
    assert!(overview.get_pairable());

    // Somebody waits at the door.
    overview.invoke_decide("b2".into(), true);
    until("the answer", || engine.get("/token/guest-decide").is_some());
    assert_eq!(engine.get("/token/guest-decide").unwrap()["allow"], true);

    let settings = window.global::<Preferences>();
    assert!(!settings.get_autostart());
    settings.invoke_set_autostart(true);
    until("starting with the computer", || settings.get_autostart() && !settings.get_autostart_busy());

    // A token with one more right than the ready-made set.
    let before = access.get_shares().row_count();
    access.invoke_add();
    assert!(shell.get_dialog() == Dialog::Share, "nobody is connected, so no PIN is asked for");
    access.set_name("Night shift".into());
    access.invoke_pick_preset(0);
    access.invoke_set_right(2, true);
    assert_eq!(access.get_preset(), 4, "a choice of one's own");
    access.invoke_save();
    until("the token", || shell.get_dialog() == Dialog::Token);
    assert!(access.get_new_token().starts_with("usbloc1."));
    until("the list", || access.get_shares().row_count() == before + 1);
    shell.set_dialog(Dialog::None);

    // Security always asks for the PIN, and a wrong one does not pass.
    access.invoke_set_always_ask(true);
    assert!(shell.get_dialog() == Dialog::Pin);
    shell.set_pin("9999".into());
    shell.invoke_pin_entered();
    until("a refusal", || shell.get_dialog_error() != "");
    assert!(engine.get("/token/security/options").is_none());
    shell.set_pin("1234".into());
    shell.invoke_pin_entered();
    until("the change", || engine.get("/token/security/options").is_some());

    // Editing an app keeps the others.
    window.global::<Apps>().invoke_edit("1".into());
    window.global::<Apps>().set_name("Big Picture".into());
    window.global::<Apps>().invoke_save();
    until("saving", || shell.get_dialog() == Dialog::None && !shell.get_dialog_busy());
    let apps = engine.get("/token/apps").unwrap();
    assert!(apps.to_string().contains("Big Picture") && apps.to_string().contains("Resolve"));

    // What is new, in the language of the user.
    settings.invoke_set_language(2);
    settings.invoke_open_news();
    until("the news", || shell.get_dialog() == Dialog::News);
    assert_eq!((settings.get_news_versions().row_count(), settings.get_news().row_data(0).unwrap().title.as_str()), (2, "Нове вікно"));
    settings.set_news_of(1);
    settings.invoke_show_news();
    assert_eq!(settings.get_news().row_data(0).unwrap().title, "Your own Headscale");
    settings.invoke_set_language(0);

    settings.invoke_set_scale(9);
    assert_eq!((settings.get_scale(), settings.get_scales().row_data(3).unwrap().as_str()), (3, "175%"));

    // Nobody has to take a new streamer.
    window.global::<Streaming>().invoke_skip_update();
    until("skipping it", || engine.get("/token/snooze-streamer-update").is_some_and(|v| v["value"] == "v1.9.1"));

    // A bad port is refused before the engine hears of it.
    window.global::<Network>().invoke_edit_address();
    window.global::<Network>().set_port("99999".into());
    window.global::<Network>().invoke_save();
    until("the reason", || shell.get_dialog_error() != "");
    assert!(shell.get_dialog() == Dialog::Address);

    // A guest locks the window and closes what is open.
    sample::guest(&engine);
    until("locking", || shell.get_locked());
    assert!(shell.get_dialog() == Dialog::None);
    shell.set_pin("0000".into());
    shell.invoke_unlock();
    until("a refusal", || shell.get_dialog_error() != "");
    assert!(shell.get_locked());
    shell.set_pin("1234".into());
    shell.invoke_unlock();
    until("unlocking", || !shell.get_locked());
    // The next guest finds it locked again.
    engine.set("/token/access/active", json!([]));
    until("leaving", || overview.get_guests().row_count() == 0);
    sample::guest(&engine);
    until("locking again", || shell.get_locked());

    drop(engine);
    until("noticing that the engine is gone", || !shell.get_connected());
}
