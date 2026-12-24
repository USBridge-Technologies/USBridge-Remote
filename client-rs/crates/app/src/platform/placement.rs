//! The window opens where it was closed.

use std::{cell::RefCell, sync::Arc, time::Duration};

use slint::{ComponentHandle, LogicalSize, PhysicalPosition, Timer, TimerMode, winit_030::{WinitWindowAccessor, winit::{monitor::MonitorHandle, window::Window}}};
use usbridge_core::settings::WindowPlace;

use crate::{app::App, ui::AppWindow};

/// Moving a window tells of every pixel.
const SETTLED: Duration = Duration::from_millis(400);
const FIRST: (u32, u32) = (1280, 800);
/// The part of a window it can be moved by.
const TITLE: i32 = 16;

thread_local! {
    static SAVE: RefCell<Timer> = RefCell::default();
}

/// A monitor's part of the desktop.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    scale: f64,
}

impl Area {
    fn of(monitor: &MonitorHandle) -> Self {
        let (at, size) = (monitor.position(), monitor.size());
        Self { x: at.x, y: at.y, width: size.width, height: size.height, scale: monitor.scale_factor() }
    }

    fn has(&self, place: &WindowPlace) -> bool {
        let half = (f64::from(place.width) * self.scale / 2.0) as i32;
        let inside = |at: i32, from: i32, length: u32| at >= from && at < from.saturating_add_unsigned(length);
        inside(place.x.saturating_add(half), self.x, self.width) && inside(place.y.saturating_add(TITLE), self.y, self.height)
    }

    /// In its middle, and no larger than it.
    fn middle(&self, width: u32, height: u32) -> WindowPlace {
        let fit = |wanted: u32, all: u32| wanted.min((f64::from(all) / self.scale * 0.9) as u32);
        let (width, height) = (fit(width, self.width), fit(height, self.height));
        let margin = |all: u32, own: u32| ((f64::from(all) - f64::from(own) * self.scale) / 2.0) as i32;
        WindowPlace { x: self.x + margin(self.width, width), y: self.y + margin(self.height, height), width, height, maximized: false }
    }
}

fn put(window: &AppWindow, place: &WindowPlace) {
    window.window().set_size(LogicalSize::new(place.width as f32, place.height as f32));
    window.window().set_position(PhysicalPosition::new(place.x, place.y));
}

/// Before the window is shown. The first time it is as large as the screen.
pub fn open(app: &Arc<App>, window: &AppWindow) {
    let saved = app.settings().window.filter(|p| p.width > 0 && p.height > 0);
    if let Some(place) = saved {
        put(window, &place);
        window.window().set_maximized(place.maximized);
    }
    let weak = window.as_weak();
    // Which monitors there are is known only once it is there.
    let check = slint::spawn_local(async move {
        let Some(window) = weak.upgrade() else { return };
        let Ok(shown) = window.window().winit_window().await else { return };
        if saved.is_some_and(|place| shown.available_monitors().any(|m| Area::of(&m).has(&place))) {
            return;
        }
        let Some(monitor) = shown.primary_monitor().or_else(|| shown.current_monitor()) else { return };
        let (width, height) = saved.map_or(FIRST, |p| (p.width, p.height));
        let maximized = saved.is_none_or(|p| p.maximized);
        // One that fills the screen has no place of its own to change.
        window.window().set_maximized(false);
        put(&window, &Area::of(&monitor).middle(width, height));
        window.window().set_maximized(maximized);
    });
    if let Err(error) = check {
        tracing::warn!(target: "window", %error, "could not check where the window is");
    }
}

/// Where it is now. One that fills the screen keeps the place it goes back to.
fn look(window: &Window, before: Option<WindowPlace>) -> Option<WindowPlace> {
    if window.is_minimized() == Some(true) || window.fullscreen().is_some() {
        return None;
    }
    if window.is_maximized() {
        let area = Area::of(&window.current_monitor()?);
        let place = before.filter(|p| area.has(p)).unwrap_or_else(|| {
            let (width, height) = before.map_or(FIRST, |p| (p.width, p.height));
            area.middle(width, height)
        });
        return Some(WindowPlace { maximized: true, ..place });
    }
    let size = window.inner_size().to_logical::<u32>(window.scale_factor());
    // Wayland does not tell.
    let at = window.outer_position().unwrap_or_default();
    (size.width > 0 && size.height > 0).then_some(WindowPlace { x: at.x, y: at.y, width: size.width, height: size.height, maximized: false })
}

fn save(app: &App, window: &AppWindow) {
    let before = app.settings().window;
    let place = window.window().with_winit_window(|w| look(w, before)).flatten();
    if place.is_some() && place != before {
        app.change_settings(|s| s.window = place);
    }
}

/// Remembers it, once it has come to rest or at once.
pub fn changed(app: &Arc<App>, window: &AppWindow, now: bool) {
    if now {
        return save(app, window);
    }
    let (app, window) = (app.me(), window.as_weak());
    SAVE.with_borrow(|timer| timer.start(TimerMode::SingleShot, SETTLED, move || {
        if let (Some(app), Some(window)) = (app.upgrade(), window.upgrade()) {
            save(&app, &window);
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Area = Area { x: -1920, y: 0, width: 1920, height: 1080, scale: 1.0 };
    const MAIN: Area = Area { x: 0, y: 0, width: 2560, height: 1600, scale: 2.0 };

    #[test]
    fn a_window_belongs_to_the_monitor_its_title_is_on() {
        let place = WindowPlace { x: -1500, y: 100, width: 1000, height: 700, maximized: false };
        assert!(LEFT.has(&place) && !MAIN.has(&place));
        assert!(!LEFT.has(&WindowPlace { y: -400, ..place }), "nothing to move it by");
        assert!(!LEFT.has(&WindowPlace { x: 9000, ..place }) && !MAIN.has(&WindowPlace { x: 9000, ..place }), "that monitor is gone");
    }

    #[test]
    fn the_middle_of_a_monitor_has_room_for_it() {
        assert_eq!(LEFT.middle(1280, 800), WindowPlace { x: -1600, y: 140, width: 1280, height: 800, maximized: false });
        let small = MAIN.middle(1280, 800);
        assert_eq!((small.width, small.height, small.x, small.y), (1152, 720, 128, 80));
        assert!(MAIN.has(&small));
    }
}
