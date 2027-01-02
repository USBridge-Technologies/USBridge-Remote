//! What is the same on iOS and Android, mostly what neither can do.

use std::{future::Ready, io, path::PathBuf};

use usbridge_clipboard::Raw;
use usbridge_stream::input::MouseEvent;

use super::{clipboard_stamp, copy_text, read_text};
use crate::ui::AppWindow;

/// Text only. Both systems show the user every look at the text itself, so
/// there are none without a change.
struct Clipboard;

impl usbridge_clipboard::Clipboard for Clipboard {
    fn stamp(&mut self) -> io::Result<u64> {
        clipboard_stamp()
    }

    fn read(&mut self) -> io::Result<Option<Raw>> {
        Ok(read_text().map(Raw::Text))
    }

    fn write(&mut self, what: &Raw) -> io::Result<()> {
        match what {
            Raw::Text(text) => copy_text(text.clone()).map_err(io::Error::other),
            Raw::Image(_) | Raw::Files(_) => Err(io::Error::new(io::ErrorKind::Unsupported, "the clipboard of a phone takes text only")),
        }
    }
}

pub fn clipboard() -> Box<dyn usbridge_clipboard::Clipboard> {
    Box::new(Clipboard)
}

/// A KVM cannot be given files of a phone yet.
pub const PICKS_FILES: bool = false;

// Not `async`: that would hold on to the window, which stays on its thread.
pub fn pick_files(_: &AppWindow, _: &str, _: &[&str]) -> Ready<Vec<PathBuf>> {
    std::future::ready(Vec::new())
}

/// The camera's picture is not shown in a dialog of ours.
pub const SCANS_IN_DIALOG: bool = false;
/// Has the USB cable of a KVM.
pub const SETS_UP_OVER_USB: bool = false;

/// Not here: an iPhone has no mouse to capture, and Android gives it to a
/// view, not to native code.
pub struct MouseCapture;

impl MouseCapture {
    pub fn start(_window: usize, _listener: impl Fn(MouseEvent) + Send + Sync + 'static) -> Option<Self> {
        None
    }
}

/// The system keeps its keys for itself.
pub struct KeyGrab;

impl KeyGrab {
    pub fn start(_window: usize, _listener: impl Fn(u8, bool) -> bool + Send + Sync + 'static) -> Option<Self> {
        None
    }
}
