//! What the window itself remembers: how it looks, which is no business of
//! the engine.

use std::{fs, io, path::PathBuf, sync::OnceLock};

use serde_json::{Map, Value};

static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Until then nothing is remembered.
pub fn start(file: PathBuf) {
    let _ = FILE.set(file);
}

fn all(file: &PathBuf) -> Map<String, Value> {
    fs::read(file).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
}

pub fn get(key: &str) -> Value {
    FILE.get().and_then(|file| all(file).remove(key)).unwrap_or_default()
}

pub fn set(key: &str, value: impl Into<Value>) -> io::Result<()> {
    let Some(file) = FILE.get() else { return Ok(()) };
    let mut all = all(file);
    all.insert(key.into(), value.into());
    fs::write(file, Value::Object(all).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_choice_does_not_forget_the_other() {
        assert!(set("scale", 125).is_ok() && get("scale").is_null(), "nowhere to keep it yet");
        let folder = tempfile::tempdir().unwrap();
        start(folder.path().join("window.json"));
        set("language", "uk").unwrap();
        set("scale", 150).unwrap();
        assert_eq!((get("language"), get("scale")), ("uk".into(), 150.into()));
        fs::write(folder.path().join("window.json"), "broken").unwrap();
        assert!(get("scale").is_null());
    }
}
