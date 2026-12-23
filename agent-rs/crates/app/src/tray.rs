//! The icon beside the clock: how the agent is doing, without its window.

use std::sync::Arc;

use slint::{Color, ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};

use crate::{app::App, pages, show, snapshot::Snapshot, ui::{AgentTray, AgentWindow, Page, Shell, Sign}, words::tr};

/// Nobody can say more in one glance.
#[derive(Debug, PartialEq)]
struct Glance {
    status: String,
    details: String,
    sign: Sign,
}

fn glance(snapshot: Option<&Snapshot>) -> Glance {
    let Some(s) = snapshot else { return Glance { status: tr!("USBridge Agent is not running").into(), details: String::new(), sign: Sign::Bad } };
    let (now, sign) = if s.active {
        (tr!("streaming"), Sign::Good)
    } else if show::needs_attention(s) {
        (tr!("something is not allowed"), Sign::Attention)
    } else {
        (tr!("waiting for clients"), Sign::Off)
    };
    let (lan, tailscale) = s.addresses();
    let address = if lan.is_empty() { tailscale } else { lan };
    Glance { status: tr!("USBridge Agent: {}", now), details: [s.streamer.clone(), address].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · "), sign }
}

/// With a dot in its lower right corner.
fn dotted(plain: &SharedPixelBuffer<Rgba8Pixel>, dot: Color) -> SharedPixelBuffer<Rgba8Pixel> {
    let mut icon = plain.clone();
    let (width, height) = (icon.width() as usize, icon.height() as usize);
    let radius = (width.min(height) / 4).max(2);
    let away = |at: usize, end: usize| at.abs_diff(end - radius - 1);
    for (n, pixel) in icon.make_mut_slice().iter_mut().enumerate() {
        if away(n % width, width).pow(2) + away(n / width, height).pow(2) <= radius * radius {
            *pixel = Rgba8Pixel::new(dot.red(), dot.green(), dot.blue(), 255);
        }
    }
    icon
}

/// Brings the window to the front, wherever it is.
pub fn open(window: &AgentWindow) {
    let shown = window.window();
    shown.set_minimized(true);
    if let Err(error) = window.show() {
        tracing::warn!(target: "agent", %error, "the window does not open");
    }
    shown.set_minimized(false);
}

pub(crate) fn update(app: &App, snapshot: Option<&Snapshot>) {
    let Some(tray) = app.tray() else { return };
    let now = glance(snapshot);
    let before = tray.get_status();
    tray.set_connected(snapshot.is_some());
    tray.set_details(now.details.into());
    if before == now.status {
        return;
    }
    tray.set_status(now.status.into());
    let dot = match now.sign {
        Sign::Off => None,
        Sign::Good => Some(tray.get_good()),
        Sign::Attention | Sign::Bad => Some(tray.get_attention()),
    };
    let plain = tray.get_plain();
    tray.set_shown(dot.zip(plain.to_rgba8()).map_or(plain, |(dot, icon)| Image::from_rgba8(dotted(&icon, dot))));
}

pub fn bind(app: &Arc<App>, window: &AgentWindow, tray: &AgentTray) {
    app.set_tray(tray);
    let on = |act: fn(&Arc<App>, &AgentWindow)| {
        let (app, window) = (app.clone(), window.as_weak());
        move || if let Some(window) = window.upgrade() { act(&app, &window) }
    };
    tray.on_open(on(|_, window| open(window)));
    tray.on_restart_streamer(on(|app, _| {
        let admin = app.admin.clone();
        app.run(async move { admin.restart_streamer().await });
    }));
    tray.on_look_for_updates(on(|app, window| {
        open(window);
        window.global::<Shell>().set_page(Page::Settings);
        pages::look_for_updates(app, window);
    }));
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
    let app_ = app.clone();
    tray.on_set_autostart(move |on| pages::set_autostart(&app_, on));
    update(app, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glance_is_enough() {
        assert_eq!(glance(None).sign, Sign::Bad);
        let mut s = Snapshot { streamer: "Sunshine".into(), ..Default::default() };
        s.permissions.input = true;
        s.permissions.screen = true;
        assert_eq!((glance(Some(&s)).sign, glance(Some(&s)).details.starts_with("Sunshine")), (Sign::Off, true));
        s.permissions.screen = false;
        assert_eq!(glance(Some(&s)).sign, Sign::Attention);
        s.active = true;
        assert_eq!(glance(Some(&s)).status, "USBridge Agent: streaming");
    }

    #[test]
    fn the_dot_is_in_its_corner() {
        let icon = dotted(&SharedPixelBuffer::new(16, 16), Color::from_rgb_u8(1, 2, 3));
        let at = |x: usize, y: usize| icon.as_slice()[y * 16 + x];
        assert_eq!((at(11, 11), at(0, 0).a, at(15, 15).a), (Rgba8Pixel::new(1, 2, 3, 255), 0, 0));
    }
}
