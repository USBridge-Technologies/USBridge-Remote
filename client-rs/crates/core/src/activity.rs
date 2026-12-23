//! Audit trail of what was done in the client: sessions, mounts, settings.

use std::collections::VecDeque;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const FILE: &str = "activity.json";
const CAPACITY: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    User,
    Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Connection,
    Video,
    Storage,
    Device,
    Settings,
    Account,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub at: DateTime<Utc>,
    pub category: Category,
    pub action: String,
    pub actor: Actor,
    pub target: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<(String, String)>,
}

impl Entry {
    pub fn user(category: Category, action: impl Into<String>, target: impl Into<String>) -> Self {
        Self { at: Utc::now(), category, action: action.into(), actor: Actor::User, target: target.into(), details: Vec::new() }
    }

    pub fn detail(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.details.push((name.into(), value.into()));
        self
    }

    /// `old -> new`, or nothing when the value did not change.
    pub fn change(self, name: &str, old: impl ToString, new: impl ToString) -> Self {
        let (old, new) = (old.to_string(), new.to_string());
        if old == new { self } else { self.detail(name, format!("{old} -> {new}")) }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub text: String,
    pub since: Option<DateTime<Utc>>,
    pub category: Option<Category>,
    pub actor: Option<Actor>,
    pub target: Option<String>,
}

impl Filter {
    fn matches(&self, entry: &Entry) -> bool {
        let needle = self.text.trim().to_lowercase();
        let has = |text: &str| text.to_lowercase().contains(&needle);
        self.since.is_none_or(|t| entry.at >= t)
            && self.category.is_none_or(|c| entry.category == c)
            && self.actor.is_none_or(|a| entry.actor == a)
            && self.target.as_ref().is_none_or(|t| entry.target == *t)
            && (needle.is_empty()
                || has(&entry.action)
                || has(&entry.target)
                || entry.details.iter().any(|(k, v)| has(k) || has(v)))
    }
}

/// Newest first, bounded.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ActivityLog(VecDeque<Entry>);

impl ActivityLog {
    pub fn record(&mut self, entry: Entry) {
        self.0.push_front(entry);
        self.0.truncate(CAPACITY);
    }

    pub fn select<'a>(&'a self, filter: &'a Filter) -> impl Iterator<Item = &'a Entry> {
        self.0.iter().filter(|e| filter.matches(e))
    }

    pub fn targets(&self) -> Vec<&str> {
        let mut names: Vec<_> = self.0.iter().map(|e| e.target.as_str()).filter(|t| !t.is_empty()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }
}

pub fn to_csv<'a>(entries: impl Iterator<Item = &'a Entry>) -> String {
    // A leading =, +, - or @ would run as a formula when opened in a spreadsheet.
    fn cell(text: &str) -> String {
        let guard = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) { "'" } else { "" };
        format!("\"{guard}{}\"", text.replace('"', "\"\""))
    }
    let mut out = String::from("timestamp,action,actor,target,details\r\n");
    for e in entries {
        let details = e.details.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("; ");
        let actor = if e.actor == Actor::User { "User" } else { "Agent" };
        let cells = [&e.at.to_rfc3339(), &e.action, actor, &e.target, &details].map(cell);
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    out
}

pub fn to_json<'a>(entries: impl Iterator<Item = &'a Entry>) -> String {
    serde_json::to_string_pretty(&entries.collect::<Vec<_>>()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_first_and_bounded() {
        let mut log = ActivityLog::default();
        for i in 0..CAPACITY + 5 {
            log.record(Entry::user(Category::Connection, format!("a{i}"), "t"));
        }
        let all: Vec<_> = log.select(&Filter::default()).cloned().collect();
        assert_eq!(all.len(), CAPACITY);
        assert_eq!(all[0].action, format!("a{}", CAPACITY + 4));
    }

    #[test]
    fn json_can_be_read_back() {
        let entry = Entry::user(Category::Video, "Updated \"video\"", "PC").change("FPS", 30, 60);
        let read: Vec<Entry> = serde_json::from_str(&to_json(std::iter::once(&entry))).unwrap();
        assert_eq!((read.len(), &read[0].action), (1, &entry.action));
    }

    #[test]
    fn filters_combine_and_search_details() {
        let mut log = ActivityLog::default();
        log.record(Entry::user(Category::Video, "Updated video settings", "PC").change("Codec", "H.264", "HEVC").change("FPS", 60, 60));
        log.record(Entry::user(Category::Storage, "Mounted image", "KVM"));
        let find = |f: Filter| log.select(&f).map(|e| e.target.clone()).collect::<Vec<_>>();
        assert_eq!(find(Filter { text: "hevc".into(), ..Default::default() }), ["PC"]);
        assert_eq!(find(Filter { category: Some(Category::Storage), ..Default::default() }), ["KVM"]);
        assert!(find(Filter { text: "hevc".into(), target: Some("KVM".into()), ..Default::default() }).is_empty());
        assert_eq!(log.targets(), ["KVM", "PC"]);
        assert!(find(Filter { text: "fps".into(), ..Default::default() }).is_empty(), "unchanged values are not recorded");
    }

    #[test]
    fn csv_quotes_and_defuses_formulas() {
        let entry = Entry::user(Category::Storage, "say \"hi\"", "=1+1");
        let csv = to_csv([&entry].into_iter());
        assert!(csv.contains("\"say \"\"hi\"\"\"") && csv.contains("\"'=1+1\""), "{csv}");
    }
}
