//! How busy this computer is. Nobody measures while nobody asks.

use std::{collections::BTreeMap, io, sync::{Arc, Mutex, PoisonError, mpsc}, thread::{self, JoinHandle}, time::{Duration, Instant}};

use serde::Serialize;

const EACH: Duration = Duration::from_secs(5);
const IDLE: Duration = Duration::from_secs(60);
/// How often it is written down during a recording.
pub const OFTEN: Duration = Duration::from_millis(500);
/// Whoever wanted the recording is gone if it gets longer.
const LONGEST: Duration = Duration::from_secs(30 * 60);

/// Busy parts of graphics cards, in percent: `3d`, `encode`, `decode`, and
/// `codec` where one part does both. What is not known is missing, not zero.
pub type Parts = BTreeMap<&'static str, f64>;

/// In percent of the whole computer.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Load {
    pub cpu: f64,
    /// Of it, what streamers use.
    pub streamer_cpu: f64,
    #[serde(skip_serializing_if = "Parts::is_empty")]
    pub gpu: Parts,
    #[serde(skip_serializing_if = "Parts::is_empty")]
    pub streamer_gpu: Parts,
}

impl Load {
    pub fn drawing(&self) -> Option<f64> {
        self.gpu.get("3d").copied()
    }

    /// The part of the graphics card that makes video.
    pub fn encoding(&self) -> Option<f64> {
        self.gpu.get("encode").or_else(|| self.gpu.get("codec")).copied()
    }
}

/// By its program: a streamer, or one of its helpers.
fn is_streamer(program: &str) -> bool {
    const KNOWN: [&str; 7] = ["sunshine", "vibepollo", "butterpollo", "usbridge-streamer", "punktfunk-host", "punktfunk-encode-worker", "punktfunk-capture-worker"];
    let name = program.rsplit(['/', '\\']).next().unwrap_or_default();
    // Windows counts programs with the same name.
    let name = name.split_once('#').map_or(name, |(name, _)| name).to_lowercase();
    KNOWN.contains(&name.strip_suffix(".exe").unwrap_or(&name))
}

#[derive(Default)]
struct State {
    working: bool,
    asked: Option<Instant>,
    latest: Option<Load>,
}

#[derive(Default)]
pub struct Watch(Arc<Mutex<State>>);

