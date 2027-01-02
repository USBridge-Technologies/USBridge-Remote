use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};

use slint::ComponentHandle;
use url::Url;
use usbridge_core::{
    activity::{Category, Entry},
    api::AgentClient,
    connection::{AgentKind, Route, SavedConnection},
    deeplink::{self, DeepLink},
    enroll,
    fleet::{self, Machine, Presence},
    format,
};

use super::{close_dialog, copy, on, open_dialog};
use crate::{app::{App, lock}, model, platform, tailnet::{self, Login, Status}, ui::{self, AppWindow, Dialog, MachineRow, Machines, Os, Shell}};

pub fn os(connection: &SavedConnection) -> Os {
    let os = connection.remote_os.to_lowercase();
    match () {
        () if connection.kind() == Some(AgentKind::Kvm) => Os::Kvm,
        () if os.contains("windows") => Os::Windows,
        () if os.contains("darwin") || os.contains("mac") => Os::Macos,
        () if os.contains("linux") => Os::Linux,
        () => Os::Unknown,
    }
}

pub fn presence(presence: Presence) -> ui::Presence {
    match presence {
        Presence::Checking => ui::Presence::Checking,
        Presence::Online => ui::Presence::Online,
        Presence::HighLoad => ui::Presence::HighLoad,
        Presence::Offline => ui::Presence::Offline,
    }
}

fn status(machine: &Machine) -> String {
    match (machine.presence, machine.last_seen) {
        (Presence::Checking, _) => "Checking…".into(),
        (Presence::Online, _) => "Online".into(),
        (Presence::HighLoad, _) => "High Load".into(),
        (Presence::Offline, None) => "Offline".into(),
        (Presence::Offline, Some(at)) => format!("Offline · {}", format::ago((chrono::Utc::now() - at).to_std().unwrap_or_default())),
    }
}

fn wanted(filter: i32, online_only: bool, connection: &SavedConnection, machine: &Machine) -> bool {
    (!online_only || machine.presence.is_online())
        && match filter {
        1 => connection.kind() == Some(AgentKind::Software),
        2 => connection.kind() == Some(AgentKind::Kvm),
        _ => true,
    }
}

pub fn refresh(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Machines>();
    let (filter, online_only) = (global.get_filter(), global.get_online_only());
    let (mut rows, mut shown) = (Vec::new(), Vec::new());
    for (index, connection) in app.sync.book.rows().into_iter().enumerate() {
        let machine = app.fleet.machine(&fleet::machine_id(&connection));
        if !wanted(filter, online_only, &connection, &machine) {
            continue;
        }
        rows.push(MachineRow {
            name: connection.name.as_str().into(),
            os: os(&connection),
            presence: presence(machine.presence),
            status: status(&machine).into(),
            kind: match connection.kind() {
                Some(AgentKind::Kvm) => "KVM",
                Some(AgentKind::Software) => "Agent",
                None => "",
            }.into(),
            guests: machine.guests as i32,
            lan: connection.internal_host.as_str().into(),
            tailscale: connection.tailscale_host.as_str().into(),
            via_tailscale: connection.effective_route() == Route::Tailscale,
            synced: app.sync.book.is_synced(index),
            auto_register: connection.tailscale_register,
        });
        shown.push(connection);
    }
    global.set_count(if rows.len() == 1 { "1 machine".into() } else { format!("{} machines", rows.len()).into() });
    model::update(&global.get_rows(), rows, |m| global.set_rows(m));
    show_tailscale(app, &global);
    *lock(&app.shown) = shown;
}

fn show_tailscale(app: &App, global: &Machines) {
    let (status, login) = (app.tailnet.status(), app.tailnet.login(control(app).as_ref()));
    let on = app.settings().tailscale_enabled && login.is_some();
    global.set_tailscale_on(on);
    global.set_tailscale_logged_in(login.is_some());
    global.set_tailscale_connected(matches!(status, Status::System | Status::Ready));
    global.set_tailscale_status(
        match status {
            Status::Off if login.is_none() => "Not logged in".into(),
            Status::Off => "Disconnected".into(),
            Status::SignIn(_) => "Waiting for you to log in".into(),
            Status::System | Status::Ready => "Connected".into(),
            Status::Starting => "Connecting…".into(),
            Status::Reconnecting => "Reconnecting…".into(),
            Status::Failed(reason) => reason,
        }
        .into(),
    );
    let Login { name, system } = login.unwrap_or(Login { name: String::new(), system: false });
    global.set_tailscale_system(system);
    global.set_tailscale_login(name.into());
}

fn control(app: &App) -> Option<Url> {
    tailnet::control_url(&app.settings().control_url).unwrap_or_default()
}

