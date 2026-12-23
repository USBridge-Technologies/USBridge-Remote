//! Who came and who was sent away, one JSON object a line in `audit.log`.

use std::{fs, io::Write, path::{Path, PathBuf}, sync::Mutex};

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use usbridge_agent_admin::types::Share;

use crate::files;

const LARGEST: u64 = 10 << 20;

#[derive(Serialize)]
struct Line<'a> {
    time: String,
    ts: i64,
    event: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    share_id: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    label: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    email: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    detail: &'a str,
}

pub struct Audit {
    path: PathBuf,
    writing: Mutex<()>,
}

impl Audit {
    pub fn new(state_dir: &Path) -> Self {
        Self { path: state_dir.join("audit.log"), writing: Mutex::default() }
    }

    pub fn write(&self, event: &str, share: Option<&Share>, detail: &str, now: DateTime<Utc>) {
        let (share_id, label, email) = share.map_or(("", "", ""), |s| (s.id.as_str(), s.label.as_str(), s.email.as_str()));
        let line = Line { time: now.to_rfc3339_opts(SecondsFormat::Secs, true), ts: now.timestamp(), event, share_id, label, email, detail: detail.trim() };
        let mut line = serde_json::to_vec(&line).expect("plain data");
        line.push(b'\n');
        let _writing = crate::engine::lock(&self.writing);
        if fs::metadata(&self.path).is_ok_and(|m| m.len() >= LARGEST) {
            let _ = fs::rename(&self.path, self.path.with_extension("log.1"));
        }
        let written = files::private().append(true).create(true).open(&self.path).and_then(|mut file| file.write_all(&line));
        if let Err(error) = written {
            tracing::warn!(target: "access", %error, event, "the audit log cannot be written");
        }
    }
}
