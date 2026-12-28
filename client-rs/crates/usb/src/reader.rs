use std::{io, path::Path};

/// Tablets are read apart from the system only on Windows.
pub struct Reader;

impl Reader {
    pub fn start(_: &str, _: &Path, _: impl Fn(&[u8]) + Send + Sync + 'static) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

pub fn restore(_: &Path) {}

pub fn settle() {}
