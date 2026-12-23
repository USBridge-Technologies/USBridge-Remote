//! How busy this computer is. Nobody measures while nobody asks.

use std::{io, sync::{Arc, Mutex, PoisonError}, thread, time::{Duration, Instant}};

const EACH: Duration = Duration::from_secs(5);
const IDLE: Duration = Duration::from_secs(60);

/// In percent. What is not known is nothing, not zero.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Load {
    pub cpu: f64,
    pub gpu: Option<f64>,
    /// The part of the graphics card that makes video.
    pub encoder: Option<f64>,
}

#[derive(Default)]
struct State {
    working: bool,
    asked: Option<Instant>,
    latest: Option<Load>,
}

#[derive(Default)]
pub struct Watch(Arc<Mutex<State>>);

fn lock(state: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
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
        state.latest
    }
}

fn measure(state: &Mutex<State>) -> io::Result<()> {
    let mut meter = system::Meter::new()?;
    let mut wait = Duration::from_secs(1);
    loop {
        thread::sleep(wait);
        wait = EACH;
        let load = meter.read();
        let mut state = lock(state);
        state.latest = load.ok().or(state.latest);
        if state.asked.is_none_or(|at| at.elapsed() > IDLE) {
            *state = State::default();
            return Ok(());
        }
    }
}

#[cfg(windows)]
mod system {
    use std::{collections::HashMap, io, ptr};

    use windows_sys::{Win32::System::Performance::{PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW}, core::PCWSTR, w};

    use super::Load;

    /// Counters of the system, the same the Task Manager shows.
    pub struct Meter {
        query: PDH_HQUERY,
        cpu: PDH_HCOUNTER,
        gpu: Option<PDH_HCOUNTER>,
    }

    fn check(what: &str, status: u32) -> io::Result<()> {
        if status == 0 { Ok(()) } else { Err(io::Error::other(format!("{what}: {status:#x}"))) }
    }

    impl Meter {
        pub fn new() -> io::Result<Self> {
            let mut query = ptr::null_mut();
            // SAFETY: `query` has a valid place.
            check("PdhOpenQuery", unsafe { PdhOpenQueryW(ptr::null(), 0, &raw mut query) })?;
            let mut meter = Self { query, cpu: ptr::null_mut(), gpu: None };
            meter.cpu = meter.add(w!(r"\Processor(_Total)\% Processor Time"))?;
            // Old systems and some machines without a card have none.
            meter.gpu = meter.add(w!(r"\GPU Engine(*)\Utilization Percentage")).ok();
            // SAFETY: the query is open. Rates need two looks.
            unsafe { PdhCollectQueryData(meter.query) };
            Ok(meter)
        }

        fn add(&self, path: PCWSTR) -> io::Result<PDH_HCOUNTER> {
            let mut counter = ptr::null_mut();
            // SAFETY: the query is open, the path ends with zero.
            check("PdhAddEnglishCounter", unsafe { PdhAddEnglishCounterW(self.query, path, 0, &raw mut counter) })?;
            Ok(counter)
        }

        pub fn read(&mut self) -> io::Result<Load> {
            // SAFETY: the query is open.
            check("PdhCollectQueryData", unsafe { PdhCollectQueryData(self.query) })?;
            let cpu = values(self.cpu)?.first().map_or(0.0, |(_, value)| *value);
            // Every program has its own share of an engine.
            let mut engines: HashMap<String, f64> = HashMap::new();
            for (name, value) in self.gpu.map(values).transpose()?.unwrap_or_default() {
                if let Some(engine) = super::engine(&name) {
                    *engines.entry(engine.to_lowercase()).or_default() += value;
                }
            }
            let most = |is: fn(&str) -> bool| engines.iter().filter(|(name, _)| name.split_once("_engtype_").is_some_and(|(_, kind)| is(kind))).map(|(_, v)| v.min(100.0)).reduce(f64::max);
            Ok(Load {
                cpu,
                gpu: most(|kind| kind == "3d"),
                // Some cards have one engine for both ways.
                encoder: most(|kind| kind.contains("encode")).or_else(|| most(|kind| kind.starts_with("video codec"))),
            })
        }
    }

