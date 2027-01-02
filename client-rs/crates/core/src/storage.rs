//! JSON files in the client's data directory.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Serialize, de::DeserializeOwned};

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

#[derive(Debug, Clone)]
pub struct Storage {
    root: PathBuf,
}

impl Storage {
    /// Opens (and creates) a data directory.
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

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

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// Copies the Go client's files that do not exist here yet.
    pub fn import_legacy(&self, legacy: &Path) -> io::Result<Vec<&'static str>> {
        let mut imported = Vec::new();
        for name in LEGACY_FILES {
            let (from, to) = (legacy.join(name), self.path(name));
            if from.is_file() && !to.exists() {
                self.write_bytes(name, &fs::read(&from)?)?;
                imported.push(name);
            }
        }
        Ok(imported)
    }

    /// The parsed file, or the default when it does not exist. A damaged file
    /// is moved aside rather than overwritten by the next save.
    pub fn load<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        let path = self.path(name);
        let Ok(bytes) = fs::read(&path) else {
            return T::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            tracing::error!(target: "storage", file = name, %error, "unreadable file, kept as .damaged");
            let _ = fs::rename(&path, path.with_extension("damaged"));
            T::default()
        })
    }

    pub fn save<T: Serialize + ?Sized>(&self, name: &str, value: &T) -> io::Result<()> {
        self.write_bytes(name, &serde_json::to_vec_pretty(value)?)
    }

    /// Writes next to the target and renames, so a crash never leaves half a file.
    fn write_bytes(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.path(name);
        let temp = path.with_extension("tmp");
        {
            let mut file = create_private(&temp)?;
            io::Write::write_all(&mut file, bytes)?;
            file.sync_all()?;
        }
        fs::rename(temp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn storage() -> (tempfile::TempDir, Storage) {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path().join("data")).unwrap();
        (dir, storage)
    }

    #[test]
    fn round_trips_and_defaults() {
        let (_dir, storage) = storage();
        assert!(storage.load::<Vec<u8>>("x.json").is_empty());
        storage.save("x.json", &vec![1u8, 2]).unwrap();
        assert_eq!(storage.load::<Vec<u8>>("x.json"), [1, 2]);
    }

    #[test]
    fn damaged_file_is_kept_aside() {
        let (_dir, storage) = storage();
        fs::write(storage.path("x.json"), "{oops").unwrap();
        assert!(storage.load::<Vec<u8>>("x.json").is_empty());
        assert_eq!(fs::read_to_string(storage.path("x.damaged")).unwrap(), "{oops");
    }

    #[test]
    fn legacy_import_copies_once_and_leaves_the_source() {
        let (dir, storage) = storage();
        let legacy = dir.path().join("legacy");
        fs::create_dir(&legacy).unwrap();
        fs::write(legacy.join("connections.json"), "[]").unwrap();
        assert_eq!(storage.import_legacy(&legacy).unwrap(), ["connections.json"]);
        storage.save("connections.json", &vec![7]).unwrap();
        assert!(storage.import_legacy(&legacy).unwrap().is_empty());
        assert_eq!(fs::read_to_string(legacy.join("connections.json")).unwrap(), "[]");
    }
}
