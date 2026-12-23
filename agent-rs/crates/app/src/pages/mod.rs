//! What the buttons do.

mod access;
mod apps;
mod network;
mod settings;
mod streaming;

pub(crate) use settings::{check as look_for_updates, look_at_autostart, set_autostart};

use std::sync::Arc;

use slint::ComponentHandle;

use crate::{app::{App, lock}, show, ui::{Account, AgentWindow, Dialog, Overview, Page, Shell, System}, words::tr};

/// Connects a callback of a global to code that gets the app and the window.
macro_rules! on {
    ($app:expr, $window:expr, $global:ident, $callback:ident, |$a:ident, $w:ident $(, $argument:ident)*| $body:expr) => {{
        let (app, window) = ($app.clone(), slint::ComponentHandle::as_weak($window));
        slint::ComponentHandle::global::<$global>($window).$callback(move |$($argument),*| {
            if let Some(window) = window.upgrade() {
                let ($a, $w) = (&app, &window);
                $body;
            }
        });
    }};
}
/// The same for one that only tells the engine something.
macro_rules! tell {
    ($app:expr, $window:expr, $global:ident, $callback:ident, |$admin:ident $(, $argument:ident)*| $work:expr) => {
        on!($app, $window, $global, $callback, |app, _window $(, $argument)*| {
            let $admin = app.admin.clone();
            app.run(async move { $work.await.map(drop) })
        })
    };
}
use {on, tell};

pub fn bind(app: &Arc<App>, window: &AgentWindow) {
    shell(app, window);
    overview(app, window);
    access::bind(app, window);
    streaming::bind(app, window);
    apps::bind(app, window);
    network::bind(app, window);
    system(app, window);
    account(app, window);
    settings::bind(app, window);
}

fn copy(app: &Arc<App>, text: &str) {
    // The clipboard keeps the text only as long as its owner lives.
    thread_local!(static CLIPBOARD: std::cell::RefCell<Option<arboard::Clipboard>> = const { std::cell::RefCell::new(None) });
    let result = CLIPBOARD.with_borrow_mut(|clipboard| {
        if clipboard.is_none() {
            *clipboard = Some(arboard::Clipboard::new()?);
        }
        clipboard.as_mut().map_or(Ok(()), |c| c.set_text(text))
    });
    app.notify(if result.is_ok() { tr!("Copied") } else { tr!("The clipboard cannot be used.") });
}

fn open_url(app: &Arc<App>, url: &str) {
    if !url.starts_with("https://") || open::that_detached(url).is_err() {
        app.notify(tr!("The browser could not be opened."));
    }
}

/// Opens the page the engine answers with.
fn visit(app: &Arc<App>, page: impl Future<Output = usbridge_agent_admin::Result<String>> + Send + 'static) {
    let me = app.clone();
    app.run(async move {
        let url = page.await?;
        if !url.is_empty() {
            open_url(&me, &url);
        }
        Ok(())
    });
}

fn shell(app: &Arc<App>, window: &AgentWindow) {
    on!(app, window, Shell, on_dismiss_notice, |_app, w| w.global::<Shell>().set_notice(Default::default()));
    on!(app, window, Shell, on_open_url, |app, _w, url| open_url(app, &url));
    on!(app, window, Shell, on_copy, |app, _w, text| copy(app, &text));
    on!(app, window, Shell, on_confirmed, |app, w| {
        let work = lock(&app.forms).confirmed.take();
        match work {
            Some(work) => app.run_dialog(w, work, |_, _, ()| {}),
            // It failed before: ask anew, with what is true now.
            None => w.global::<Shell>().set_dialog(Dialog::None),
        }
    });
    on!(app, window, Shell, on_pin_entered, |app, w| {
        let (admin, pin) = (app.admin.clone(), w.global::<Shell>().get_pin().to_string());
        app.run_dialog(w, async move { right_pin(&admin, pin).await }, |app, window, pin| {
            app.remember_pin(pin);
            window.global::<Shell>().set_pin(Default::default());
            let next = lock(&app.forms).after_pin.take();
            if let Some(next) = next {
                next(app, window);
            }
        });
    });
    on!(app, window, Shell, on_unlock, |app, w| {
        let known = app.snapshot().is_some_and(|s| s.security.configured);
        let (admin, pin) = (app.admin.clone(), w.global::<Shell>().get_pin().to_string());
        app.run_dialog(w, async move { if known { right_pin(&admin, pin).await } else { Ok(String::new()) } }, |app, window, pin| {
            app.remember_pin(pin);
            app.unlock();
            window.global::<Shell>().set_pin(Default::default());
            if let Some(snapshot) = app.snapshot() {
                show::locked(window, &snapshot, true);
            }
        });
    });
}

