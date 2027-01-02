//! The page's `localStorage`: small, and kept until the user clears it.

use std::{io, path::Path};

use web_sys::Storage;

fn all() -> io::Result<Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten()).ok_or_else(|| io::Error::other("the browser keeps nothing for this page"))
}

fn key(path: &Path) -> String {
    format!("usbridge/{}", path.display())
}

pub fn open(_: &Path) -> io::Result<()> {
    all().map(drop)
}

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    all()?.get_item(&key(path)).ok().flatten().map(String::into_bytes).ok_or_else(|| io::ErrorKind::NotFound.into())
}

pub fn rename(path: &Path, to: &Path) {
    if let (Ok(all), Ok(Ok(text))) = (all(), read(path).map(String::from_utf8)) {
        let _ = all.set_item(&key(to), &text);
        let _ = all.remove_item(&key(path));
    }
}

/// Only text can be kept there, which is all that this client writes.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let text = std::str::from_utf8(bytes).map_err(|_| io::ErrorKind::InvalidData)?;
    all()?.set_item(&key(path), text).map_err(|_| io::Error::other("the browser has no more room for this page"))
}
