//! One window for each user: a second one only calls the first to the front.

use std::{fs::{self, File, OpenOptions}, path::{Path, PathBuf}, sync::Arc, time::{Duration, Instant}};

use crate::{app::App, tray};

/// The same file as the Go agent's window has.
const LOCK: &str = "gui.lock";
const CALL: &str = "gui.call";
const LOOK: Duration = Duration::from_millis(300);

/// Held as long as the window lives.
pub struct Single {
    /// None if the folder cannot be used: better a second window than none.
    _lock: Option<File>,
    call: PathBuf,
}

impl Single {
    /// None if there is another window. An old version may be about to end,
    /// so it is given time.
    pub fn take(folder: &Path, patience: Duration) -> Option<Self> {
        let call = folder.join(CALL);
        let _ = fs::create_dir_all(folder);
        let Ok(lock) = OpenOptions::new().create(true).truncate(false).write(true).open(folder.join(LOCK)) else { return Some(Self { _lock: None, call }) };
        let start = Instant::now();
        while matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)) {
            if start.elapsed() >= patience {
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = fs::remove_file(&call);
        Some(Self { _lock: Some(lock), call })
    }

    /// Whether another one was started since.
    fn called(&self) -> bool {
        fs::remove_file(&self.call).is_ok()
    }

    pub async fn listen(self: Arc<Self>, app: Arc<App>) {
        loop {
            tokio::time::sleep(LOOK).await;
            if self.called() {
                app.on_ui(|_, window| tray::open(window));
            }
        }
    }
}

/// Asks the window that is there to come to the front.
pub fn call(folder: &Path) {
    // Windows lets only the program people just used do that.
    #[cfg(windows)]
    // SAFETY: passes a number.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows_sys::Win32::UI::WindowsAndMessaging::ASFW_ANY);
    }
    if let Err(error) = fs::write(folder.join(CALL), b"") {
        tracing::warn!(target: "agent", %error, "the other window does not hear");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_one_calls_the_first() {
        let folder = tempfile::tempdir().unwrap();
        let first = Single::take(folder.path(), Duration::ZERO).unwrap();
        assert!(!first.called());
        assert!(Single::take(folder.path(), Duration::ZERO).is_none());
        call(folder.path());
        assert!(first.called() && !first.called());
        drop(first);
        assert!(Single::take(folder.path(), Duration::ZERO).is_some());
    }
}
