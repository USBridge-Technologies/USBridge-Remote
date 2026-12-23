use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_agent_admin::Error;

use super::{on, tell, visit};
use crate::{app::App, ui::{AgentWindow, Dialog, Network, Shell}, words::tr};

fn port(text: &str) -> Result<u16, Error> {
    text.trim().parse().ok().filter(|p| *p != 0).ok_or_else(|| Error::Refused(tr!("A port is a number from 1 to 65535.").into()))
}

fn edit(app: &App, window: &AgentWindow, dialog: Dialog, host: &str, port: u16) {
    let page = window.global::<Network>();
    page.set_host(host.into());
    page.set_port(port.to_string().into());
    app.open(window, dialog);
}

fn save(app: &Arc<App>, window: &AgentWindow) {
    let page = window.global::<Network>();
    let (host, text, dialog) = (page.get_host().trim().to_owned(), page.get_port(), window.global::<Shell>().get_dialog());
    let (admin, https) = (app.admin.clone(), page.get_https());
    let work = async move {
        let port = port(&text)?;
        match dialog {
            Dialog::Address => admin.listen_on(&host, port).await,
            Dialog::Https => admin.set_https(port, https).await,
            Dialog::Streamer => admin.set_streamer_port(port).await,
            _ => admin.set_stream_address(&host, port).await,
        }
    };
    app.run_dialog(window, work, |_, _, _| {});
}

pub fn bind(app: &Arc<App>, window: &AgentWindow) {
    on!(app, window, Network, on_edit_address, |app, w| if let Some(s) = app.snapshot() {
        edit(app, w, Dialog::Address, &s.config.listen_host, s.config.http_port);
    });
    on!(app, window, Network, on_edit_https, |app, w| if let Some(s) = app.snapshot() {
        edit(app, w, Dialog::Https, "", s.config.tls_port);
    });
    on!(app, window, Network, on_edit_streamer, |app, w| if let Some(s) = app.snapshot() {
        edit(app, w, Dialog::Streamer, "", s.config.sunshine_port);
    });
    on!(app, window, Network, on_edit_stream_address, |app, w| if let Some(s) = app.snapshot() {
        // The stream's port is one below the one of its web page.
        edit(app, w, Dialog::StreamAddress, &s.slow.stream_host, s.config.sunshine_port.saturating_sub(1));
    });
    on!(app, window, Network, on_save, |app, w| save(app, w));
    on!(app, window, Network, on_set_https, |app, _w, on| if let Some(s) = app.snapshot() {
        let (admin, port) = (app.admin.clone(), s.config.tls_port);
        app.run(async move { admin.set_https(port, on).await.map(drop) });
    });
    tell!(app, window, Network, on_retry_certificate, |admin| admin.retry_certificate());
    on!(app, window, Network, on_set_tailscale, |app, w, on| {
        let admin = app.admin.clone();
        if on {
            w.global::<Network>().set_tailscale_busy(true);
            let me = app.clone();
            visit(app, async move {
                let page = admin.tailscale_sign_in().await;
                me.on_ui(|_, window| window.global::<Network>().set_tailscale_busy(false));
                page
            });
        } else {
            app.ask(w, tr!("Sign out of Tailscale?").into(), tr!("Only the local network will reach this computer. Somebody connected through Tailscale, you included, is cut off."), tr!("Sign out"), async move { admin.tailscale_sign_out().await });
        }
    });
    on!(app, window, Network, on_save_control_server, |app, w| {
        let (admin, url, me) = (app.admin.clone(), w.global::<Network>().get_control_server().trim().to_owned(), app.clone());
        app.run(async move {
            admin.set_control_server(&url).await?;
            me.notify(tr!("Saved. Sign in to Tailscale again."));
            Ok(())
        });
    });
}

#[cfg(test)]
mod tests {
    use super::port;

    #[test]
    fn only_real_ports_pass() {
        assert_eq!(port(" 8080 ").ok(), Some(8080));
        assert!(["0", "65536", "-1", "http", ""].iter().all(|p| port(p).is_err()));
    }
}