async fn right_pin(admin: &usbridge_agent_admin::Admin, pin: String) -> usbridge_agent_admin::Result<String> {
    if admin.check_pin(&pin).await? { Ok(pin) } else { Err(usbridge_agent_admin::Error::Refused(tr!("This is not the PIN.").into())) }
}

fn overview(app: &Arc<App>, window: &AgentWindow) {
    on!(app, window, Overview, on_copy_link, |app, _w| {
        if let Some(snapshot) = app.snapshot() {
            copy(app, &snapshot.link);
        }
    });
    on!(app, window, Overview, on_new_key, |app, w| {
        app.with_pin(w, false, |app, window| {
            let admin = app.admin.clone();
            app.ask(window, tr!("Make a new token?").into(), tr!("The present one stops working at once. Every client that uses it has to be added again."), tr!("Make new token"), async move { admin.regenerate_key().await.map(drop) });
        })
    });
    on!(app, window, Overview, on_open, |_app, w, page| {
        let page = match page.as_str() {
            "streaming" => Page::Streaming,
            "network" => Page::Network,
            _ => Page::System,
        };
        w.global::<Shell>().set_page(page);
    });
    tell!(app, window, Overview, on_decide, |admin, share, allow| admin.decide(&share, allow));
    on!(app, window, Overview, on_disconnect, |app, w, share| {
        app.with_pin(w, false, move |app, _window| {
            let (admin, pin) = (app.admin.clone(), app.pin());
            app.run(async move { admin.disconnect_guest(&pin, &share).await });
        })
    });
    on!(app, window, Overview, on_restart_streamer, |app, w| {
        let admin = app.admin.clone();
        let busy = app.snapshot().is_some_and(|s| s.active);
        if busy {
            app.ask(w, tr!("Restart streaming?").into(), tr!("Somebody is connected and will be cut off for a moment."), tr!("Restart"), async move { admin.restart_streamer().await });
        } else {
            app.run(async move { admin.restart_streamer().await });
        }
    });
}

fn system(app: &Arc<App>, window: &AgentWindow) {
    on!(app, window, System, on_act, |app, w, key| {
        let admin = app.admin.clone();
        if key == "usb" {
            return app.offer(
                w,
                tr!("Turn on USB passthrough?").into(),
                tr!("A separate, closed-source part of USBridge does this. It is downloaded now and stays off until you agree. Every USB device passes through for free, except pen tablets, which need Pro."),
                tr!("Turn on"),
                async move { admin.enable_usb().await },
            );
        }
        let off = app.snapshot().and_then(|s| s.slow.awdl_off);
        app.run(async move {
            match key.as_str() {
                "driver" => admin.install_usb_driver().await,
                "attach" => admin.grant_usb().await,
                "kms" => admin.request_direct_capture().await.map(drop),
                "awdl" => admin.set_awdl_off(!off.unwrap_or_default()).await,
                permission => admin.request_permission(permission).await.map(drop),
            }
        })
    });
}

fn account(app: &Arc<App>, window: &AgentWindow) {
    on!(app, window, Account, on_sign_in, |app, _w| {
        let admin = app.admin.clone();
        visit(app, async move { admin.sign_in().await })
    });
    on!(app, window, Account, on_buy, |app, _w, tier| {
        let admin = app.admin.clone();
        visit(app, async move { admin.buy(&tier).await })
    });
    tell!(app, window, Account, on_cancel, |admin| admin.cancel_sign_in());
    tell!(app, window, Account, on_stop_buying, |admin| admin.cancel_purchase());
    tell!(app, window, Account, on_refresh, |admin| admin.refresh_licenses());
    on!(app, window, Account, on_sign_out, |app, w| {
        let admin = app.admin.clone();
        app.ask(w, tr!("Log out?").into(), tr!("The plan of this computer stays as it is."), tr!("Log out"), async move { admin.sign_out().await })
    });
    on!(app, window, Account, on_forget, |app, w| {
        let admin = app.admin.clone();
        app.ask(w, tr!("Forget the license here?").into(), tr!("This computer goes back to the free plan. A subscription goes on: cancel it in the License Manager."), tr!("Forget"), async move { admin.forget_license().await })
    });
    on!(app, window, Account, on_move_license, |app, w, license| {
        let admin = app.admin.clone();
        app.offer(w, tr!("Use this license here?").into(), tr!("The computer that has it now goes back to the free plan."), tr!("Move here"), async move { admin.move_license(&license).await })
    });
}
