//! Accepting an invitation to somebody's machine, in a browser.

use std::sync::{Arc, Mutex};

use slint::ComponentHandle;
use usbridge_core::{activity::{Category, Entry}, invitation::{Guest, JoinError}};

use super::{account, close_dialog, is_open, on, open_dialog, open_url};
use crate::{app::{App, lock}, ui::{AppWindow, Dialog, Invitation, Shell}};

/// The invitation in the dialog.
static SHARE: Mutex<String> = Mutex::new(String::new());

/// Says what the invitation is about.
pub(super) fn open(app: &Arc<App>, window: &AppWindow, share: String) {
    let global = window.global::<Invitation>();
    global.set_name(Default::default());
    global.set_note("Looking up the invitation…".into());
    global.set_ready(false);
    global.set_sign_in_page(Default::default());
    show_account(app, window);
    lock(&SHARE).clone_from(&share);
    open_dialog(window, Dialog::Join);
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let result = app.sync.account.cloud.share(&share).await.map_err(|e| match JoinError::from(e) {
            // Here it says nothing of the account.
            JoinError::NotInvited => "This invitation does not exist. Ask for a new one.".to_owned(),
            error => error.to_string(),
        });
        app.on_ui(move |_, window| {
            if !is_current(window, &share) {
                return;
            }
            let global = window.global::<Invitation>();
            match result {
                Ok(found) if found.live => {
                    global.set_name(found.device_name.as_str().into());
                    global.set_note(found.describe().into());
                    global.set_ready(true);
                }
                Ok(_) => fail(window, JoinError::Ended.to_string()),
                Err(error) => fail(window, error),
            }
        });
    });
}

fn is_current(window: &AppWindow, share: &str) -> bool {
    is_open(window, Dialog::Join) && *lock(&SHARE) == share
}

fn fail(window: &AppWindow, error: String) {
    window.global::<Invitation>().set_note(Default::default());
    let shell = window.global::<Shell>();
    shell.set_dialog_busy(false);
    shell.set_dialog_error(error.into());
}

fn show_account(app: &App, window: &AppWindow) {
    window.global::<Invitation>().set_email(app.sync.account.email().filter(|_| app.sync.account.token().is_some()).unwrap_or_default().into());
}

/// Signs in first, if nobody has or `anew`.
fn accept(app: &Arc<App>, window: &AppWindow, anew: bool) {
    let shell = window.global::<Shell>();
    if shell.get_dialog_busy() || !window.global::<Invitation>().get_ready() {
        return;
    }
    shell.set_dialog_busy(true);
    shell.set_dialog_error(Default::default());
    let (app, share) = (app.clone(), lock(&SHARE).clone());
    app.runtime.clone().spawn(async move {
        let result = join(&app, &share, anew).await;
        app.on_ui(move |app, window| {
            if !is_current(window, &share) {
                return;
            }
            window.global::<Invitation>().set_sign_in_page(Default::default());
            window.global::<Shell>().set_dialog_busy(false);
            show_account(app, window);
            match result {
                Ok(guest) => {
                    close_dialog(window);
                    super::refresh(app, window);
                    app.record(Entry::user(Category::Connection, "Accepted an invitation", guest.device_name()));
                    super::session::open_as_guest(app, window, guest);
                }
                Err(error) => window.global::<Shell>().set_dialog_error(error.into()),
            }
        });
    });
}

async fn join(app: &Arc<App>, share: &str, anew: bool) -> Result<Arc<Guest>, String> {
    if anew {
        app.sync.sign_out().await;
    }
    if app.sync.account.token().is_none() {
        sign_in(app, share).await?;
    }
    match Guest::join(&app.sync.account, share).await {
        // What this browser remembers is too old.
        Err(JoinError::SignIn) => {
            sign_in(app, share).await?;
            Guest::join(&app.sync.account, share).await.map_err(|e| e.to_string())
        }
        result => result.map_err(|e| e.to_string()),
    }
}

async fn sign_in(app: &Arc<App>, share: &str) -> Result<(), String> {
    let share = share.to_owned();
    account::log_in(app, move |app, page| {
        // For a browser that lets no page open another by itself.
        app.on_ui(move |_, window| {
            if is_current(window, &share) {
                window.global::<Invitation>().set_sign_in_page(page.into());
            }
        });
    })
    .await
    .map_err(|e| e.to_string())
}

pub(super) fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Invitation, on_accept, |app, w| accept(app, w, false));
    on!(app, window, Invitation, on_change_account, |app, w| accept(app, w, true));
    on!(app, window, Invitation, on_open_sign_in, |app, w| open_url(app, &w.global::<Invitation>().get_sign_in_page()));
}