/// `opens_page`: someone asked to log in, and gets the page for it once.
fn turn_tailscale_on(app: &Arc<App>, opens_page: bool) {
    // Weak: the app owns the tailnet that keeps this callback.
    let (this, opens_page) = (Arc::downgrade(app), AtomicBool::new(opens_page));
    app.tailnet.turn_on(control(app), move |status| {
        let Some(app) = this.upgrade() else { return };
        if matches!(status, Status::Ready | Status::System) {
            platform::come_back();
        }
        match status {
            Status::SignIn(url) if opens_page.swap(false, Ordering::Relaxed) => super::open_sign_in(&app, url.as_str()),
            // It was only started to log in; turning it on is up to the user.
            Status::Ready | Status::System if !app.settings().tailscale_enabled => app.tailnet.turn_off(),
            Status::Ready | Status::System => app.fleet.refresh(),
            _ => {}
        }
        app.on_ui(refresh);
    });
}

/// After a start, without asking anyone to log in.
pub fn resume_tailscale(app: &Arc<App>) {
    let this = Arc::downgrade(app);
    app.tailnet.ask_system(move || {
        if let Some(app) = this.upgrade() {
            app.on_ui(refresh);
        }
    });
    if app.settings().tailscale_enabled && app.tailnet.can_start_quietly(control(app).as_ref()) {
        turn_tailscale_on(app, false);
    }
}

/// Starts over with what the settings now say.
pub fn restart_tailscale(app: &Arc<App>) {
    app.tailnet.turn_off();
    resume_tailscale(app);
}

/// The machine shown at `row`, and where the book has it now.
pub(super) fn find(app: &App, row: i32) -> Option<(usize, SavedConnection)> {
    let connection = lock(&app.shown).get(usize::try_from(row).ok()?)?.clone();
    let index = app.sync.book.rows().iter().position(|r| *r == connection)?;
    Some((index, connection))
}

/// Shows the change now and sends it to the account in the background.
pub(super) fn changed(app: &Arc<App>, window: &AppWindow) {
    super::refresh(app, window);
    app.fleet.refresh();
    let app = app.clone();
    app.runtime.clone().spawn(async move { super::account::sync(&app).await });
}

fn fill_form(app: &App, window: &AppWindow, row: i32, connection: &SavedConnection, synced: bool) {
    let global = window.global::<Machines>();
    global.set_current(row);
    global.set_over_usb(false);
    global.set_form_name(connection.name.as_str().into());
    global.set_form_lan(connection.internal_host.as_str().into());
    global.set_form_tailscale(connection.tailscale_host.as_str().into());
    global.set_form_token(connection.master_key.as_str().into());
    global.set_form_register(connection.tailscale_register);
    global.set_form_sync(synced && app.sync.enabled());
}

pub(super) fn clear_form(app: &App, window: &AppWindow) {
    fill_form(app, window, -1, &unsaved(), app.settings().auto_sync_new_connections);
}

/// A new one also gets into the tailnet, unless it is told not to.
fn unsaved() -> SavedConnection {
    SavedConnection { tailscale_register: true, ..Default::default() }
}

/// Gets the machine that has just answered into the tailnet, if that is still
/// to be done, and notes its address there.
pub(super) fn enroll(app: &Arc<App>, agent: AgentClient, connection: SavedConnection) {
    /// Machines this is being done for.
    static GOING_ON: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let key = connection.sync_key();
    if !connection.tailscale_register || lock(&GOING_ON).contains(&key) {
        return;
    }
    lock(&GOING_ON).push(key.clone());
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let saved = || app.sync.book.rows().into_iter().enumerate().find(|(_, c)| c.sync_key() == key);
        let wanted = || match saved() {
            Some((_, saved)) => saved.tailscale_register,
            // Tried out without saving it.
            None => lock(&app.opened).as_ref().is_some_and(|c| c.sync_key() == key),
        };
        let sign_in = |page: String| {
            app.notify(format!("Sign in to Tailscale in your browser to add {}", connection.name));
            super::open_sign_in(&app, &page);
        };
        let address = enroll::enroll(&agent, enroll::WAIT, wanted, sign_in).await;
        lock(&GOING_ON).retain(|k| *k != key);
        let Some(address) = address else { return };
        platform::come_back();
        if let Some((index, mut saved)) = saved() {
            saved.tailscale_host = enroll::beside(&address, connection.dial_host().unwrap_or_default());
            app.sync.book.update(index, saved);
        }
        app.notify(format!("{} is in your Tailscale network", connection.name));
        app.on_ui(changed);
    });
}

