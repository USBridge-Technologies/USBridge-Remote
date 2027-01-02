#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use slint::ComponentHandle;
#[cfg(not(target_arch = "wasm32"))]
use usbridge_client::platform;
use usbridge_client::{app::App, ui::AppWindow};
use usbridge_core::{logs, storage::Storage};

/// The page has loaded. It goes on after this returns, until it is closed.
#[cfg(target_arch = "wasm32")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    console_error_panic_hook::set_once();
    let storage = Storage::open("client")?;
    let log = logs::install(&storage.path("client.log"));
    let window = AppWindow::new()?;
    let app = App::new(storage, log, usbridge_rt::Handle, &window);
    app.start();
    // usbridge://… or an invitation after the #, which the browser sends to no
    // server.
    let link = web_sys::window().and_then(|w| w.location().hash().ok()).unwrap_or_default();
    let invited = link.starts_with("#/join/").then_some(link.as_str());
    if let Some(link) = invited.or_else(|| link.strip_prefix('#').filter(|l| l.starts_with("usbridge://"))) {
        app.open_link(&window, link);
        // It has the key in it, which is not for the address bar or the history.
        if let Some(window) = web_sys::window() {
            let page = window.location().pathname().unwrap_or_default();
            let _ = window.history().and_then(|h| h.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&page)));
        }
    }
    window.show()?;
    slint::run_event_loop()?;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    // With every library loaded, so packages are tried with it.
    let argument = std::env::args_os().nth(1).unwrap_or_default().to_string_lossy().into_owned();
    if matches!(argument.as_str(), "--version" | "-version") {
        println!("{}", env!("USBRIDGE_VERSION"));
        return Ok(());
    }
    usbridge_core::init_tls();
    #[cfg(target_os = "ios")]
    let storage = Storage::open(platform::data_folder())?;
    #[cfg(not(target_os = "ios"))]
    let storage = Storage::open(Storage::default_root())?;
    let log = logs::install(&storage.path("client.log"));
    #[cfg(target_os = "ios")]
    usbridge_stream::video::set_audio_session();
    #[cfg(not(target_os = "ios"))]
    if let Some(legacy) = Storage::legacy_root() {
        match storage.import_legacy(&legacy) {
            Ok(files) if !files.is_empty() => tracing::info!(target: "storage", ?files, "took over the previous client's data"),
            Ok(_) => {}
            Err(error) => tracing::error!(target: "storage", %error, "could not take over the previous client's data"),
        }
    }

    let runtime = tokio::runtime::Runtime::new()?;
    let window = AppWindow::new()?;
    let app = App::new(storage, log, runtime.handle().clone(), &window);
    app.start();
    #[cfg(not(target_os = "ios"))]
    platform::placement::open(&app, &window);
    // The desktop starts the program with the link someone clicked.
    if argument.starts_with("usbridge://") {
        app.open_link(&window, &argument);
    }
    window.run()?;
    app.close();
    Ok(())
}
