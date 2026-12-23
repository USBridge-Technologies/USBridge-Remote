//! A streamer's `key = value` settings. What the agent does not know stays.

use std::{fs, io, path::Path};

use crate::files;

fn key_of(line: &str) -> Option<&str> {
    let line = line.trim();
    if line.starts_with('#') { None } else { line.split_once('=').map(|(key, _)| key.trim()) }
}

fn find<'a>(text: &'a str, key: &str) -> &'a str {
    text.lines().filter(|l| key_of(l) == Some(key)).filter_map(|l| l.split_once('=')).next_back().map_or("", |(_, value)| value.trim())
}

/// Empty if it is not set.
pub fn get(path: &Path, key: &str) -> String {
    find(&fs::read_to_string(path).unwrap_or_default(), key).to_owned()
}

/// Sets several keys at once; an empty value takes the key away. Tells if
/// anything was different.
pub fn set(path: &Path, values: &[(&str, &str)]) -> io::Result<bool> {
    let old = match fs::read_to_string(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        text => text.unwrap_or_default(),
    };
    let mut lines: Vec<String> = old.lines().map(str::to_owned).collect();
    let mut changed = false;
    for &(key, value) in values {
        // The value must not become lines of its own.
        let value = value.split(['\r', '\n']).next().unwrap_or_default().trim();
        if find(&old, key) == value {
            continue;
        }
        changed = true;
        lines.retain(|l| key_of(l) != Some(key));
        if !value.is_empty() {
            lines.push(format!("{key} = {value}"));
        }
    }
    if changed {
        files::replace(path, (lines.join("\n") + "\n").as_bytes())?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_only_what_it_is_told_to() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a/sunshine.conf");
        assert_eq!(get(&path, "capture"), "");
        assert!(set(&path, &[("capture", "kms"), ("fps", "[10, 60]")]).unwrap());
        fs::write(&path, fs::read_to_string(&path).unwrap() + "# capture = no\nmine=1\n").unwrap();
        assert!(!set(&path, &[("capture", "kms"), ("absent", "")]).unwrap());
        assert!(set(&path, &[("capture", ""), ("mine", "2\nevil = 1")]).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "fps = [10, 60]\n# capture = no\nmine = 2\n");
    }
}
