//! Adding a machine without typing: from a QR code, or over a KVM's USB cable.

use std::{sync::{Arc, atomic::{AtomicBool, AtomicU32, Ordering}}, time::Duration};

use slint::ComponentHandle;
use usbridge_core::{
    activity::{Category, Entry},
    connection::SavedConnection,
    deeplink::link_of_code,
    usb_setup::{self, Claim},
};

use super::{machines, on, open_dialog};
use crate::{app::App, platform::{self, Picture}, ui::{AppWindow, Dialog, Machines, Shell, UsbSearch}};

/// Scans started so far; only the last one shows its pictures.
static SCANS: AtomicU32 = AtomicU32::new(0);

/// One scan, as the camera's thread and the window see it.
struct Scan {
    number: u32,
    wanted: AtomicBool,
    /// The last picture is on screen, so the next one may come.
    shown: AtomicBool,
}

impl Scan {
    /// Whether the dialog still waits for it.
    fn wanted(&self, window: &AppWindow) -> bool {
        let open = !platform::SCANS_IN_DIALOG || window.global::<Shell>().get_dialog() == Dialog::ScanQr;
        let wanted = open && SCANS.load(Ordering::Relaxed) == self.number;
        self.wanted.store(wanted, Ordering::Relaxed);
        wanted
    }
}

fn show(app: &Arc<App>, scan: &Arc<Scan>, picture: &Picture) -> bool {
    if scan.shown.swap(false, Ordering::Relaxed) {
        let (scan, picture) = (scan.clone(), picture.clone());
        app.on_ui(move |_, window| {
            if scan.wanted(window) {
                window.global::<Machines>().set_viewfinder(slint::Image::from_rgb8(picture));
            }
            scan.shown.store(true, Ordering::Relaxed);
        });
    }
    scan.wanted.load(Ordering::Relaxed)
}

fn scan(app: &Arc<App>, window: &AppWindow) {
    let number = SCANS.fetch_add(1, Ordering::Relaxed) + 1;
    let scan = Arc::new(Scan { number, wanted: true.into(), shown: true.into() });
    if platform::SCANS_IN_DIALOG {
        window.global::<Machines>().set_viewfinder(slint::Image::default());
        open_dialog(window, Dialog::ScanQr);
    }
    let app = app.clone();
    #[cfg(not(target_arch = "wasm32"))]
    app.runtime.clone().spawn_blocking(move || {
        let result = platform::scan_qr(|picture| show(&app, &scan, picture));
        scanned(&app, scan, result);
    });
    // Begun here, while the click still counts.
    #[cfg(target_arch = "wasm32")]
    {
        let (this, showing) = (app.clone(), scan.clone());
        let scanning = platform::scan_qr(move |picture| show(&this, &showing, picture));
        app.runtime.clone().spawn(async move { scanned(&app, scan, scanning.await) });
    }
}

fn scanned(app: &Arc<App>, scan: Arc<Scan>, result: Result<Option<String>, String>) {
    app.on_ui(move |app, window| {
        if !scan.wanted(window) {
            return;
        }
        match result {
            Ok(None) => {}
            Ok(Some(text)) => super::open_link(app, window, &link_of_code(&text)),
            Err(error) if platform::SCANS_IN_DIALOG => window.global::<Shell>().set_dialog_error(error.into()),
            Err(error) => app.notify(error),
        }
    });
}

fn search(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Machines>();
    if global.get_usb() == UsbSearch::Searching {
        return;
    }
    global.set_usb(UsbSearch::Searching);
    global.set_usb_note(Default::default());
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let result = usb_setup::claim().await;
        app.on_ui(move |app, window| match result {
            Ok(claim) => found(app, window, claim),
            Err(error) => {
                let global = window.global::<Machines>();
                global.set_usb(UsbSearch::Failed);
                global.set_usb_note(error.to_string().into());
            }
        });
    });
}

