use std::{fs, io::{self, Write}, path::{Path, PathBuf}};

use super::Storage;

/// Files the Go client keeps; copied once on first start, never written back.
const LEGACY_FILES: [&str; 3] = ["connections.json", "account.json", "connections_sync_state.json"];

/// An empty file that only this user can read.
pub(crate) fn create_private(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

pub fn open(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)
}

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    fs::read(path)
}

pub fn rename(path: &Path, to: &Path) {
    let _ = fs::rename(path, to);
}

/// Writes next to the target and renames, so a crash never leaves half a file.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = path.with_extension("tmp");
    {
        let mut file = create_private(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(temp, path)
}

impl Storage {
    /// `USBRIDGE_DATA_DIR`, or `usbridge-client/v4` in the user's config directory.
    pub fn default_root() -> PathBuf {
        if let Some(dir) = std::env::var_os("USBRIDGE_DATA_DIR") {
            return dir.into();
        }
        dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("usbridge-client").join("v4")
    }

    /// Where the Go (Fyne) client kept its documents.
    pub fn legacy_root() -> Option<PathBuf> {
        // A data folder of its own is meant to be separate from the real one.
        if std::env::var_os("USBRIDGE_DATA_DIR").is_some() {
            return None;
        }
        let id = if cfg!(windows) { "io.usbridge.client" } else { "usbridge-client" };
        Some(dirs::config_dir()?.join("fyne").join(id).join("Documents"))
    }

    /// Copies the Go client's files that do not exist here yet.
    pub fn import_legacy(&self, legacy: &Path) -> io::Result<Vec<&'static str>> {
        let mut imported = Vec::new();
        for name in LEGACY_FILES {
            let (from, to) = (legacy.join(name), self.path(name));
            if from.is_file() && !to.exists() {
                write(&to, &fs::read(&from)?)?;
                imported.push(name);
            }
        }
        Ok(imported)
    }
}
