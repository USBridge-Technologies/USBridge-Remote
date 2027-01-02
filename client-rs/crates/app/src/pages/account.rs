use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

use slint::ComponentHandle;
use usbridge_core::{account::LoginError, activity::{Category, Entry}, sync::SyncError};

use super::{on, open_sign_in};
use crate::{app::App, model, platform, ui::{AppWindow, License, Shell, User}};

/// One browser sign-in at a time.
static SIGNING_IN: AtomicBool = AtomicBool::new(false);

pub fn refresh(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<User>();
    let account = &app.sync.account;
    let email = account.email().unwrap_or_default();
    global.set_initial(email.chars().take(1).flat_map(char::to_uppercase).collect::<String>().into());
    global.set_email(email.into());
    global.set_expired(account.session_expired());
    global.set_signing_in(SIGNING_IN.load(Ordering::Relaxed));
    global.set_sync_ready(app.sync.enabled());
    global.set_auto_sync(app.settings().auto_sync_new_connections);
    if !app.sync.enabled() {
        global.set_sync_status("Enter your passphrase to sync on this device.".into());
    } else if global.get_sync_status().is_empty() {
        global.set_sync_status("Waiting for the first sync.".into());
    }
}

/// Syncs, says how it went, and shows what arrived.
pub async fn sync(app: &Arc<App>) {
    if !app.sync.enabled() {
        return;
    }
    let status = match app.sync.sync().await {
        Ok(()) => format!("Last synced at {}.", chrono::Local::now().format("%H:%M")),
        Err(error) => {
            tracing::warn!(target: "sync", %error, "sync failed");
            error.to_string()
        }
    };
    app.on_ui(move |app, window| {
        window.global::<User>().set_sync_status(status.into());
        super::refresh(app, window);
    });
}

/// Opens the page to sign in on, tells where it is, and waits.
pub(super) async fn log_in(app: &Arc<App>, tell: impl FnOnce(&Arc<App>, String)) -> Result<(), LoginError> {
    let account = &app.sync.account;
    let first = !SIGNING_IN.swap(true, Ordering::Relaxed);
    let result = async {
        let start = account.start_login().await?;
        open_sign_in(app, &start.verification_url);
        tell(app, start.verification_url);
        app.on_ui(refresh);
        account.finish_login(&start.code).await
    }
    .await;
    if first {
        SIGNING_IN.store(false, Ordering::Relaxed);
    }
    if result.is_ok() {
        platform::come_back();
        app.record(Entry::user(Category::Account, "Signed in", account.email().unwrap_or_default()));
    }
    result
}

fn sign_in(app: &Arc<App>) {
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        match log_in(&app, |_, _| {}).await {
            Ok(()) => {
                sync(&app).await;
                load_licenses(&app).await;
            }
            Err(error) => app.notify(error.to_string()),
        }
        app.on_ui(super::refresh);
    });
}

async fn load_licenses(app: &Arc<App>) {
    if app.sync.account.token().is_none() {
        return;
    }
    match app.sync.account.licenses().await {
        Ok(licenses) => app.on_ui(move |_, window| {
            let rows = licenses
                .into_iter()
                .map(|l| License { name: format!("{} {}", l.kind, l.tier).trim().into(), status: l.status.into(), key: l.identifier.into() })
                .collect();
            let global = window.global::<User>();
            model::update(&global.get_licenses(), rows, |m| global.set_licenses(m));
        }),
        Err(error) => tracing::warn!(target: "account", %error, "could not load licenses"),
    }
}

/// Takes the passphrase out of the window; it must not linger there.
fn take_passphrase(window: &AppWindow) -> String {
    let global = window.global::<User>();
    let passphrase = global.get_passphrase().to_string();
    global.set_passphrase(Default::default());
    passphrase
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, User, on_sign_in, |app, _w| sign_in(app));
    on!(app, window, User, on_sign_out, |app, _w| {
        let app = app.clone();
        app.runtime.clone().spawn(async move {
            let email = app.sync.account.email().unwrap_or_default();
            app.sync.sign_out().await;
            app.record(Entry::user(Category::Account, "Signed out", email));
            app.on_ui(|app, window| {
                let global = window.global::<User>();
                model::update(&global.get_licenses(), Vec::new(), |m| global.set_licenses(m));
                super::refresh(app, window);
            });
        });
    });
    on!(app, window, User, on_sync_now, |app, _w| {
        let app = app.clone();
        app.runtime.clone().spawn(async move { sync(&app).await });
    });
    on!(app, window, User, on_load_licenses, |app, _w| {
        let app = app.clone();
        app.runtime.clone().spawn(async move { load_licenses(&app).await });
    });
    on!(app, window, User, on_set_auto_sync, |app, w, on| {
        app.change_settings(|s| s.auto_sync_new_connections = on);
        refresh(app, w);
    });
    on!(app, window, User, on_save_passphrase, |app, w| {
        let shell = w.global::<Shell>();
        // Enter in the field comes here too.
        if w.global::<User>().get_passphrase().is_empty() || shell.get_dialog_busy() {
            return;
        }
        shell.set_dialog_busy(true);
        let (passphrase, app) = (take_passphrase(w), app.clone());
        app.runtime.clone().spawn(async move {
            // There is no dialog here to say it in.
            match app.sync.set_passphrase(&passphrase).await {
                Ok(()) => {
                    app.record(Entry::user(Category::Account, "Turned connection sync on", app.sync.account.email().unwrap_or_default()));
                    app.notify("Connections sync is on");
                }
                Err(error) => app.notify(error.to_string()),
            }
            app.on_ui(|app, window| {
                window.global::<Shell>().set_dialog_busy(false);
                super::refresh(app, window);
            });
        });
    });
    on!(app, window, User, on_reset_passphrase, |app, w| {
        let (passphrase, this) = (take_passphrase(w), app.clone());
        app.run_dialog(async move {
            this.sync.reset_passphrase(&passphrase).await?;
            this.record(Entry::user(Category::Account, "Reset the sync passphrase", this.sync.account.email().unwrap_or_default()));
            Ok::<_, SyncError>(())
        });
    });
    on!(app, window, User, on_delete_account, |app, _w| {
        let this = app.clone();
        app.run_dialog(async move {
            let email = this.sync.account.email().unwrap_or_default();
            this.sync.account.delete().await?;
            this.sync.book.sign_out();
            this.record(Entry::user(Category::Account, "Deleted account", email));
            Ok::<_, usbridge_core::sync::cloud::CloudError>(())
        });
    });
}
