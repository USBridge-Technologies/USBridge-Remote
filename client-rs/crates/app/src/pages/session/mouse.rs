//! The mouse and fingers over the picture, and its capture.

use std::{cell::RefCell, sync::Arc};

use slint::ComponentHandle;
use usbridge_rt::Instant;
use usbridge_stream::video::Input;

use super::cursors::show_cursors;
use crate::{
    app::App,
    pages::on,
    platform::{MouseCapture, window_handle},
    session::touch::{Finger, Touch},
    ui::{AppWindow, Session, TouchPhase},
};

/// A click of the wheel is 60 logical pixels for the toolkit, 120 for a host.
const WHEEL: f32 = 2.0;

thread_local! {
    /// Belongs to the UI thread, as the system wants.
    static CAPTURE: RefCell<Option<MouseCapture>> = RefCell::default();
    static TOUCH: RefCell<Touch> = RefCell::default();
}

pub fn is_captured() -> bool {
    CAPTURE.with_borrow(Option::is_some)
}

/// The window is about to go, and takes the picture with it.
#[cfg(target_os = "linux")]
pub fn forget_capture() {
    CAPTURE.take();
}

pub fn release_mouse(app: &App, window: &AppWindow) {
    if CAPTURE.take().is_some() {
        window.global::<Session>().set_mouse_captured(false);
        if let Some(media) = app.remote.media() {
            media.set_relative(false);
            show_cursors(app, window, &media, true);
        }
    }
}

pub(super) fn toggle_capture(app: &Arc<App>, window: &AppWindow) {
    if is_captured() {
        return release_mouse(app, window);
    }
    let (Some(media), Some(handle)) = (app.remote.media(), window_handle(window)) else { return };
    let to = Arc::downgrade(&media);
    #[cfg(target_arch = "wasm32")]
    let me = app.me();
    let capture = MouseCapture::start(handle, move |event| {
        #[cfg(target_arch = "wasm32")]
        if let (usbridge_stream::input::MouseEvent::Lost, Some(app)) = (event, me.upgrade()) {
            return app.on_ui(|app, window| release_mouse(app, window));
        }
        if let Some(media) = to.upgrade() {
            media.captured(event);
        }
    });
    if capture.is_none() {
        return app.notify("The mouse could not be captured.");
    }
    media.set_relative(true);
    CAPTURE.set(capture);
    show_cursors(app, window, &media, true);
    window.global::<Session>().set_mouse_captured(true);
    app.notify("Mouse captured. Ctrl+Alt+Shift+Z releases it.");
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_toggle_capture, |app, w| toggle_capture(app, w));
    on!(app, window, Session, on_touch, |app, w, finger, x, y| {
        if let Some(media) = app.remote.media() {
            let finger = match finger {
                TouchPhase::Down => Finger::Down,
                TouchPhase::Moved => Finger::Moved,
                TouchPhase::Up => Finger::Up,
                TouchPhase::Lost => Finger::Lost,
            };
            let scale = w.window().scale_factor();
            for input in TOUCH.with_borrow_mut(|t| t.act(finger, (x, y), Instant::now())) {
                media.touch(input.scaled(scale));
            }
        }
    });
    on!(app, window, Session, on_point, |app, w, phase, button, x, y| {
        if let Some(media) = app.remote.media() {
            let scale = w.window().scale_factor();
            let (x, y) = ((x * scale).round() as i32, (y * scale).round() as i32);
            media.pointer(match phase {
                TouchPhase::Down => Input::Pressed { x, y, button },
                TouchPhase::Moved => Input::Moved { x, y },
                TouchPhase::Up | TouchPhase::Lost => Input::Released { x, y, button },
            });
        }
    });
    on!(app, window, Session, on_wheel, |app, _w, right, up| {
        if let Some(media) = app.remote.media() {
            media.wheel((up * WHEEL).round() as i32, (right * WHEEL).round() as i32);
        }
    });
}
