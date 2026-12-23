//! What the agent writes down. Two files for each part of it, so it never
//! fills a disk.

use std::{fs::{self, File, OpenOptions}, io::{self, Write}, path::{Path, PathBuf}, sync::Mutex};

const LIMIT: u64 = 10 << 20;

struct Log {
    path: PathBuf,
    file: File,
    length: u64,
    limit: u64,
}

impl Log {
    fn open(path: PathBuf, limit: u64) -> io::Result<Self> {
        fs::create_dir_all(path.parent().unwrap_or(Path::new("")))?;
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Self { length: file.metadata()?.len(), path, file, limit })
    }

    /// The older half goes aside, and the one before it for good.
    fn turn(&mut self) -> io::Result<()> {
        fs::rename(&self.path, self.path.with_extension("old.log"))?;
        *self = Self::open(self.path.clone(), self.limit)?;
        Ok(())
    }
}

impl Write for Log {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        // Who started it in a terminal reads along.
        let _ = io::stderr().write_all(line);
        if self.length > self.limit && self.turn().is_err() {
            // Somebody else has it open: later, then.
            self.length = 0;
        }
        self.length += line.len() as u64;
        self.file.write_all(line)?;
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// `part` is who writes: the window, the engine and the service each do.
pub fn start(folder: &Path, part: &str) {
    let log = tracing_subscriber::fmt().with_max_level(tracing::Level::INFO).with_ansi(false);
    match Log::open(folder.join("logs").join(format!("{part}.log")), LIMIT) {
        Ok(file) => log.with_writer(Mutex::new(file)).init(),
        Err(error) => {
            log.with_writer(io::stderr).init();
            tracing::warn!(target: "agent", %error, "nothing is written down");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_never_grows_beyond_two_files() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("logs/part.log");
        let mut log = Log::open(path.clone(), 10).unwrap();
        for n in 0..6 {
            log.write_all(format!("line {n}\n").as_bytes()).unwrap();
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "line 4\nline 5\n");
        assert_eq!(fs::read_to_string(path.with_extension("old.log")).unwrap(), "line 2\nline 3\n");
        assert_eq!(fs::read_dir(folder.path().join("logs")).unwrap().count(), 2);
    }
}