    impl Drop for Meter {
        fn drop(&mut self) {
            // SAFETY: closed once.
            unsafe { PdhCloseQuery(self.query) };
        }
    }

    fn values(counter: PDH_HCOUNTER) -> io::Result<Vec<(String, f64)>> {
        let (mut size, mut count) = (0, 0);
        // SAFETY: with no place for them it only tells how many there are.
        let status = unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &raw mut size, &raw mut count, ptr::null_mut()) };
        if status == 0 {
            return Ok(Vec::new());
        }
        if status != PDH_MORE_DATA {
            check("PdhGetFormattedCounterArray", status)?;
        }
        // The names are behind the values, in the same piece.
        let mut items: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = Vec::with_capacity((size as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()));
        // SAFETY: there are `size` bytes.
        check("PdhGetFormattedCounterArray", unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &raw mut size, &raw mut count, items.as_mut_ptr()) })?;
        // SAFETY: the system filled in `count` values.
        unsafe { items.set_len(count as usize) };
        let name = |mut at: *const u16| {
            let mut text = Vec::new();
            // SAFETY: names end with zero and live as long as `items`.
            while let unit @ 1.. = unsafe { *at } {
                text.push(unit);
                at = unsafe { at.add(1) };
            }
            String::from_utf16_lossy(&text)
        };
        // SAFETY: a number was asked for.
        Ok(items.iter().filter(|i| i.FmtValue.CStatus == 0).map(|i| (name(i.szName), unsafe { i.FmtValue.Anonymous.doubleValue })).collect())
    }
}

/// The engine in `pid_4_luid_0x0_0x1_phys_0_eng_3_engtype_VideoEncode`.
#[cfg_attr(not(windows), allow(dead_code))]
fn engine(name: &str) -> Option<&str> {
    name.strip_prefix("pid_")?.split_once('_').map(|(_, engine)| engine)
}

#[cfg(target_os = "linux")]
mod system {
    use std::{collections::HashMap, fs, io, process::Command, time::Instant};

    use super::Load;

    pub struct Meter {
        cpu: (u64, u64),
        nvidia: bool,
        engines: HashMap<(String, String), u64>,
        at: Instant,
    }

    impl Meter {
        pub fn new() -> io::Result<Self> {
            let nvidia = nvidia().is_some();
            Ok(Self { cpu: super::cpu_time(&fs::read_to_string("/proc/stat")?), nvidia, engines: if nvidia { HashMap::new() } else { engines() }, at: Instant::now() })
        }

        pub fn read(&mut self) -> io::Result<Load> {
            let now = super::cpu_time(&fs::read_to_string("/proc/stat")?);
            let (busy, all) = (now.0.saturating_sub(self.cpu.0), now.1.saturating_sub(self.cpu.1));
            self.cpu = now;
            let cpu = if all == 0 { 0.0 } else { 100.0 * busy as f64 / all as f64 };
            if self.nvidia {
                let (gpu, encoder) = nvidia().unwrap_or_default();
                return Ok(Load { cpu, gpu, encoder });
            }
            let engines = engines();
            let time = self.at.elapsed().as_nanos() as f64;
            let share = |kinds: &[&str]| {
                let used = engines.iter().filter(|((_, kind), _)| kinds.contains(&kind.as_str())).filter_map(|(key, now)| Some(now.saturating_sub(*self.engines.get(key)?) as f64));
                used.reduce(|a, b| a + b).map(|used| (100.0 * used / time).min(100.0))
            };
            let load = Load {
                cpu,
                gpu: share(&["render", "gfx", "rcs", "ccs", "compute"]).into_iter().chain(amd()).reduce(f64::max),
                encoder: share(&["video", "vcs", "enc", "enc_1", "vcn"]),
            };
            (self.engines, self.at) = (engines, Instant::now());
            Ok(load)
        }
    }

