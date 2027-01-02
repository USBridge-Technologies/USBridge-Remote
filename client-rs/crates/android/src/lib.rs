#![cfg(target_os = "android")]

use slint::{ComponentHandle, android::AndroidApp};
use usbridge_client::{app::App, platform, ui::AppWindow};
use usbridge_core::{logs, storage::Storage};

fn run(android: AndroidApp) -> Result<(), Box<dyn std::error::Error>> {
    let files = android.internal_data_path().ok_or("the system gave no folder")?;
    // SAFETY: both are the system's and outlive this function.
    unsafe { platform::attach(android.vm_as_ptr(), android.activity_as_ptr())? };
    usbridge_core::init_tls();
    let storage = Storage::open(files.join("v4"))?;
    let log = logs::install(&storage.path("client.log"));
    slint::android::init(android)?;

    let runtime = tokio::runtime::Runtime::new()?;
    let window = AppWindow::new()?;
    platform::answer_back(&window);
    let app = App::new(storage, log, runtime.handle().clone(), &window);
    app.start();
    window.run()?;
    app.close();
    Ok(())
}

#[unsafe(no_mangle)]
fn android_main(android: AndroidApp) {
    if let Err(error) = run(android) {
        // Seen in logcat, as the runtime of Rust sends it there.
        eprintln!("USBridge stopped: {error}");
    }
    // The toolkit starts only once per process, and Android keeps processes.
    std::process::exit(0);
}
