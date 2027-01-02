//! Watches every saved machine: whether it is online, and its load.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{Notify, Semaphore};
use usbridge_rt::Instant;

use crate::{api::{AgentClient, ApiError, types::HostMetrics}, connection::SavedConnection, route::Router, storage::Storage};

const FILE: &str = "last_seen.json";
pub const INTERVAL: Duration = Duration::from_secs(10);
/// A day of samples.
const HISTORY: usize = 24 * 360;
/// Probes at once, so a long list does not flood the network.
const CONCURRENCY: usize = 16;
/// Failures in a row before a machine counts as offline.
const MISSES: u32 = 2;

pub const WARN_PERCENT: f32 = 70.0;
pub const CRITICAL_PERCENT: f32 = 80.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Presence {
    /// Not probed yet.
    #[default]
    Checking,
    Online,
    HighLoad,
    Offline,
}

impl Presence {
    pub fn is_online(self) -> bool {
        matches!(self, Self::Online | Self::HighLoad)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub at: DateTime<Utc>,
    pub cpu: Option<f32>,
    pub gpu_encode: Option<f32>,
    pub memory: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct Machine {
    pub presence: Presence,
    pub ping: Option<Duration>,
    /// Kept while offline, so the last disk usage still shows.
    pub metrics: Option<HostMetrics>,
    /// The agent is too old to report its load, or is not allowed to.
    pub metrics_unavailable: bool,
    pub guests: u32,
    pub last_seen: Option<DateTime<Utc>>,
    pub history: VecDeque<Sample>,
    misses: u32,
}

pub fn percent(used: u64, total: u64) -> Option<f32> {
    (total > 0).then(|| (used as f64 / total as f64 * 100.0).min(100.0) as f32)
}

fn is_high_load(m: &HostMetrics) -> bool {
    [m.cpu_percent, percent(m.mem_used, m.mem_total), m.gpu_encode_percent].into_iter().flatten().any(|v| v >= CRITICAL_PERCENT)
}

struct Probe {
    ping: Duration,
    metrics: Option<HostMetrics>,
    metrics_unavailable: bool,
    /// `None` when the agent did not say.
    guests: Option<u32>,
}

impl Machine {
    fn apply(&mut self, probe: Option<Probe>, now: DateTime<Utc>) {
        let Some(probe) = probe else {
            self.misses += 1;
            // One lost probe on a machine that was online proves nothing.
            if self.misses >= MISSES || !self.presence.is_online() {
                self.presence = Presence::Offline;
                self.ping = None;
                self.guests = 0;
            }
            return;
        };
        self.misses = 0;
        self.ping = Some(probe.ping);
        self.last_seen = Some(now);
        self.metrics_unavailable = probe.metrics_unavailable;
        self.guests = probe.guests.unwrap_or(self.guests);
        self.presence = Presence::Online;
        if let Some(m) = probe.metrics {
            if is_high_load(&m) {
                self.presence = Presence::HighLoad;
            }
            if self.history.len() == HISTORY {
                self.history.pop_front();
            }
            self.history.push_back(Sample { at: now, cpu: m.cpu_percent, gpu_encode: m.gpu_encode_percent, memory: percent(m.mem_used, m.mem_total) });
            self.metrics = Some(m);
        } else if probe.metrics_unavailable {
            self.metrics = None;
        }
    }

    /// The last `window`, averaged down to at most `points` values for a chart.
    pub fn series(&self, window: TimeDelta, points: usize, value: impl Fn(&Sample) -> Option<f32>) -> Vec<f32> {
        let from = self.history.back().map(|s| s.at - window).unwrap_or_default();
        let values: Vec<f32> = self.history.iter().filter(|s| s.at >= from).filter_map(value).collect();
        if points == 0 || values.is_empty() {
            return Vec::new();
        }
        let step = values.len().div_ceil(points);
        values.chunks(step).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect()
    }
}

/// Identifies a machine without keeping its key around.
pub fn machine_id(connection: &SavedConnection) -> String {
    hex::encode(&Sha256::digest(connection.sync_key())[..8])
}

#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
struct LastSeen(HashMap<String, DateTime<Utc>>);

pub struct Fleet {
    storage: Storage,
    machines: Mutex<HashMap<String, Machine>>,
    wake: Notify,
}

impl Fleet {
    pub fn load(storage: Storage) -> Self {
        let LastSeen(seen) = storage.load(FILE);
        let machines = seen.into_iter().map(|(id, at)| (id, Machine { last_seen: Some(at), ..Default::default() })).collect();
        Self { storage, machines: Mutex::new(machines), wake: Notify::new() }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Machine>> {
        self.machines.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn machine(&self, id: &str) -> Machine {
        self.lock().get(id).cloned().unwrap_or_default()
    }

    /// Probes again without waiting for the interval.
    pub fn refresh(&self) {
        self.wake.notify_one();
    }

    /// Probes the machines `list` names, forever. `changed` runs after a round.
    pub async fn watch(&self, router: &dyn Router, list: impl Fn() -> Vec<SavedConnection>, changed: impl Fn()) {
        loop {
            let started = Instant::now();
            self.round(router, &list()).await;
            changed();
            tokio::select! {
                () = usbridge_rt::sleep_until(started + INTERVAL) => {}
                () = self.wake.notified() => {}
            }
        }
    }

    pub async fn round(&self, router: &dyn Router, connections: &[SavedConnection]) {
        let limit = Semaphore::new(CONCURRENCY);
        let probes = connections.iter().map(|connection| async {
            let _permit = limit.acquire().await;
            (machine_id(connection), probe(router, connection).await)
        });
        let results = futures_util::future::join_all(probes).await;
        let now = Utc::now();
        let mut machines = self.lock();
        // Two rows of one agent (two addresses) are one machine: up if either answers.
        let mut merged: HashMap<String, Option<Probe>> = HashMap::new();
        for (id, result) in results {
            let slot = merged.entry(id).or_default();
            if slot.is_none() {
                *slot = result;
            }
        }
        machines.retain(|id, _| merged.contains_key(id));
        for (id, result) in merged {
            machines.entry(id).or_default().apply(result, now);
        }
        let seen = LastSeen(machines.iter().filter_map(|(id, m)| Some((id.clone(), m.last_seen?))).collect());
        drop(machines);
        if let Err(error) = self.storage.save(FILE, &seen) {
            tracing::warn!(target: "storage", %error, "could not save when machines were last seen");
        }
    }
}

async fn probe(router: &dyn Router, connection: &SavedConnection) -> Option<Probe> {
    let host = router.route(connection.dial_host()?).await?;
    let client = AgentClient::new(&host, &connection.master_key);
    let ping = client.ping().await.ok()?;
    let (metrics, guests) = tokio::join!(client.metrics(), client.guests());
    let metrics_unavailable = matches!(metrics, Err(ApiError::Unsupported | ApiError::Unauthorized | ApiError::Refused { .. }));
    Some(Probe { ping, metrics: metrics.ok(), metrics_unavailable, guests: guests.ok().map(|g| g.live) })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{route::Direct, testing::{Reply, serve}};

    fn probe_with(cpu: f32) -> Option<Probe> {
        let metrics = HostMetrics { cpu_percent: Some(cpu), mem_used: 1, mem_total: 4, ..Default::default() };
        Some(Probe { ping: Duration::from_millis(1), metrics: Some(metrics), metrics_unavailable: false, guests: Some(2) })
    }

    #[test]
    fn one_missed_probe_is_forgiven() {
        let mut m = Machine::default();
        m.apply(probe_with(10.0), Utc::now());
        m.apply(None, Utc::now());
        assert_eq!(m.presence, Presence::Online);
        m.apply(None, Utc::now());
        assert_eq!((m.presence, m.guests, m.ping), (Presence::Offline, 0, None));
        assert!(m.last_seen.is_some() && m.metrics.is_some());
    }

    #[test]
    fn first_failed_probe_is_offline() {
        let mut m = Machine::default();
        m.apply(None, Utc::now());
        assert_eq!(m.presence, Presence::Offline);
    }

    #[test]
    fn load_marks_the_machine() {
        let mut m = Machine::default();
        m.apply(probe_with(86.0), Utc::now());
        assert_eq!(m.presence, Presence::HighLoad);
        m.apply(probe_with(20.0), Utc::now());
        assert_eq!(m.presence, Presence::Online);
    }

    #[test]
    fn series_covers_the_window_and_averages() {
        let (mut m, now) = (Machine::default(), Utc::now());
        for i in 0..10 {
            m.apply(probe_with(i as f32), now + TimeDelta::seconds(i * 10));
        }
        assert_eq!(m.series(TimeDelta::seconds(30), 10, |s| s.cpu), [6.0, 7.0, 8.0, 9.0]);
        assert_eq!(m.series(TimeDelta::hours(1), 5, |s| s.cpu), [0.5, 2.5, 4.5, 6.5, 8.5]);
        assert!(m.series(TimeDelta::hours(1), 0, |s| s.cpu).is_empty());
        assert!(m.series(TimeDelta::hours(1), 5, |s| s.gpu_encode).is_empty());
    }

    #[tokio::test]
    async fn round_probes_and_remembers() {
        let base = serve(|r| match r.path.as_str() {
            "/api/healthz" => Reply::text(200, "ok"),
            "/api/guests" => Reply::json(200, json!({"success": true, "data": {"guests": null, "live": 3}})),
            _ => Reply::text(404, ""),
        })
        .await;
        let row = |host: &str, key: &str| SavedConnection { internal_host: host.into(), master_key: key.into(), ..Default::default() };
        let (up, down) = (row(base.trim_start_matches("http://"), "a"), row("127.0.0.1:1", "b"));
        let dir = tempfile::tempdir().unwrap();
        let fleet = Fleet::load(Storage::open(dir.path()).unwrap());
        fleet.round(&Direct, &[row("127.0.0.1:1", "a"), up.clone(), down.clone()]).await;
        let machine = fleet.machine(&machine_id(&up));
        assert_eq!((machine.presence, machine.guests, machine.metrics_unavailable), (Presence::Online, 3, true));
        assert_eq!(fleet.machine(&machine_id(&down)).presence, Presence::Offline);

        let again = Fleet::load(Storage::open(dir.path()).unwrap()).machine(&machine_id(&up));
        assert_eq!((again.presence, again.last_seen), (Presence::Checking, machine.last_seen));
    }
}