    fn nvidia() -> Option<(Option<f64>, Option<f64>)> {
        let output = Command::new("nvidia-smi").args(["--query-gpu=utilization.gpu,utilization.encoder", "--format=csv,noheader,nounits"]).output().ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let (gpu, encoder) = text.lines().next()?.split_once(',')?;
        Some((gpu.trim().parse().ok(), encoder.trim().parse().ok()))
    }

    fn amd() -> Option<f64> {
        let cards = fs::read_dir("/sys/class/drm").ok()?;
        cards.flatten().filter_map(|c| fs::read_to_string(c.path().join("device/gpu_busy_percent")).ok()?.trim().parse().ok()).reduce(f64::max)
    }

    /// How long each program has used each engine of a card, in nanoseconds.
    /// Only of this user's programs.
    fn engines() -> HashMap<(String, String), u64> {
        let mut all = HashMap::new();
        for process in fs::read_dir("/proc").into_iter().flatten().flatten().filter(|p| p.file_name().to_string_lossy().starts_with(|c: char| c.is_ascii_digit())) {
            for open in fs::read_dir(process.path().join("fd")).into_iter().flatten().flatten() {
                if fs::read_link(open.path()).is_ok_and(|to| to.starts_with("/dev/dri/"))
                    && let Ok(text) = fs::read_to_string(process.path().join("fdinfo").join(open.file_name()))
                {
                    all.extend(super::drm_engines(&text));
                }
            }
        }
        all
    }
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
mod system {
    use std::{io, process::Command};

    use super::Load;

    pub struct Meter;

    impl Meter {
        pub fn new() -> io::Result<Self> {
            Ok(Self)
        }

        pub fn read(&mut self) -> io::Result<Load> {
            let output = Command::new("ps").args(["-A", "-o", "%cpu="]).output()?;
            let used: f64 = String::from_utf8_lossy(&output.stdout).lines().filter_map(|l| l.trim().parse::<f64>().ok()).sum();
            let cores = std::thread::available_parallelism()?.get() as f64;
            let cards = Command::new("ioreg").args(["-r", "-d", "1", "-c", "IOAccelerator"]).output()?;
            Ok(Load { cpu: (used / cores).min(100.0), gpu: super::ioreg_gpu(&String::from_utf8_lossy(&cards.stdout)), encoder: None })
        }
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn ioreg_gpu(text: &str) -> Option<f64> {
    text.split("\"Device Utilization %\"").skip(1).filter_map(|rest| rest.trim_start_matches([' ', '=']).split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()).reduce(f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_systems_say() {
        assert_eq!(engine("pid_4_luid_0x0_0x1_phys_0_eng_3_engtype_VideoEncode"), Some("luid_0x0_0x1_phys_0_eng_3_engtype_VideoEncode"));
        assert_eq!(engine("_Total"), None);
        assert_eq!(cpu_time("cpu  10 0 5 80 5 0 0 0 0 0\ncpu0 1 1 1 1\n"), (15, 100));
        assert_eq!(cpu_time(""), (0, 0));
        let info = "pos:\t0\ndrm-pdev:\t0000:01:00.0\ndrm-client-id:\t7\ndrm-engine-gfx:\t123 ns\ndrm-engine-capacity-gfx:\t2\n";
        assert_eq!(drm_engines(info), [(("0000:01:00.0/7".into(), "gfx".into()), 123)]);
        assert_eq!(ioreg_gpu(r#"{"Device Utilization %"=12,"x"=1} {"Device Utilization %" = 40}"#), Some(40.0));
        assert_eq!(ioreg_gpu(""), None);
    }

    #[test]
    fn this_computer_is_measured() {
        let mut meter = system::Meter::new().unwrap();
        thread::sleep(Duration::from_millis(300));
        let load = meter.read().unwrap();
        println!("{load:?}");
        assert!((0.0..=100.0).contains(&load.cpu) && load.gpu.is_none_or(|g| (0.0..=100.0).contains(&g)), "{load:?}");
    }
}
