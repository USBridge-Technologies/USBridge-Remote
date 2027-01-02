//! JSON files in the client's data directory, or what stands for one in a
//! browser.

#[cfg(not(target_arch = "wasm32"))]
mod disk;
#[cfg(not(target_arch = "wasm32"))]
use disk as place;
#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
use browser as place;

use std::{io, path::PathBuf};

use serde::{Serialize, de::DeserializeOwned};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use disk::create_private;

#[derive(Debug, Clone)]
pub struct Storage {
    root: PathBuf,
}

impl Storage {
    /// Opens (and creates) a data directory.
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        place::open(&root)?;
        Ok(Self { root })
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// The parsed file, or the default when it does not exist. A damaged file
    /// is moved aside rather than overwritten by the next save.
    pub fn load<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        let path = self.path(name);
        let Ok(bytes) = place::read(&path) else {
            return T::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            tracing::error!(target: "storage", file = name, %error, "unreadable file, kept as .damaged");
            place::rename(&path, &path.with_extension("damaged"));
            T::default()
        })
    }

    pub fn save<T: Serialize + ?Sized>(&self, name: &str, value: &T) -> io::Result<()> {
        place::write(&self.path(name), &serde_json::to_vec_pretty(value)?)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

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
