//! The streamers, their settings and apps.

use slint::{ComponentHandle, SharedString};

use super::{account::plan, parts::{list, row, sentence}};
use crate::{snapshot::Snapshot, ui::{self, AgentWindow, Row, Sign, Streamer}, words::tr};

pub const POWER_MODES: [&str; 5] = ["max", "consistent", "adaptive", "optimal", "driver"];

fn capture_name(mode: &str) -> SharedString {
    match mode {
        "" => tr!("Capture: automatic").into(),
        "kms" => tr!("Capture: {}", "KMS").into(),
        "kwin" => tr!("Capture: {}", "KWin").into(),
        "portal" => tr!("Capture: portal").into(),
        "x11" => tr!("Capture: {}", "X11").into(),
        other => tr!("Capture: {}", other).into(),
    }
}

fn streamers(s: &Snapshot) -> Vec<Streamer> {
    let e = &s.entitlement;
    let own_tag = plan(&e.tier);
    // Name, note, tag, version, offered, installed, busy, updatable.
    let of = |key: &str, name: &str, note: &str, tag: &str, version: &str, installed: bool, busy: bool, updatable: bool| {
        let capture = s.slow.captures.get(key);
        Streamer {
            key: key.into(),
            name: name.into(),
            note: note.into(),
            tag: tag.into(),
            version: version.into(),
            active: e.active_backend == key,
            installed,
            busy,
            updatable,
            test: s.slow.test_channels.get(key).copied().unwrap_or_default(),
            captures: list(capture.iter().flat_map(|c| &c.choices).map(|c| capture_name(c))),
            capture: capture.and_then(|c| c.choices.iter().position(|m| *m == c.mode)).map_or(-1, |i| i as i32),
        }
    };
    let mut rows = vec![
        of("rustshine", tr!("USBridge Streamer"), tr!("Has the web client, virtual displays and the login screen."), own_tag, &e.rustshine_version, e.rustshine_staged, e.rustshine_update_in_progress, e.rustshine_staged),
        of("sunshine", "Sunshine", tr!("The well-known open streamer. Works with Moonlight."), tr!("Open source"), &e.sunshine_version, e.active_backend == "sunshine" || !e.sunshine_version.is_empty() || !e.sunshine_updatable, e.sunshine_update_in_progress, e.sunshine_updatable),
    ];
    if e.vibepollo_available {
        rows.push(of("vibepollo", "Vibepollo", tr!("A Sunshine with virtual displays and frame pacing."), tr!("Open source"), &e.vibepollo_version, e.vibepollo_staged, e.vibepollo_update_in_progress, e.vibepollo_staged));
    }
    if e.rubylight_available {
        rows.push(of("rubylight", "Rubylight", tr!("A Sunshine made for Windows games."), tr!("Open source"), &e.rubylight_version, e.rubylight_staged, e.rubylight_update_in_progress, e.rubylight_staged));
    }
    if e.punktfunk_available {
        rows.push(of("punktfunk", "Punktfunk", tr!("Takes the picture from the desktop itself. Cannot show the login screen."), tr!("Open source"), &e.punktfunk_version, e.punktfunk_staged || e.active_backend == "punktfunk", e.punktfunk_update_in_progress, e.punktfunk_staged));
    }
    rows
}

pub(super) fn streaming(window: &AgentWindow, s: &Snapshot) {
    let (page, e) = (window.global::<ui::Streaming>(), &s.entitlement);
    page.set_streamers(list(streamers(s)));
    page.set_work(if e.download_in_progress { tr!("Downloading {}…", e.download_name) } else { String::new() }.into());
    page.set_progress(100.0 * e.progress as f32);
    page.set_trouble(sentence(&e.last_error));
    page.set_update(e.rustshine_available_version.as_str().into());
    page.set_offered(e.rustshine_update_offer);
    page.set_own(e.active_backend == "rustshine");
    page.set_webrtc(e.webrtc_enabled);
    page.set_webtransport(e.webtransport_enabled);
    page.set_auto_update(s.slow.auto_update);
    page.set_gpus(list(s.slow.gpus.iter().map(|gpu| {
        let screens = if gpu.monitors.is_empty() { tr!("No displays").into() } else { gpu.monitors.join(", ") };
        Row { tag: if gpu.streaming { tr!("streaming") } else { "" }.into(), ..row("", gpu.name.as_str(), screens, if gpu.streaming { Sign::Good } else { Sign::Off }) }
    })));
    page.set_nvidia(s.slow.power_mode.is_some());
    page.set_power(POWER_MODES.iter().position(|m| Some(*m) == s.slow.power_mode.as_deref()).unwrap_or(0) as i32);
    page.set_two_pass(s.slow.two_pass);
}

pub(super) fn apps(window: &AgentWindow, s: &Snapshot) {
    window.global::<ui::Apps>().set_rows(list(s.slow.apps.iter().enumerate().map(|(i, app)| {
        let command = [Some(&app.cmd), app.detached.first()].into_iter().flatten().find(|c| !c.is_empty());
        row(&i.to_string(), app.name.as_str(), command.map_or(tr!("Shows the desktop"), String::as_str), Sign::Off)
    })));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_streamer_is_not_called_installed() {
        let mut s = Snapshot::default();
        s.entitlement.sunshine_updatable = true;
        s.entitlement.active_backend = "rustshine".into();
        let rows = streamers(&s);
        assert_eq!(rows.len(), 2, "only what this computer can run");
        assert!(rows[0].active && !rows[0].installed && !rows[1].installed);
    }
}
