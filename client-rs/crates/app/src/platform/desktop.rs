use usbridge_core::game::{Mark, Phase};
pub use usbridge_stream::input::{KeyGrab, MouseCapture};

pub use super::keys::{on_window_event, window_handle};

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
