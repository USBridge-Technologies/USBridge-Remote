//! Keys and the window of winit, on the desktop and on iPhones and iPads.

use slint::{ComponentHandle, winit_030::{EventResult, WinitWindowAccessor, winit::{event::{ElementState, TouchPhase, WindowEvent as Event}, keyboard::{Key, KeyCode, PhysicalKey}}}};
#[cfg(not(target_arch = "wasm32"))]
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(target_os = "linux")]
use slint::winit_030::winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use usbridge_core::game::Phase;
use usbridge_stream::Window;

use super::{WindowEvent, shortcuts};
use crate::ui::AppWindow;

/// The system's handle of the window.
#[cfg(not(any(target_os = "linux", target_arch = "wasm32")))]
pub fn window_handle(window: &AppWindow) -> Option<Window> {
    window.window().with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get().cast_unsigned()),
        RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr() as usize),
        RawWindowHandle::UiKit(handle) => Some(handle.ui_view.as_ptr() as usize),
        _ => None,
    })?
}

/// The system's handle of the window.
#[cfg(target_os = "linux")]
pub fn window_handle(window: &AppWindow) -> Option<Window> {
    window.window().with_winit_window(|w| match (w.display_handle().ok()?.as_raw(), w.window_handle().ok()?.as_raw()) {
        (RawDisplayHandle::Xlib(display), RawWindowHandle::Xlib(handle)) => Some(Window::X11 { display: display.display?.as_ptr() as usize, window: handle.window as usize }),
        (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(handle)) => Some(Window::Wayland { display: display.display.as_ptr() as usize, surface: handle.surface.as_ptr() as usize }),
        _ => None,
    })?
}

/// A page has one window, which needs no handle.
#[cfg(target_arch = "wasm32")]
pub fn window_handle(_: &AppWindow) -> Option<Window> {
    Some(0)
}

/// Keys go by their place, as the host applies its own layout.
fn virtual_key(code: KeyCode) -> Option<u8> {
    use KeyCode::*;
    Some(match code {
        Backspace => 0x08, Tab => 0x09, Enter => 0x0D, Pause => 0x13, CapsLock => 0x14, KanaMode => 0x15, Escape => 0x1B,
        Convert => 0x1C, NonConvert => 0x1D, Space => 0x20, PageUp => 0x21, PageDown => 0x22, End => 0x23, Home => 0x24,
        ArrowLeft => 0x25, ArrowUp => 0x26, ArrowRight => 0x27, ArrowDown => 0x28, PrintScreen => 0x2C, Insert => 0x2D, Delete => 0x2E,
        Digit0 => b'0', Digit1 => b'1', Digit2 => b'2', Digit3 => b'3', Digit4 => b'4', Digit5 => b'5', Digit6 => b'6', Digit7 => b'7', Digit8 => b'8', Digit9 => b'9',
        KeyA => b'A', KeyB => b'B', KeyC => b'C', KeyD => b'D', KeyE => b'E', KeyF => b'F', KeyG => b'G', KeyH => b'H', KeyI => b'I',
        KeyJ => b'J', KeyK => b'K', KeyL => b'L', KeyM => b'M', KeyN => b'N', KeyO => b'O', KeyP => b'P', KeyQ => b'Q', KeyR => b'R',
        KeyS => b'S', KeyT => b'T', KeyU => b'U', KeyV => b'V', KeyW => b'W', KeyX => b'X', KeyY => b'Y', KeyZ => b'Z',
        SuperLeft => 0x5B, SuperRight => 0x5C, ContextMenu => 0x5D,
        Numpad0 => 0x60, Numpad1 => 0x61, Numpad2 => 0x62, Numpad3 => 0x63, Numpad4 => 0x64,
        Numpad5 => 0x65, Numpad6 => 0x66, Numpad7 => 0x67, Numpad8 => 0x68, Numpad9 => 0x69,
        NumpadMultiply => 0x6A, NumpadAdd => 0x6B, NumpadSubtract => 0x6D, NumpadDecimal => 0x6E, NumpadDivide => 0x6F, NumpadEnter => 0x0D,
        F1 => 0x70, F2 => 0x71, F3 => 0x72, F4 => 0x73, F5 => 0x74, F6 => 0x75, F7 => 0x76, F8 => 0x77, F9 => 0x78, F10 => 0x79, F11 => 0x7A, F12 => 0x7B,
        F13 => 0x7C, F14 => 0x7D, F15 => 0x7E, F16 => 0x7F, F17 => 0x80, F18 => 0x81, F19 => 0x82, F20 => 0x83, F21 => 0x84, F22 => 0x85, F23 => 0x86, F24 => 0x87,
        NumLock => 0x90, ScrollLock => 0x91,
        ShiftLeft => 0xA0, ShiftRight => 0xA1, ControlLeft => 0xA2, ControlRight => 0xA3, AltLeft => 0xA4, AltRight => 0xA5,
        AudioVolumeMute => 0xAD, AudioVolumeDown => 0xAE, AudioVolumeUp => 0xAF, MediaTrackNext => 0xB0, MediaTrackPrevious => 0xB1, MediaStop => 0xB2, MediaPlayPause => 0xB3,
        Semicolon => 0xBA, Equal => 0xBB, Comma => 0xBC, Minus => 0xBD, Period => 0xBE, Slash => 0xBF, Backquote => 0xC0,
        BracketLeft => 0xDB, Backslash => 0xDC, BracketRight => 0xDD, Quote => 0xDE, IntlBackslash => 0xE2,
        _ => return None,
    })
}

/// `listener` returns whether the UI toolkit is to be kept from the event.
pub fn on_window_event(window: &AppWindow, listener: impl Fn(WindowEvent) -> bool + 'static) {
    window.window().on_winit_window_event(move |window, raw| {
        let event = match raw {
            Event::KeyboardInput { event, is_synthetic: false, .. } => {
                let key = if let PhysicalKey::Code(code) = event.physical_key { virtual_key(code) } else { None };
                let text = if let Key::Dead(_) = event.logical_key { Some(String::new()) } else { event.text.as_ref().map(ToString::to_string) };
                WindowEvent::Key { key, text, pressed: event.state == ElementState::Pressed }
            }
            // The UI toolkit follows the first finger only.
            Event::Touch(touch) => WindowEvent::Touch {
                // 0 is the mouse.
                finger: (touch.id % 0x7FFF_FFFF) as i32 + 1,
                phase: match touch.phase {
                    TouchPhase::Started => Phase::Down,
                    TouchPhase::Moved => Phase::Moved,
                    TouchPhase::Ended => Phase::Up,
                    TouchPhase::Cancelled => Phase::Lost,
                },
                at: (touch.location.x as f32, touch.location.y as f32),
            },
            Event::Focused(false) => WindowEvent::FocusLost,
            #[cfg(target_os = "linux")]
            Event::Focused(true) => WindowEvent::FocusGained,
            Event::ScaleFactorChanged { .. } => WindowEvent::Rescaled,
            #[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
            Event::Moved(_) | Event::Resized(_) => WindowEvent::Placed,
            #[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
            Event::CloseRequested => WindowEvent::Closing,
            // Turned, or the keyboard of the system came or went.
            #[cfg(any(target_os = "ios", target_arch = "wasm32"))]
            Event::Resized(_) => WindowEvent::Rescaled,
            _ => {
                shortcuts::hear(window, raw);
                return EventResult::Propagate;
            }
        };
        if listener(event) || shortcuts::hear(window, raw) { EventResult::PreventDefault } else { EventResult::Propagate }
    });
}
