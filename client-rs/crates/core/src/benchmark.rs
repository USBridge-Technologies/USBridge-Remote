//! Compares the streamers of a machine: what was recorded of each, and the
//! figures that come of it. They mean the same as in the Go client.

use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};

use crate::{api::types::HostLoad, storage::Storage};

pub const FILE: &str = "benchmarks.json";
const KEPT: usize = 30;
/// Longer than this is a misread clock.
const LONGEST_LATENCY_MS: f64 = 10_000.0;

pub fn streamer_name(kind: &str) -> &str {
    match kind {
        "sunshine" => "Sunshine",
        "rustshine" => "USBridge Streamer",
        "punktfunk" => "Punktfunk",
        "vibepollo" => "Vibepollo",
        "rubylight" => "Rubylight",
        other => other,
    }
}

/// A frame as it arrived. Times are microseconds of this computer's clock,
/// `captured` of the machine's.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Frame {
    pub bytes: u32,
    /// From capture to encoded.
    pub encode_ms: f64,
    pub complete: u64,
    pub decoded: u64,
    pub captured: u64,
}

/// The network over a moment.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tick {
    pub rtt_ms: Option<f64>,
    pub packets: u64,
    pub lost: u64,
}

/// The machine's clock against this one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    pub at: i64,
    pub ahead: f64,
}

/// Everything recorded of one streamer.
#[derive(Debug, Clone, Default)]
pub struct Recording {
    pub start: u64,
    pub end: u64,
    pub fps: u32,
    pub frames: Vec<Frame>,
    pub ticks: Vec<Tick>,
    /// When a frame was decoded, and the time drawn on it, in 0.1 ms.
    pub barcodes: Vec<(i64, u32)>,
    pub clocks: Vec<Clock>,
    pub load: Vec<HostLoad>,
    pub switch_ms: f64,
    pub startup_ms: f64,
}

/// What a figure is missing for is not known.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Figures {
    pub streamer: String,
    pub error: String,
    pub fps: Option<f64>,
    pub low_fps: Option<f64>,
    pub interval_p95: Option<f64>,
    pub interval_max: Option<f64>,
    pub hitches: Option<f64>,
    pub stalls: Option<f64>,
    pub latency_p50: Option<f64>,
    pub latency_p95: Option<f64>,
    pub rtt: Option<f64>,
    pub jitter: Option<f64>,
    pub loss: Option<f64>,
    pub encode: Option<f64>,
    pub bitrate: Option<f64>,
    pub cpu: Option<f64>,
    pub streamer_cpu: Option<f64>,
    pub gpu_draw: Option<f64>,
    pub gpu_encode: Option<f64>,
    pub switch: Option<f64>,
    pub startup: Option<f64>,
}

/// One comparison.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub at: DateTime<Utc>,
    pub machine: String,
    /// "1920×1080 · 120 fps · 30 s · H.265"
    pub setup: String,
    pub fps: u32,
    pub results: Vec<Figures>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    /// The newest first.
    pub reports: Vec<Report>,
}

impl History {
    pub fn add(&mut self, report: Report, storage: &Storage) -> std::io::Result<()> {
        self.reports.insert(0, report);
        self.reports.truncate(KEPT);
        storage.save(FILE, self)
    }
}

fn mean(values: impl IntoIterator<Item = f64>) -> Option<f64> {
    let (sum, count) = values.into_iter().fold((0.0, 0u32), |(sum, count), v| (sum + v, count + 1));
    (count > 0).then(|| sum / f64::from(count))
}

/// Between the two nearest values.
fn percentile(sorted: &[f64], percent: f64) -> Option<f64> {
    let last = sorted.len().checked_sub(1)?;
    let at = percent / 100.0 * last as f64;
    let (low, high) = (sorted[at.floor() as usize], sorted[at.ceil() as usize]);
    Some(low + (high - low) * at.fract())
}

fn sorted(mut values: Vec<f64>) -> Vec<f64> {
    values.sort_by(f64::total_cmp);
    values
}

