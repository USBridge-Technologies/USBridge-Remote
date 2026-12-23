use std::sync::Arc;

use slint::ComponentHandle;

use super::{on, tell};
use crate::{app::App, show::POWER_MODES, ui::{AgentWindow, Streaming}, words::tr};

fn choose(app: &Arc<App>, window: &AgentWindow, kind: String) {
    let Some(snapshot) = app.snapshot() else { return };
    let admin = app.admin.clone();
    let kind_is_own = kind == "rustshine";
    let work = async move { admin.choose_streamer(&kind).await };
    if window.global::<Streaming>().get_work() != "" {
        return app.notify(tr!("Wait for the download first."));
    }
    // The dialog closes at once: a download shows its progress on the page.
    let (me, install) = (app.clone(), kind_is_own && !snapshot.entitlement.rustshine_staged);
    let later = async move {
        me.run(work);
        Ok(())
    };
    if install {
        app.offer(window, tr!("Install the USBridge Streamer?").into(), tr!("It is a separate, closed-source part, unlike Sunshine and the rest of this agent. It is downloaded and then takes over."), tr!("Install"), later);
    } else if snapshot.active {
        app.ask(window, tr!("Change the streamer now?").into(), tr!("Somebody is connected and will be cut off."), tr!("Change"), later);
    } else {
        app.run(later);
    }
}

pub fn bind(app: &Arc<App>, window: &AgentWindow) {
    on!(app, window, Streaming, on_choose, |app, w, kind| choose(app, w, kind.into()));
    tell!(app, window, Streaming, on_check, |admin, kind| admin.check_streamer_update(&kind));
    tell!(app, window, Streaming, on_set_test, |admin, kind, test| admin.set_streamer_test_channel(&kind, test));
    on!(app, window, Streaming, on_set_capture, |app, _w, kind, index| {
        let mode = app.snapshot().and_then(|s| s.slow.captures.get(kind.as_str())?.choices.get(index as usize).cloned());
        if let Some(mode) = mode {
            let admin = app.admin.clone();
            app.run(async move { admin.set_capture(&kind, &mode).await });
        }
    });
    tell!(app, window, Streaming, on_set_webrtc, |admin, on| admin.set_webrtc(on));
    tell!(app, window, Streaming, on_set_webtransport, |admin, on| admin.set_webtransport(on));
    tell!(app, window, Streaming, on_set_auto_update, |admin, on| admin.set_streamer_auto_update(on));
    on!(app, window, Streaming, on_skip_update, |app, _w| {
        if let Some(s) = app.snapshot() {
            let admin = app.admin.clone();
            app.run(async move { admin.skip_streamer_update(&s.entitlement.rustshine_available_version).await });
        }
    });
    tell!(app, window, Streaming, on_set_power, |admin, index| admin.set_power_mode(POWER_MODES[index.clamp(0, 4) as usize]));
    tell!(app, window, Streaming, on_set_two_pass, |admin, on| admin.set_two_pass(on));
}
