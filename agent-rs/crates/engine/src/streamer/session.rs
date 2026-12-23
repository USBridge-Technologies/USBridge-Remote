//! Older Sunshines tell only in their log when a client comes and goes.

use std::{fs::File, io::{Read, Seek, SeekFrom}, path::Path};

const CAME: [&str; 2] = ["CLIENT CONNECTED", "New streaming session started"];
const LEFT: &str = "CLIENT DISCONNECTED";
/// More than this at once is not read: the end tells enough.
const MOST: u64 = 1 << 20;

#[derive(Default)]
pub struct Follow {
    at: u64,
    active: bool,
}

impl Follow {
    /// Starts at the end: what is there is from earlier runs.
    pub fn from_end(log: &Path) -> Self {
        Self { at: log.metadata().map_or(0, |m| m.len()), active: false }
    }

    pub fn active(&mut self, log: &Path) -> bool {
        self.read(log).unwrap_or_default();
        self.active
    }

    fn read(&mut self, log: &Path) -> std::io::Result<()> {
        let mut file = File::open(log)?;
        let length = file.metadata()?.len();
        if length < self.at {
            // Begun anew.
            self.at = 0;
        }
        self.at = self.at.max(length.saturating_sub(MOST));
        file.seek(SeekFrom::Start(self.at))?;
        let mut new = Vec::new();
        file.take(length - self.at).read_to_end(&mut new)?;
        // The last line may be only half written.
        let whole = new.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        self.at += whole as u64;
        for line in String::from_utf8_lossy(&new[..whole]).lines() {
            if line.contains(LEFT) {
                self.active = false;
            } else if CAME.iter().any(|m| line.contains(m)) {
                self.active = true;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Write};

    use super::*;

    #[test]
    fn follows_who_comes_and_goes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("log");
        fs::write(&path, "CLIENT CONNECTED\n").unwrap();
        let mut log = Follow::from_end(&path);
        assert!(!log.active(&path), "that was before");
        let mut file = File::options().append(true).open(&path).unwrap();
        file.write_all(b"Info: CLIENT CONN").unwrap();
        assert!(!log.active(&path));
        file.write_all(b"ECTED\nfps\n").unwrap();
        assert!(log.active(&path) && log.active(&path));
        fs::write(&path, "CLIENT DISCONNECTED\n").unwrap();
        assert!(!log.active(&path));
    }
}