fn ms(from: u64, to: u64) -> f64 {
    to.wrapping_sub(from).cast_signed() as f64 / 1000.0
}

fn latencies(barcodes: &[(i64, u32)], clocks: &[Clock]) -> Vec<f64> {
    let ahead = |at: i64| match clocks.partition_point(|c| c.at < at) {
        0 => clocks[0].ahead,
        i if i == clocks.len() => clocks[i - 1].ahead,
        i => {
            let (a, b) = (clocks[i - 1], clocks[i]);
            a.ahead + (b.ahead - a.ahead) * (at - a.at) as f64 / (b.at - a.at) as f64
        }
    };
    if clocks.is_empty() {
        return Vec::new();
    }
    let latency = |(at, drawn): &(i64, u32)| {
        let there = ((*at as f64 + ahead(*at)) / 100.0) as i64 as u32;
        f64::from(there.wrapping_sub(*drawn).cast_signed()) / 10.0
    };
    sorted(barcodes.iter().map(latency).filter(|ms| *ms > 0.0 && *ms <= LONGEST_LATENCY_MS).collect())
}

impl Recording {
    pub fn figures(&self, streamer: &str) -> Figures {
        // One whose first part came before belongs to another picture.
        let frames: Vec<_> = self.frames.iter().filter(|f| f.decoded >= self.start).collect();
        let pairs = || frames.windows(2).map(|w| (w[0], w[1]));
        let seconds = ms(self.start, self.end) / 1000.0;
        let steps = sorted(pairs().map(|(a, b)| ms(a.decoded, b.decoded)).collect());
        // A slower stream is judged by its own pace.
        let step = percentile(&steps, 50.0).unwrap_or_default().max(1000.0 / f64::from(self.fps.max(1)));
        // From here on a pause is seen as one.
        let stall = (3.0 * step).max(50.0);
        let count = |from: f64, to: f64| (!steps.is_empty()).then(|| steps.iter().filter(|s| **s >= from && **s < to).count() as f64);
        // Some streamers leave the time of capture out.
        let growing = pairs().filter(|(a, b)| b.captured > a.captured).count();
        let timed = frames.len() >= 10 && growing * 10 >= (frames.len() - 1) * 9;
        let jitter = pairs().filter(|(a, b)| timed && b.captured > a.captured).map(|(a, b)| (ms(a.complete, b.complete) - ms(a.captured, b.captured)).abs());
        let latency = latencies(&self.barcodes, &self.clocks);
        let (packets, lost) = self.ticks.iter().fold((0, 0), |(p, l), t| (p + t.packets, l + t.lost));
        let load = |read: fn(&HostLoad) -> f64| mean(self.load.iter().map(read));
        let gpu = |load: &HostLoad, part: &str| load.gpu.get(part).copied().unwrap_or_default();
        let has_gpu = self.load.iter().any(|l| !l.gpu.is_empty());
        let per_second = |amount: f64| (seconds > 0.0 && !frames.is_empty()).then(|| amount / seconds);
        Figures {
            streamer: streamer.to_owned(),
            error: String::new(),
            fps: per_second(frames.len() as f64),
            low_fps: percentile(&steps, 99.0).filter(|p| *p > 0.0).map(|p| 1000.0 / p),
            interval_p95: percentile(&steps, 95.0),
            interval_max: steps.last().copied(),
            hitches: count((2.0 * step).next_up(), stall),
            stalls: count(stall, f64::INFINITY),
            latency_p50: percentile(&latency, 50.0),
            latency_p95: percentile(&latency, 95.0),
            rtt: mean(self.ticks.iter().filter_map(|t| t.rtt_ms)),
            jitter: mean(jitter),
            loss: (packets > 0).then(|| lost as f64 / packets as f64 * 100.0),
            encode: mean(frames.iter().map(|f| f.encode_ms)).filter(|e| *e > 0.0),
            bitrate: per_second(frames.iter().map(|f| f64::from(f.bytes)).sum::<f64>() * 8.0 / 1e6),
            cpu: load(|l| l.cpu),
            streamer_cpu: load(|l| l.streamer_cpu),
            gpu_draw: mean(self.load.iter().map(|l| gpu(l, "3d"))).filter(|_| has_gpu),
            gpu_encode: mean(self.load.iter().map(|l| gpu(l, "encode").max(gpu(l, "codec")))).filter(|_| has_gpu),
            switch: Some(self.switch_ms / 1000.0),
            startup: Some(self.startup_ms / 1000.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    Overview,
    Smoothness,
    Latency,
    Load,
    Startup,
}

/// A figure of all streamers side by side.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub title: &'static str,
    /// Not all are alike.
    pub differ: bool,
    pub bars: Vec<Bar>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub streamer: String,
    pub value: String,
    /// Of the longest bar, from 0 to 1.
    pub share: f32,
    pub best: bool,
}

struct Measure(&'static str, &'static str, bool, fn(&Figures) -> Option<f64>);

/// The name, the unit, whether more is better, and the figure.
fn measures(topic: Topic) -> Vec<Measure> {
    const FPS: Measure = Measure("Average FPS", "", true, |f| f.fps);
    const LOW: Measure = Measure("1% low FPS", "", true, |f| f.low_fps);
    const LATENCY: Measure = Measure("Latency p95", " ms", false, |f| f.latency_p95);
    const ENCODE: Measure = Measure("Encode time", " ms", false, |f| f.encode);
    const BITRATE: Measure = Measure("Bitrate", " Mbps", true, |f| f.bitrate);
    const STARTUP: Measure = Measure("Startup", " s", false, |f| f.startup);
    match topic {
        Topic::Overview => vec![FPS, LOW, LATENCY, ENCODE, BITRATE, STARTUP],
        Topic::Smoothness => vec![
            FPS, LOW, Measure("Frame interval p95", " ms", false, |f| f.interval_p95), Measure("Longest interval", " ms", false, |f| f.interval_max),
            Measure("Hitches", "", false, |f| f.hitches), Measure("Stalls", "", false, |f| f.stalls),
        ],
        Topic::Latency => vec![
            Measure("Latency p50", " ms", false, |f| f.latency_p50), LATENCY, Measure("Round trip", " ms", false, |f| f.rtt),
            Measure("Network jitter", " ms", false, |f| f.jitter), Measure("Packet loss", "%", false, |f| f.loss), BITRATE,
        ],
        Topic::Load => vec![
            Measure("Computer CPU", "%", false, |f| f.cpu), Measure("Streamer CPU", "%", false, |f| f.streamer_cpu), Measure("GPU drawing", "%", false, |f| f.gpu_draw),
            Measure("GPU encoding", "%", false, |f| f.gpu_encode), ENCODE,
        ],
        Topic::Startup => vec![STARTUP, Measure("Streamer switch", " s", false, |f| f.switch)],
    }
}

impl Report {
    pub fn title(&self) -> String {
        self.at.with_timezone(&Local).format("%b %-d, %H:%M").to_string()
    }

    /// Figures nobody has are left out.
    pub fn compare(&self, topic: Topic) -> Vec<Comparison> {
        let compare = |Measure(title, unit, more, read): Measure| {
            let values: Vec<_> = self.results.iter().map(read).collect();
            let known = || values.iter().flatten().copied();
            let largest = known().reduce(f64::max)?;
            // A tenth of a second is much for a start.
            let digits = if unit == " s" { 2 } else { 1 };
            let text = |v: Option<f64>| v.map_or_else(|| "–".into(), |v| format!("{v:.digits$}{unit}"));
            let best = text(if more { Some(largest) } else { known().reduce(f64::min) });
            let differ = values.iter().any(|v| v.is_some() && text(*v) != best);
            let bar = |(figures, value): (&Figures, &Option<f64>)| Bar {
                streamer: streamer_name(&figures.streamer).to_owned(),
                value: text(*value),
                share: if largest > 0.0 { (value.unwrap_or_default() / largest) as f32 } else { 0.0 },
                best: value.is_some() && text(*value) == best,
            };
            Some(Comparison { title, differ, bars: self.results.iter().zip(&values).map(bar).collect() })
        };
        measures(topic).into_iter().filter_map(compare).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 60 a second for two seconds, with one pause of 200 ms.
    fn recording() -> Recording {
        let mut at = 1_000_000;
        let mut frames = Vec::new();
        for number in 0..110 {
            at += if number == 50 { 200_000 } else { 16_667 };
            frames.push(Frame { bytes: 25_000, encode_ms: 2.5, complete: at - 1000, decoded: at, captured: at + 7_000_000 });
        }
        Recording { start: 1_000_000, end: 3_000_000, fps: 60, frames, switch_ms: 1500.0, startup_ms: 900.0, ..Default::default() }
    }

    #[test]
    fn a_pause_shows_in_the_figures() {
        let figures = recording().figures("sunshine");
        assert_eq!((figures.fps, figures.stalls, figures.hitches), (Some(55.0), Some(1.0), Some(0.0)));
        assert!((figures.interval_max.unwrap() - 200.0).abs() < 0.01 && figures.interval_p95.unwrap() < 17.0);
        assert!((figures.bitrate.unwrap() - 11.0).abs() < 0.01 && figures.jitter.unwrap() < 0.01);
        assert_eq!((figures.encode, figures.startup), (Some(2.5), Some(0.9)));
        assert_eq!((figures.latency_p95, figures.loss, figures.cpu), (None, None, None), "not measured is not zero");
        let nothing = Recording::default().figures("x");
        assert_eq!((nothing.fps, nothing.low_fps, nothing.stalls), (None, None, None));
    }

    #[test]
    fn latency_follows_the_drift_of_the_clocks() {
        let clocks = [Clock { at: 1_000_000, ahead: 50_000.0 }, Clock { at: 2_000_000, ahead: 60_000.0 }];
        // Drawn 20 ms before, by the machine's clock.
        let drawn = |at: i64, ahead: i64| (at, ((at + ahead - 20_000) / 100) as u32);
        let found = latencies(&[drawn(1_000_000, 50_000), drawn(1_500_000, 55_000), drawn(3_000_000, 60_000), (1_000_000, 1)], &clocks);
        assert_eq!(found[..3], [20.0, 20.0, 20.0]);
        assert!(latencies(&[(1, 1)], &[]).is_empty());
    }

    #[test]
    fn the_best_is_marked_and_the_unknown_left_out() {
        let figures = |streamer: &str, fps, latency| Figures { streamer: streamer.into(), fps: Some(fps), latency_p95: latency, ..Default::default() };
        let report = Report { at: Utc::now(), machine: String::new(), setup: String::new(), fps: 120, results: vec![figures("sunshine", 120.0, Some(40.0)), figures("rustshine", 120.01, Some(20.0)), figures("vibepollo", 60.0, None)] };
        let all = report.compare(Topic::Overview);
        assert_eq!(all.iter().map(|c| c.title).collect::<Vec<_>>(), ["Average FPS", "Latency p95"]);
        assert_eq!(all[0].bars.iter().map(|b| b.best).collect::<Vec<_>>(), [true, true, false], "what reads alike is alike");
        assert!(all[0].differ);
        let latency = &all[1].bars;
        assert_eq!((latency[1].best, latency[1].share, latency[1].value.as_str(), latency[2].value.as_str()), (true, 0.5, "20.0 ms", "–"));
        let alone = Report { results: vec![figures("sunshine", 60.0, None)], ..report };
        assert!(!alone.compare(Topic::Overview)[0].differ);
    }

    #[test]
    fn the_newest_reports_are_kept() {
        let folder = tempfile::tempdir().unwrap();
        let storage = Storage::open(folder.path()).unwrap();
        let mut history = History::default();
        for fps in 0..KEPT as u32 + 2 {
            history.add(Report { at: Utc::now(), machine: "m".into(), setup: "s".into(), fps, results: Vec::new() }, &storage).unwrap();
        }
        let loaded: History = storage.load(FILE);
        assert_eq!((loaded.reports.len(), loaded.reports[0].fps), (KEPT, KEPT as u32 + 1));
    }
}
