//! Only one engine works with a state folder: two would fight over the
//! ports, the streamer and Tailscale's node. Go's engine keeps to it, too.

use std::{fs::{File, OpenOptions, TryLockError}, io::{self, Seek, Write}, path::Path};

/// Held until dropped, or until the process ends in whatever way.
#[derive(Debug)]
pub struct EngineLock {
    _file: File,
}

/// `None` if another engine has it.
pub fn take(state_dir: &Path) -> io::Result<Option<EngineLock>> {
    std::fs::create_dir_all(state_dir)?;
    let mut file = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(state_dir.join("engine.lock"))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(error)) => return Err(error),
    }
    file.set_len(0)?;
    file.rewind()?;
    write!(file, "{} headless", std::process::id())?;
    Ok(Some(EngineLock { _file: file }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_second_one_waits() {
        let folder = tempfile::tempdir().unwrap();
        let first = super::take(folder.path()).unwrap();
        assert!(first.is_some() && super::take(folder.path()).unwrap().is_none());
        drop(first);
        assert!(super::take(folder.path()).unwrap().is_some());
    }
}