/// The KVM gives its token only once, so the machine is saved before anything
/// else; the form then changes the saved one.
fn found(app: &Arc<App>, window: &AppWindow, claim: Claim) {
    let global = window.global::<Machines>();
    let mut connection = SavedConnection { master_key: claim.master_key.clone(), internal_host: claim.host.clone(), ..Default::default() };
    let typed = global.get_form_name();
    let open = window.global::<Shell>().get_dialog() == Dialog::Machine && global.get_over_usb();
    let names = [if open { typed.trim() } else { "" }, claim.hostname.trim(), "USBridge KVM"];
    connection.name = names.into_iter().find(|n| !n.is_empty()).unwrap_or_default().into();
    connection.tailscale_register = !open || global.get_form_register();
    let sync = app.sync.enabled() && app.settings().auto_sync_new_connections;
    let index = app.sync.book.add(connection, sync);
    let Some(saved) = app.sync.book.get(index) else { return };
    app.record(Entry::user(Category::Connection, "Added KVM over USB", saved.name.clone()));
    global.set_usb(UsbSearch::Found);
    // The form finds the machine among those shown.
    global.set_filter(0);
    global.set_online_only(false);
    machines::changed(app, window);
    if open {
        machines::edit(app, window, &saved);
        global.set_over_usb(true);
    } else {
        app.notify(format!("Added {} over USB", saved.name));
    }
    if claim.is_temporary() {
        let app = app.clone();
        app.runtime.clone().spawn(async move {
            if let Some(address) = usb_setup::network_address(&claim).await {
                app.on_ui(move |app, window| replace_address(app, window, claim, address));
            }
        });
    }
}

/// Puts the KVM's address in the network in place of the one on the cable.
fn replace_address(app: &Arc<App>, window: &AppWindow, claim: Claim, address: String) {
    if window.global::<Shell>().get_dialog() != Dialog::None {
        // Not under an open form, which may be about this machine.
        let (app, window) = (app.clone(), window.as_weak());
        slint::Timer::single_shot(Duration::from_secs(1), move || {
            if let Some(window) = window.upgrade() {
                replace_address(&app, &window, claim, address);
            }
        });
        return;
    }
    let rows = app.sync.book.rows();
    let Some(index) = rows.iter().position(|r| r.internal_host == claim.host && r.master_key == claim.master_key) else { return };
    let connection = SavedConnection { internal_host: address, host: String::new(), ..rows[index].clone() };
    app.sync.book.update(index, connection);
    machines::changed(app, window);
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Machines>();
    global.set_scans_qr(platform::SCANS_QR);
    global.set_sets_up_over_usb(platform::SETS_UP_OVER_USB);
    on!(app, window, Machines, on_scan_qr, |app, w| scan(app, w));
    on!(app, window, Machines, on_add_over_usb, |app, w| {
        machines::clear_form(app, w);
        w.global::<Machines>().set_over_usb(true);
        open_dialog(w, Dialog::Machine);
        search(app, w);
    });
    on!(app, window, Machines, on_search_usb, |app, w| search(app, w));
}

#[cfg(test)]
mod tests {
    use slint::Model;
    use usbridge_core::{logs::LogBuffer, storage::Storage};

    use super::*;

    #[test]
    fn a_scan_ends_with_its_dialog() {
        i_slint_backend_testing::init_no_event_loop();
        let window = AppWindow::new().unwrap();
        let scan = Scan { number: SCANS.fetch_add(1, Ordering::Relaxed) + 1, wanted: true.into(), shown: true.into() };
        open_dialog(&window, Dialog::ScanQr);
        assert!(scan.wanted(&window));
        window.global::<Shell>().set_dialog(Dialog::None);
        assert!(!scan.wanted(&window) && !scan.wanted.load(Ordering::Relaxed));
        open_dialog(&window, Dialog::ScanQr);
        SCANS.fetch_add(1, Ordering::Relaxed);
        assert!(!scan.wanted(&window), "another one took over");
    }

    #[test]
    fn a_kvm_found_over_usb_is_saved_at_once() {
        i_slint_backend_testing::init_no_event_loop();
        usbridge_core::init_tls();
        let data = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let window = AppWindow::new().unwrap();
        let app = App::new(Storage::open(data.path()).unwrap(), LogBuffer::default(), runtime.handle().clone(), &window);
        let global = window.global::<Machines>();
        machines::clear_form(&app, &window);
        global.set_over_usb(true);
        global.set_filter(1);
        open_dialog(&window, Dialog::Machine);
        let claim = Claim { master_key: "key".into(), host: "10.55.0.1".into(), lan_addrs: Some(vec!["192.168.1.9".into()]), hostname: "kvm-01".into() };
        let temporary = Claim { lan_addrs: None, ..claim.clone() };
        found(&app, &window, claim);
        assert_eq!((global.get_form_name().as_str(), global.get_form_token().as_str(), global.get_current()), ("kvm-01", "key", 0));
        assert!(global.get_over_usb() && global.get_usb() == UsbSearch::Found);

        window.global::<Shell>().set_dialog(Dialog::None);
        replace_address(&app, &window, temporary, "192.168.1.9".into());
        assert_eq!(global.get_rows().row_data(0).unwrap().lan, "192.168.1.9");
        assert_eq!(global.get_rows().row_count(), 1);
    }
}
