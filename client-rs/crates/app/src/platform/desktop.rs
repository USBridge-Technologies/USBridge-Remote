use slint::{ComponentHandle, winit_030::{EventResult, WinitWindowAccessor, winit::{event::{ElementState, WindowEvent as Event}, keyboard::{Key, KeyCode, PhysicalKey}, raw_window_handle::{HasWindowHandle, RawWindowHandle}}}};

use usbridge_core::game::{Mark, Phase};
pub use usbridge_stream::input::{KeyGrab, MouseCapture};

use super::WindowEvent;
use crate::ui::AppWindow;

/// The system's handle of the window.
pub fn window_handle(window: &AppWindow) -> Option<usize> {
    window.window().with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get().cast_unsigned()),
        RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr() as usize),
        _ => None,
    })?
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
    window.window().on_winit_window_event(move |_, event| {
        let event = match event {
            Event::KeyboardInput { event, is_synthetic: false, .. } => {
                let key = if let PhysicalKey::Code(code) = event.physical_key { virtual_key(code) } else { None };
                let text = if let Key::Dead(_) = event.logical_key { Some(String::new()) } else { event.text.as_ref().map(ToString::to_string) };
                WindowEvent::Key { key, text, pressed: event.state == ElementState::Pressed }
            }
            Event::Focused(false) => WindowEvent::FocusLost,
            Event::ScaleFactorChanged { .. } => WindowEvent::Rescaled,
            Event::Moved(_) | Event::Resized(_) => WindowEvent::Placed,
            Event::CloseRequested => WindowEvent::Closing,
            _ => return EventResult::Propagate,
        };
        if listener(event) { EventResult::PreventDefault } else { EventResult::Propagate }
    });
}

pub fn fullscreen_changed(_on: bool) {}

/// The system draws the game controls, and tells of every finger on them.
pub const GAME_LAYER: bool = false;

pub fn on_controls_touched(_listener: impl Fn(i32, Phase, (f32, f32)) -> Vec<Mark> + Send + Sync + 'static) {}

pub fn show_controls(_area: [i32; 4], _layout: &str) {}

pub fn hide_controls() {}

/// Can read QR codes with a camera.
pub const SCANS_QR: bool = super::camera::AVAILABLE;
/// The picture is shown in a dialog of ours.
pub const SCANS_IN_DIALOG: bool = true;
/// Has the USB cable of a KVM.
pub const SETS_UP_OVER_USB: bool = true;

/// Waits until a code is scanned, or `show` answers that nobody waits.
pub fn scan_qr(show: impl Fn(&super::Picture) -> bool) -> Result<Option<String>, String> {
    super::camera::scan(show)
}

pub fn copy_text(text: String) -> Result<(), String> {
    arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).map_err(|e| e.to_string())
}

pub fn read_text() -> Option<String> {
    arboard::Clipboard::new().and_then(|mut c| c.get_text()).ok()
}

pub fn clipboard() -> Box<dyn usbridge_clipboard::Clipboard> {
    usbridge_clipboard::real()
}

pub fn open_url(url: &str) -> Result<(), String> {
    open::that_detached(url).map_err(|e| e.to_string())
}

/// Writes to the downloads folder and returns where that is.
pub fn save_download(name: &str, content: &[u8]) -> Result<String, String> {
    let path = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default().join(name);
    std::fs::write(&path, content).map(|()| path.display().to_string()).map_err(|e| e.to_string())
}
