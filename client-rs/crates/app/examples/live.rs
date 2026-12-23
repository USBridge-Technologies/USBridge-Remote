//! Connects to the first saved machine in a real window, watches the stream,
//! changes its frame rate, and leaves. For a data folder made for it:
//! `USBRIDGE_DATA_DIR` has to be set.

use std::{cell::Cell, rc::Rc, time::{Duration, Instant}};

use slint::{ComponentHandle, Timer, TimerMode};
use usbridge_client::{app::App, ui::*};
use usbridge_core::{logs, storage::Storage};

const LIMIT: Duration = Duration::from_secs(50);
const WATCH: Duration = Duration::from_secs(5);
const LAST_STEP: u32 = 6;

fn main() {
    assert!(std::env::var_os("USBRIDGE_DATA_DIR").is_some(), "this must not run on the user's own data");
    usbridge_core::init_tls();
    let storage = Storage::open(Storage::default_root()).unwrap();
    let log = logs::install(&storage.path("client.log"));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let window = AppWindow::new().unwrap();
    let _app = App::new(storage, log, runtime.handle().clone(), &window);

    let (start, step, since) = (Instant::now(), Rc::new(Cell::new(0)), Cell::new(Instant::now()));
    let (weak, reached, last) = (window.as_weak(), step.clone(), Cell::new(None));
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(50), move || {
        let window = weak.unwrap();
        let session = window.global::<Session>();
        let (phase, status) = (session.get_phase(), session.get_status());
        if last.replace(Some(phase)) != Some(phase) {
            println!("{:>6} ms  {phase:?} {status}", start.elapsed().as_millis());
        }
        let next = || {
            step.set(step.get() + 1);
            since.set(Instant::now());
        };
        match (step.get(), phase) {
            (0, _) => {
                window.global::<Machines>().invoke_connect(0);
                next();
            }
            (1, SessionPhase::Ready) => {
                session.invoke_start(false);
                next();
            }
            (2 | 4, SessionPhase::Live) if since.get().elapsed() > WATCH && session.get_stats() != "" => {
                println!("{:>6} ms  {}", start.elapsed().as_millis(), session.get_stats());
                next();
            }
            (2 | 4, SessionPhase::Connecting) => since.set(Instant::now()),
            (3, _) => {
                session.invoke_set_rate(session.get_rate() + 1);
                session.invoke_apply();
                next();
            }
            (5, _) => {
                session.invoke_disconnect();
                next();
            }
            (LAST_STEP, _) if since.get().elapsed() > Duration::from_secs(3) => slint::quit_event_loop().unwrap(),
            (_, SessionPhase::Failed) => slint::quit_event_loop().unwrap(),
            _ if start.elapsed() > LIMIT => slint::quit_event_loop().unwrap(),
            _ => {}
        }
    });
    window.run().unwrap();
    assert_eq!(reached.get(), LAST_STEP, "did not get through");
    println!("done");
}
