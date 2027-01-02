//! One controller per page: `refresh` fills the page's global, `bind`
//! answers its callbacks.

mod account;
mod activity;
pub mod benchmark;
mod fleet;
pub mod game;
pub mod host;
#[cfg(target_arch = "wasm32")]
mod join;
pub mod kvm;
mod log;
mod machines;
#[cfg(not(target_arch = "wasm32"))]
mod mcp;
#[cfg(target_arch = "wasm32")]
#[path = "mcp_web.rs"]
pub(crate) mod mcp;
mod pairing;
mod preferences;
pub mod scripts;
mod session;
pub mod sharing;
pub mod snapshots;
mod touch_layer;

use std::{sync::Arc, time::Duration};

use slint::{ComponentHandle, platform::{Key, WindowEvent}};
use usbridge_core::game::Phase;

use crate::{app::App, platform, ui::{AppWindow, Charts, Dialog, Shell, TouchPhase, Viewport}};

const SYNC_INTERVAL: Duration = Duration::from_secs(30);
const LOG_INTERVAL: Duration = Duration::from_millis(500);

fn phase_of(phase: TouchPhase) -> Phase {
    match phase {
        TouchPhase::Down => Phase::Down,
        TouchPhase::Moved => Phase::Moved,
        TouchPhase::Up => Phase::Up,
        TouchPhase::Lost => Phase::Lost,
    }
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    let shell = window.global::<Shell>();
    shell.set_version(env!("USBRIDGE_VERSION").into());
    shell.set_sells(platform::SELLS);
    shell.set_in_browser(platform::IN_BROWSER);
    shell.set_assistants(!platform::HANDHELD);
    shell.on_open_url({
        let app = app.clone();
        move |url| open_url(&app, &url)
    });
    shell.on_dismiss_notice({
        let window = window.as_weak();
        move || {
            if let Some(window) = window.upgrade() {
                window.global::<Shell>().set_notice(Default::default());
            }
        }
    });
    window.global::<Viewport>().on_close_menu({
        let window = window.as_weak();
        move || {
            let window = window.clone();
            // Not while the menu itself is still handling the key.
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let Some(window) = window.upgrade() {
                    window.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Escape.into() });
                }
            });
        }
    });
    let charts = window.global::<Charts>();
    charts.on_line(|values, width, height| fleet::path(values, width, height, false));
    charts.on_area(|values, width, height| fleet::path(values, width, height, true));
    machines::bind(app, window);
    sharing::bind(app, window);
    pairing::bind(app, window);
    fleet::bind(app, window);
    activity::bind(app, window);
    game::bind(app, window);
    log::bind(app, window);
    preferences::bind(app, window);
    account::bind(app, window);
    session::bind(app, window);
    #[cfg(target_arch = "wasm32")]
    join::bind(app, window);
    host::bind(app, window);
    benchmark::bind(app, window);
    mcp::bind(app, window);
    scripts::bind(app, window);
    kvm::bind(app, window);
    snapshots::bind(app, window);
    refresh(app, window);
}

/// Everything but the application log, which refreshes itself.
pub fn refresh(app: &Arc<App>, window: &AppWindow) {
    machines::refresh(app, window);
    fleet::refresh(app, window);
    activity::refresh(app, window);
    preferences::refresh(app, window);
    account::refresh(app, window);
}

pub fn open_link(app: &Arc<App>, window: &AppWindow, link: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Ok(usbridge_core::deeplink::DeepLink::Join { share_id }) = usbridge_core::deeplink::parse(link) {
        return join::open(app, window, share_id);
    }
    machines::open_link(app, window, link);
}

pub fn start(app: &Arc<App>) {
    crate::session::usb::repair(app);
    machines::resume_tailscale(app);
    let fleet = app.clone();
    app.runtime.spawn(async move {
        let list = || fleet.sync.book.rows();
        let changed = || {
            fleet.on_ui(|app, window| {
                machines::refresh(app, window);
                fleet::refresh(app, window);
            });
        };
        fleet.fleet.watch(&*fleet.tailnet, list, changed).await;
    });
    let sync = app.clone();
    app.runtime.spawn(async move {
        loop {
            account::sync(&sync).await;
            usbridge_rt::sleep(SYNC_INTERVAL).await;
        }
    });
    let log = app.clone();
    app.runtime.spawn(async move {
        let mut seen = u64::MAX;
        loop {
            let revision = log.log.revision();
            if revision != seen {
                seen = revision;
                log.on_ui(log::refresh);
            }
            usbridge_rt::sleep(LOG_INTERVAL).await;
        }
    });
}

fn open_url(app: &Arc<App>, url: &str) {
    opened(app, url, platform::open_url(url));
}

/// Opens a page to sign in on. Whoever hears that it is done calls
/// `platform::come_back`.
fn open_sign_in(app: &Arc<App>, url: &str) {
    opened(app, url, platform::open_sign_in(url));
}

fn opened(app: &Arc<App>, url: &str, result: Result<(), String>) {
    if let Err(error) = result {
        tracing::warn!(target: "app", error, "could not open the browser");
        app.notify(format!("Could not open {url}"));
    }
}

fn close_dialog(window: &AppWindow) {
    let shell = window.global::<Shell>();
    shell.set_dialog(Dialog::None);
    shell.set_dialog_error(Default::default());
}

fn open_dialog(window: &AppWindow, dialog: Dialog) {
    let shell = window.global::<Shell>();
    shell.set_dialog_error(Default::default());
    shell.set_dialog_busy(false);
    shell.set_dialog(dialog);
}

fn is_open(window: &AppWindow, dialog: Dialog) -> bool {
    window.global::<Shell>().get_dialog() == dialog
}

/// Closes this one, not another that has taken its place.
fn shut(window: &AppWindow, dialog: Dialog) {
    if is_open(window, dialog) {
        window.global::<Shell>().set_dialog(Dialog::None);
    }
}

fn copy(app: &Arc<App>, text: String, done: &'static str) {
    match platform::copy_text(text) {
        Ok(()) => app.notify(done),
        Err(error) => app.notify(format!("Could not copy: {error}")),
    }
}

/// Writes to the downloads folder, never over an older file.
fn export(app: &Arc<App>, name: &str, extension: &str, content: impl AsRef<[u8]>) {
    let name = format!("{name}-{}.{extension}", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    match platform::save_download(&name, content.as_ref()) {
        Ok(place) => app.notify(format!("Saved to {place}")),
        Err(error) => app.notify(format!("Could not save: {error}")),
    }
}

/// Registers a callback that gets the app and the window.
macro_rules! on {
    ($app:expr, $window:expr, $global:ty, $setter:ident, |$a:ident, $w:ident $(, $arg:ident)*| $body:expr) => {{
        let app = $app.clone();
        let weak = $window.as_weak();
        $window.global::<$global>().$setter(move |$($arg),*| {
            if let Some(window) = weak.upgrade() {
                let ($a, $w) = (&app, &window);
                $body
            }
        });
    }};
}
use on;