/// Opens the form of a saved machine that is on screen.
pub(super) fn edit(app: &App, window: &AppWindow, connection: &SavedConnection) {
    let row = lock(&app.shown).iter().position(|c| c == connection);
    if let Some((index, connection)) = row.and_then(|r| find(app, r as i32)) {
        fill_form(app, window, row.map_or(-1, |r| r as i32), &connection, app.sync.book.is_synced(index));
        open_dialog(window, Dialog::Machine);
    }
}

/// Opens the form of a link, with `link` in it.
pub(super) fn open_link(app: &App, window: &AppWindow, link: &str) {
    fill_form(app, window, -1, &unsaved(), false);
    window.global::<Machines>().set_link(link.trim().into());
    open_dialog(window, Dialog::PasteLink);
    if !link.is_empty() {
        // Says at once what is wrong with it.
        linked(window);
    }
}

fn open_about(app: &App, window: &AppWindow, row: i32, dialog: Dialog) {
    if let Some((_, connection)) = find(app, row) {
        fill_form(app, window, row, &connection, false);
        open_dialog(window, dialog);
    }
}

/// `connection` with what is in the form.
fn filled(form: &Machines, mut connection: SavedConnection) -> SavedConnection {
    connection.name = form.get_form_name().trim().into();
    connection.internal_host = form.get_form_lan().trim().into();
    connection.tailscale_host = form.get_form_tailscale().trim().into();
    connection.host.clear();
    connection.master_key = form.get_form_token().trim().into();
    connection.tailscale_register = form.get_form_register();
    connection
}

/// Connects to a machine that is not saved.
fn try_out(app: &Arc<App>, window: &AppWindow, mut connection: SavedConnection) {
    connection.normalize();
    if connection.name.is_empty() {
        connection.name = connection.dial_host().unwrap_or_default().into();
    }
    close_dialog(window);
    super::session::open(app, window, connection);
}

fn save(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Machines>();
    let row = global.get_current();
    let old = find(app, row);
    if row >= 0 && old.is_none() {
        // Another device changed or deleted it while the form was open.
        window.global::<Shell>().set_dialog_error("This connection changed on another device. Close this form and try again.".into());
        return;
    }
    let connection = filled(&global, old.as_ref().map(|(_, c)| c.clone()).unwrap_or_default());
    let sync = global.get_form_sync();
    let (index, action) = match old {
        Some((index, _)) => {
            app.sync.book.update(index, connection);
            if app.sync.enabled() && app.sync.book.is_synced(index) != sync {
                app.sync.book.set_synced(index, sync);
            }
            (index, "Edited connection")
        }
        None => (app.sync.book.add(connection, sync), "Added connection"),
    };
    let name = app.sync.book.get(index).map(|c| c.name).unwrap_or_default();
    app.record(Entry::user(Category::Connection, action, name));
    close_dialog(window);
    changed(app, window);
}

/// The machine of the link in the form; says what is wrong with it if none.
fn linked(window: &AppWindow) -> Option<SavedConnection> {
    let form = window.global::<Machines>();
    let error = match deeplink::parse(form.get_link().trim()) {
        Ok(DeepLink::Connect(link)) => {
            let mut connection = link.connection;
            connection.name = form.get_form_name().trim().into();
            connection.tailscale_register = form.get_form_register();
            return Some(connection);
        }
        Ok(_) if cfg!(target_arch = "wasm32") => "This is an invitation: there is nothing to save. Choose Connect.".into(),
        Ok(_) => "This app cannot accept an invitation yet. Open its link in a browser.".into(),
        Err(error) => error.to_string(),
    };
    window.global::<Shell>().set_dialog_error(error.into());
    None
}

