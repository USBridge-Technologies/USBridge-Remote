//! How large everything in the window is, on top of what the system asks for.

use std::{io, sync::atomic::{AtomicUsize, Ordering::Relaxed}};

use slint::{PhysicalSize, Window, platform::WindowEvent as Event, winit_030::{WinitWindowAccessor, winit::{event::WindowEvent, window::Window as Real}}};

use crate::kept;

/// In percent.
pub const SCALES: [u32; 4] = [100, 125, 150, 175];

static SCALE: AtomicUsize = AtomicUsize::new(0);

pub fn scale() -> usize {
    SCALE.load(Relaxed)
}

/// As chosen last time.
pub fn start() {
    let kept = kept::get("scale");
    SCALE.store(SCALES.iter().position(|s| kept == *s).unwrap_or(0), Relaxed);
}

pub fn choose(scale: usize, window: &Window) -> io::Result<()> {
    let scale = scale.min(SCALES.len() - 1);
    SCALE.store(scale, Relaxed);
    follow(window);
    kept::set("scale", SCALES[scale])
}

fn scaled(system: f64) -> f32 {
    system as f32 * SCALES[scale()] as f32 / 100.0
}

/// A size at which everything is seen at once.
const ENOUGH: (f32, f32) = (1080.0, 720.0);

/// The window grows until it shows what it showed before, but not beyond what
/// is enough, nor beyond the screen. It never shrinks.
fn grown(size: PhysicalSize, old: f32, new: f32, screen: Option<PhysicalSize>) -> PhysicalSize {
    let one = |size: u32, enough: f32, screen: Option<u32>| {
        let shown = (size as f32 / old).min(enough) * new;
        size.max(shown.min(screen.map_or(f32::MAX, |s| s as f32 * 0.9)).round() as u32)
    };
    PhysicalSize::new(one(size.width, ENOUGH.0, screen.map(|s| s.width)), one(size.height, ENOUGH.1, screen.map(|s| s.height)))
}

fn apply(window: &Window, factor: f32) {
    window.dispatch_event(Event::ScaleFactorChanged { scale_factor: factor });
    // As many pixels now hold less, or more.
    window.dispatch_event(Event::Resized { size: window.size().to_logical(factor) });
    window.request_redraw();
}

fn follow(window: &Window) {
    let look = |real: &Real| {
        let screen = real.current_monitor().map(|m| m.size()).map(|s| PhysicalSize::new(s.width, s.height));
        (real.scale_factor(), screen, real.is_maximized() || real.fullscreen().is_some())
    };
    let Some((system, screen, full)) = window.with_winit_window(look) else { return };
    let (old, new) = (window.scale_factor(), scaled(system));
    if (old - new).abs() < 0.001 {
        return;
    }
    apply(window, new);
    let (size, grown) = (window.size(), grown(window.size(), old, new, screen));
    if !full && grown != size {
        window.set_size(grown);
    }
}

/// Windows may bring a window back with nothing but its frame, such as after a
/// monitor was taken away. Slint still knows the last size.
fn mend(window: &Window) {
    window.with_winit_window(|real| {
        let now = real.inner_size();
        if (now.width == 0 || now.height == 0) && real.is_visible() == Some(true) && real.is_minimized() == Some(false) {
            let size = window.size();
            let _ = real.request_inner_size(slint::winit_030::winit::dpi::PhysicalSize::new(size.width, size.height));
        }
    });
}

/// For every event of the window. Tells if Slint must not hear of it.
pub fn hear(window: &Window, event: &WindowEvent) -> bool {
    match event {
        // Slint would take the size of the system as it is.
        WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
            apply(window, scaled(*scale_factor));
            true
        }
        // A new window starts with that size, too.
        _ => {
            follow(window);
            mend(window);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_grows_as_far_as_it_has_to() {
        let size = PhysicalSize::new;
        let screen = Some(size(1920, 1080));
        assert_eq!(grown(size(1000, 700), 1.0, 1.5, Some(size(3840, 2160))), size(1500, 1050));
        assert_eq!(grown(size(1000, 700), 1.0, 1.5, screen), size(1500, 972), "the screen ends there");
        assert_eq!(grown(size(1500, 972), 1.5, 1.0, screen), size(1500, 972));
        assert_eq!(grown(size(1900, 1000), 1.0, 1.25, screen), size(1900, 1000), "it is large enough");
        assert_eq!(grown(size(1000, 700), 2.0, 2.5, None), size(1250, 875));
    }
}