fn lock<T>(state: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Watch {
    /// What was measured last; nothing yet for the first who asks.
    pub fn latest(&self) -> Option<Load> {
        let mut state = lock(&self.0);
        state.asked = Some(Instant::now());
        if !state.working {
            state.working = true;
            let shared = self.0.clone();
            thread::spawn(move || {
                if let Err(error) = measure(&shared) {
                    // It would not work the next time either.
                    tracing::warn!(target: "load", %error, "nobody knows how busy this computer is");
                }
            });
        }
        state.latest.clone()
    }
}

fn measure(state: &Mutex<State>) -> io::Result<()> {
    let mut meter = system::Meter::new(EACH)?;
    let mut wait = Duration::from_secs(1);
    loop {
        thread::sleep(wait);
        wait = EACH;
        let load = meter.read();
        let mut state = lock(state);
        if let Ok(load) = load {
            state.latest = Some(load);
        }
        if state.asked.is_none_or(|at| at.elapsed() > IDLE) {
            *state = State::default();
            return Ok(());
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sample {
    /// Milliseconds since the start.
    pub at_ms: u64,
    #[serde(flatten)]
    pub load: Load,
}

/// Writes down how busy it is until it is told to stop.
pub struct Recording {
    stop: mpsc::Sender<()>,
    work: JoinHandle<io::Result<Vec<Sample>>>,
}

impl Recording {
    pub fn start() -> Self {
        let (stop, stopped) = mpsc::channel();
        Self { stop, work: thread::spawn(move || record(&stopped)) }
    }

    /// An error only if there is nothing to show.
    pub fn stop(self) -> io::Result<Vec<Sample>> {
        drop(self.stop);
        self.work.join().unwrap_or_else(|_| Err(io::Error::other("the measurement broke off")))
    }
}

fn record(stopped: &mpsc::Receiver<()>) -> io::Result<Vec<Sample>> {
    let mut meter = system::Meter::new(OFTEN)?;
    let start = Instant::now();
    let (mut samples, mut trouble) = (Vec::new(), None);
    let mut next = start + OFTEN;
    while start.elapsed() < LONGEST && stopped.recv_timeout(next.saturating_duration_since(Instant::now())) == Err(mpsc::RecvTimeoutError::Timeout) {
        match meter.read() {
            Ok(load) => samples.push(Sample { at_ms: start.elapsed().as_millis() as u64, load }),
            Err(error) => trouble = Some(error),
        }
        next = (next + OFTEN).max(Instant::now());
    }
    match trouble {
        Some(error) if samples.is_empty() => Err(error),
        _ => Ok(samples),
    }
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;

/// The program and the engine in
/// `pid_4_luid_0x0_0x1_phys_0_eng_3_engtype_VideoEncode`.
#[cfg_attr(not(windows), allow(dead_code))]
fn engine(name: &str) -> Option<(u32, &str)> {
    let (program, engine) = name.strip_prefix("pid_")?.split_once('_')?;
    Some((program.parse().ok()?, engine))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn part_on_windows(engine: &str) -> Option<&'static str> {
    match engine {
        "3d" => Some("3d"),
        "copy" => Some("copy"),
        _ if engine.contains("encode") => Some("encode"),
        _ if engine.contains("decode") => Some("decode"),
        _ if engine.starts_with("video codec") => Some("codec"),
        _ => None,
    }
}

/// Intel's video engine does both, and encodes here.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn part_on_linux(engine: &str) -> Option<&'static str> {
    match engine {
        "render" | "gfx" | "rcs" | "ccs" | "compute" => Some("3d"),
        "video" | "vcs" | "enc" | "enc_1" | "vcn" => Some("encode"),
        "dec" | "jpeg" => Some("decode"),
        "copy" | "bcs" | "dma" | "video-enhance" | "vecs" => Some("copy"),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as system;

/// What a program has used of the processor, in ticks.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn program_time(stat: &str) -> Option<u64> {
    // Its name may have anything in it.
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
    Some(fields.next()?.parse::<u64>().ok()? + fields.next()?.parse::<u64>().ok()?)
}

/// Busy and all time of the processors, in ticks.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn cpu_time(stat: &str) -> (u64, u64) {
    let ticks: Vec<u64> = stat.lines().next().unwrap_or_default().split_whitespace().skip(1).filter_map(|n| n.parse().ok()).collect();
    let all: u64 = ticks.iter().sum();
    // Idle, and waiting for a disk.
    (all - ticks.iter().skip(3).take(2).sum::<u64>(), all)
}

/// `drm-engine-…` lines, each with the client it belongs to.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn drm_engines(text: &str) -> Vec<((String, String), u64)> {
    let fields = || text.lines().filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim(), v.trim()));
    let of = |name: &str| fields().find(|(k, _)| *k == name).map(|(_, v)| v);
    let Some(client) = of("drm-client-id") else { return Vec::new() };
    let client = format!("{}/{client}", of("drm-pdev").unwrap_or_default());
    fields().filter_map(|(k, v)| Some(((client.clone(), k.strip_prefix("drm-engine-")?.to_owned()), v.strip_suffix(" ns")?.parse().ok()?))).collect()
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as system;

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn ioreg_gpu(text: &str) -> Option<f64> {
    text.split("\"Device Utilization %\"").skip(1).filter_map(|rest| rest.trim_start_matches([' ', '=']).split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()).reduce(f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_systems_say() {
        assert_eq!(engine("pid_4_luid_0x0_0x1_phys_0_eng_3_engtype_VideoEncode"), Some((4, "luid_0x0_0x1_phys_0_eng_3_engtype_VideoEncode")));
        assert_eq!(engine("_Total"), None);
        assert_eq!(cpu_time("cpu  10 0 5 80 5 0 0 0 0 0\ncpu0 1 1 1 1\n"), (15, 100));
        assert_eq!(cpu_time(""), (0, 0));
        assert_eq!(program_time("12 (a b) c) S 1 1 1 0 -1 0 0 0 0 0 70 30 0 0 20"), Some(100));
        assert!(["sunshine#2", "usbridge-streamer.exe", "/usr/bin/vibepollo", r"C:\x\Punktfunk-Host.exe"].into_iter().all(is_streamer));
        assert!(!is_streamer("sunshine-tray") && !is_streamer(""));
        assert_eq!((part_on_windows("videoencode"), part_on_windows("video codec 0"), part_on_linux("vcs")), (Some("encode"), Some("codec"), Some("encode")));
        let info = "pos:\t0\ndrm-pdev:\t0000:01:00.0\ndrm-client-id:\t7\ndrm-engine-gfx:\t123 ns\ndrm-engine-capacity-gfx:\t2\n";
        assert_eq!(drm_engines(info), [(("0000:01:00.0/7".into(), "gfx".into()), 123)]);
        assert_eq!(ioreg_gpu(r#"{"Device Utilization %"=12,"x"=1} {"Device Utilization %" = 40}"#), Some(40.0));
        assert_eq!(ioreg_gpu(""), None);
    }

    #[test]
    fn this_computer_is_measured() {
        let recording = Recording::start();
        thread::sleep(OFTEN * 5 / 2);
        let samples = recording.stop().unwrap();
        println!("{samples:?}");
        assert!((1..=2).contains(&samples.len()));
        for Sample { load, .. } in &samples {
            assert!((0.0..=100.0).contains(&load.cpu) && load.gpu.values().all(|g| (0.0..=100.0).contains(g)), "{load:?}");
            assert!(load.streamer_cpu >= 0.0);
        }
        assert!(serde_json::to_value(&samples[0]).unwrap()["cpu"].is_number());
    }
}