fn import_link(app: &Arc<App>, window: &AppWindow) {
    let Some(connection) = linked(window) else { return };
    let sync = app.sync.enabled() && app.settings().auto_sync_new_connections;
    let index = app.sync.book.add(connection, sync);
    let name = app.sync.book.get(index).map(|c| c.name).unwrap_or_default();
    app.record(Entry::user(Category::Connection, "Added connection from a link", name));
    close_dialog(window);
    changed(app, window);
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Machines, on_set_filter, |app, w, filter| {
        w.global::<Machines>().set_filter(filter);
        refresh(app, w);
    });
    on!(app, window, Machines, on_set_online_only, |app, w, on| {
        w.global::<Machines>().set_online_only(on);
        refresh(app, w);
    });
    on!(app, window, Machines, on_set_tailscale, |app, w, on| {
        app.change_settings(|s| s.tailscale_enabled = on);
        app.record(Entry::user(Category::Settings, if on { "Turned Tailscale on" } else { "Turned Tailscale off" }, "This client"));
        restart_tailscale(app);
        super::refresh(app, w);
    });
    on!(app, window, Machines, on_tailscale_log_in, |app, w| {
        if let Status::SignIn(url) = app.tailnet.status() {
            super::open_sign_in(app, url.as_str());
        } else {
            turn_tailscale_on(app, true);
            refresh(app, w);
        }
    });
    on!(app, window, Machines, on_tailscale_log_out, |app, w| {
        app.tailnet.log_out(control(app).as_ref());
        app.change_settings(|s| s.tailscale_enabled = false);
        app.record(Entry::user(Category::Settings, "Logged out of Tailscale", "This client"));
        super::refresh(app, w);
    });
    on!(app, window, Machines, on_connect, |app, w, row| {
        if let Some((_, connection)) = find(app, row) {
            super::session::open(app, w, connection);
        }
    });
    on!(app, window, Machines, on_set_route, |app, w, row, tailscale| {
        if let Some((index, mut connection)) = find(app, row) {
            let (route, name) = if tailscale { (Route::Tailscale, "Tailscale") } else { (Route::Direct, "LAN") };
            app.record(Entry::user(Category::Connection, format!("Switched route to {name}"), connection.name.clone()));
            connection.route = route;
            app.sync.book.update(index, connection);
            changed(app, w);
        }
    });
    on!(app, window, Machines, on_toggle_sync, |app, w, row| {
        if !app.sync.enabled() {
            app.notify(if app.sync.account.token().is_none() { "Log in first to sync your connections." } else { "Set a sync passphrase in User Manager first." });
        } else if let Some((index, connection)) = find(app, row) {
            let sync = !app.sync.book.is_synced(index);
            app.sync.book.set_synced(index, sync);
            app.record(Entry::user(Category::Connection, if sync { "Turned sync on" } else { "Turned sync off" }, connection.name));
            changed(app, w);
        }
    });
    on!(app, window, Machines, on_toggle_register, |app, w, row| {
        if let Some((index, mut connection)) = find(app, row) {
            connection.tailscale_register = !connection.tailscale_register;
            app.sync.book.update(index, connection);
            changed(app, w);
        }
    });
    on!(app, window, Machines, on_add, |app, w| {
        clear_form(app, w);
        open_dialog(w, Dialog::Machine);
    });
    window.global::<Machines>().on_has_tailscale(|link| matches!(deeplink::parse(link.trim()), Ok(DeepLink::Connect(link)) if !link.connection.tailscale_host.is_empty()));
    on!(app, window, Machines, on_add_link, |app, w| open_link(app, w, ""));
    on!(app, window, Machines, on_edit, |app, w, row| {
        if let Some((index, connection)) = find(app, row) {
            fill_form(app, w, row, &connection, app.sync.book.is_synced(index));
            open_dialog(w, Dialog::Machine);
        }
    });
    on!(app, window, Machines, on_ask_delete, |app, w, row| open_about(app, w, row, Dialog::DeleteMachine));
    on!(app, window, Machines, on_save, |app, w| save(app, w));
    on!(app, window, Machines, on_delete, |app, w| {
        if let Some((index, _)) = find(app, w.global::<Machines>().get_current())
            && let Some(removed) = app.sync.book.remove(index)
        {
            app.record(Entry::user(Category::Connection, "Deleted connection", removed.name));
        }
        close_dialog(w);
        changed(app, w);
    });
    on!(app, window, Machines, on_try_out, |app, w| {
        let form = w.global::<Machines>();
        // One added over USB is saved already.
        let saved = find(app, form.get_current()).map(|(_, c)| c);
        let connection = filled(&form, saved.clone().unwrap_or_default());
        if saved.is_some() {
            save(app, w);
        }
        try_out(app, w, connection);
    });
    on!(app, window, Machines, on_try_link, |app, w| {
        #[cfg(target_arch = "wasm32")]
        if matches!(deeplink::parse(&w.global::<Machines>().get_link()), Ok(DeepLink::Join { .. })) {
            let link = w.global::<Machines>().get_link();
            return super::open_link(app, w, &link);
        }
        if let Some(connection) = linked(w) {
            try_out(app, w, connection);
        }
    });
    on!(app, window, Machines, on_import_link, |app, w| import_link(app, w));
    on!(app, window, Machines, on_copy_link, |app, w| {
        if let Some((_, connection)) = find(app, w.global::<Machines>().get_current()) {
            copy(app, deeplink::connect_link(&connection), "Link copied. It gives full control of the machine.");
            app.record(Entry::user(Category::Connection, "Copied connect link", connection.name));
            super::activity::refresh(app, w);
        }
        close_dialog(w);
    });
}
