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
mod system {
    use std::{collections::{HashMap, HashSet}, io, ptr, time::Duration};

    use windows_sys::{Win32::System::Performance::{PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW}, core::PCWSTR, w};

    use super::{Load, Parts, is_streamer};

    /// Counters of the system, the same the Task Manager shows.
    pub struct Meter {
        query: PDH_HQUERY,
        cpu: PDH_HCOUNTER,
        programs: PDH_HCOUNTER,
        ids: PDH_HCOUNTER,
        gpu: Option<PDH_HCOUNTER>,
        cores: f64,
    }

    fn check(what: &str, status: u32) -> io::Result<()> {
        if status == 0 { Ok(()) } else { Err(io::Error::other(format!("{what}: {status:#x}"))) }
    }

    impl Meter {
        pub fn new(_: Duration) -> io::Result<Self> {
            let mut query = ptr::null_mut();
            // SAFETY: `query` has a valid place.
            check("PdhOpenQuery", unsafe { PdhOpenQueryW(ptr::null(), 0, &raw mut query) })?;
            let cores = std::thread::available_parallelism()?.get() as f64;
            let mut meter = Self { query, cpu: ptr::null_mut(), programs: ptr::null_mut(), ids: ptr::null_mut(), gpu: None, cores };
            meter.cpu = meter.add(w!(r"\Processor(_Total)\% Processor Time"))?;
            meter.programs = meter.add(w!(r"\Process(*)\% Processor Time"))?;
            meter.ids = meter.add(w!(r"\Process(*)\ID Process"))?;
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
            let of_streamers = |counter| values(counter).unwrap_or_default().into_iter().filter(|(name, _)| is_streamer(name)).map(|(_, value)| value);
            let streamer_cpu = of_streamers(self.programs).sum::<f64>() / self.cores;
            let streamers: HashSet<u32> = of_streamers(self.ids).map(|id| id as u32).collect();
            // Every program has its own share of an engine.
            let mut engines: HashMap<String, (f64, f64)> = HashMap::new();
            for (name, value) in self.gpu.map(values).transpose()?.unwrap_or_default() {
                if let Some((program, engine)) = super::engine(&name) {
                    let (all, streamer) = engines.entry(engine.to_lowercase()).or_default();
                    *all += value;
                    *streamer += if streamers.contains(&program) { value } else { 0.0 };
                }
            }
            // The busiest of each kind counts.
            let (mut gpu, mut streamer_gpu) = (Parts::new(), Parts::new());
            for (name, (all, streamer)) in &engines {
                let Some(part) = name.split_once("_engtype_").and_then(|(_, kind)| super::part_on_windows(kind)) else { continue };
                for (parts, value) in [(&mut gpu, all), (&mut streamer_gpu, streamer)] {
                    let most = parts.entry(part).or_default();
                    *most = most.max(value.min(100.0));
                }
            }
            Ok(Load { cpu: cpu.min(100.0), streamer_cpu, gpu, streamer_gpu })
        }
    }

    impl Drop for Meter {
        fn drop(&mut self) {
            // SAFETY: closed once.
            unsafe { PdhCloseQuery(self.query) };
        }
    }

    /// `PDH_FMT_NOCAP100`: more than one core of the processor is more than a
    /// hundred.
    const FORMAT: u32 = PDH_FMT_DOUBLE | 0x8000;

    fn values(counter: PDH_HCOUNTER) -> io::Result<Vec<(String, f64)>> {
        let (mut size, mut count) = (0, 0);
        // SAFETY: with no place for them it only tells how many there are.
        let status = unsafe { PdhGetFormattedCounterArrayW(counter, FORMAT, &raw mut size, &raw mut count, ptr::null_mut()) };
        if status == 0 {
            return Ok(Vec::new());
        }
        if status != PDH_MORE_DATA {
            check("PdhGetFormattedCounterArray", status)?;
        }
        // The names are behind the values, in the same piece.
        let mut items: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = Vec::with_capacity((size as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()));
        // SAFETY: there are `size` bytes.
        check("PdhGetFormattedCounterArray", unsafe { PdhGetFormattedCounterArrayW(counter, FORMAT, &raw mut size, &raw mut count, items.as_mut_ptr()) })?;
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
mod system {
    use std::{collections::HashMap, fs, io::{self, BufRead, BufReader}, mem, path::Path, process::{Child, Command, Stdio}, sync::{Arc, Mutex}, thread, time::{Duration, Instant}};

    use super::{Load, Parts, is_streamer, lock, part_on_linux};

    pub struct Meter {
        cpu: (u64, u64),
        /// What each streamer has used of the processor.
        streamers: HashMap<u32, u64>,
        nvidia: Option<Nvidia>,
        engines: Engines,
        at: Instant,
    }

    impl Meter {
        pub fn new(each: Duration) -> io::Result<Self> {
            let nvidia = Nvidia::start(each).ok();
            let engines = if nvidia.is_some() { Engines::new() } else { engines() };
            Ok(Self { cpu: super::cpu_time(&fs::read_to_string("/proc/stat")?), streamers: streamers(), nvidia, engines, at: Instant::now() })
        }

        pub fn read(&mut self) -> io::Result<Load> {
            let cpu = super::cpu_time(&fs::read_to_string("/proc/stat")?);
            let before = mem::replace(&mut self.cpu, cpu);
            let all = cpu.1.saturating_sub(before.1);
            let share = |used: u64| if all == 0 { 0.0 } else { (100.0 * used as f64 / all as f64).min(100.0) };
            let streamers = streamers();
            let used = streamers.iter().filter_map(|(id, now)| Some(now.saturating_sub(*self.streamers.get(id)?))).sum();
            self.streamers = streamers;
            let mut load = Load { cpu: share(cpu.0.saturating_sub(before.0)), streamer_cpu: share(used), ..Load::default() };
            if let Some(nvidia) = &self.nvidia {
                (load.gpu, load.streamer_gpu) = lock(&nvidia.told).clone();
                return Ok(load);
            }
            let engines = engines();
            let time = self.at.elapsed().as_nanos() as f64;
            for (key, (now, streamer)) in &engines {
                let (Some((before, _)), Some(part)) = (self.engines.get(key), part_on_linux(&key.1)) else { continue };
                let busy = 100.0 * now.saturating_sub(*before) as f64 / time;
                for (parts, busy) in [(&mut load.gpu, busy), (&mut load.streamer_gpu, if *streamer { busy } else { 0.0 })] {
                    let all = parts.entry(part).or_default();
                    *all = (*all + busy).min(100.0);
                }
            }
            if let Some(busy) = amd() {
                let drawing = load.gpu.entry("3d").or_default();
                *drawing = drawing.max(busy);
            }
            (self.engines, self.at) = (engines, Instant::now());
            Ok(load)
        }
    }

    fn processes() -> impl Iterator<Item = (u32, std::path::PathBuf)> {
        fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|p| Some((p.file_name().to_str()?.parse().ok()?, p.path())))
    }

    /// The name the kernel has for it is cut short.
    fn runs_streamer(process: &Path) -> bool {
        let started_as = fs::read(process.join("cmdline")).unwrap_or_default();
        is_streamer(&String::from_utf8_lossy(started_as.split(|b| *b == 0).next().unwrap_or_default()))
    }

    fn streamers() -> HashMap<u32, u64> {
        processes().filter(|(_, p)| runs_streamer(p)).filter_map(|(id, p)| Some((id, super::program_time(&fs::read_to_string(p.join("stat")).ok()?)?))).collect()
    }

    /// Starting its tool again and again would cost more than what is measured.
    struct Nvidia {
        tools: Vec<Child>,
        told: Arc<Mutex<(Parts, Parts)>>,
    }

    impl Nvidia {
        fn start(each: Duration) -> io::Result<Self> {
            let mut new = Self { tools: Vec::new(), told: Arc::default() };
            new.follow(&["--query-gpu=utilization.gpu,utilization.encoder,utilization.decoder", "--format=csv,noheader,nounits", "-lms", &each.as_millis().to_string()], |line, told| {
                let of: Vec<Option<f64>> = line.split(',').map(|v| v.trim().parse().ok()).collect();
                told.0 = ["3d", "encode", "decode"].into_iter().zip(of).filter_map(|(part, value)| Some((part, value?))).collect();
            })?;
            new.follow(&["pmon", "-s", "u", "-d", &each.as_secs().clamp(1, 10).to_string()], |line, told| match line.split_whitespace().collect::<Vec<_>>().as_slice() {
                // Each round begins with it.
                ["#", "gpu", ..] => told.1 = [("3d", 0.0), ("encode", 0.0), ("decode", 0.0)].into(),
                [_, id, _, drawing, _, encoding, decoding, .., name] if is_streamer(name) || runs_streamer(&Path::new("/proc").join(id)) => {
                    for (part, value) in [("3d", drawing), ("encode", encoding), ("decode", decoding)] {
                        *told.1.entry(part).or_default() += value.parse::<f64>().unwrap_or_default();
                    }
                }
                _ => {}
            })?;
            Ok(new)
        }

        fn follow(&mut self, arguments: &[&str], read: fn(&str, &mut (Parts, Parts))) -> io::Result<()> {
            let mut tool = Command::new("nvidia-smi").args(arguments).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
            let output = tool.stdout.take();
            self.tools.push(tool);
            let told = self.told.clone();
            thread::spawn(move || output.into_iter().flat_map(|o| BufReader::new(o).lines()).map_while(Result::ok).for_each(|line| read(&line, &mut lock(&told))));
            Ok(())
        }
    }

    impl Drop for Nvidia {
        fn drop(&mut self) {
            for tool in &mut self.tools {
                let _ = tool.kill();
                let _ = tool.wait();
            }
        }
    }

    fn amd() -> Option<f64> {
        let cards = fs::read_dir("/sys/class/drm").ok()?;
        cards.flatten().filter_map(|c| fs::read_to_string(c.path().join("device/gpu_busy_percent")).ok()?.trim().parse().ok()).reduce(f64::max)
    }

    /// How long each program has used each engine of a card, in nanoseconds,
    /// and if it is a streamer.
    type Engines = HashMap<(String, String), (u64, bool)>;

    /// Only of this user's programs.
    fn engines() -> Engines {
        let mut all = Engines::new();
        for (_, process) in processes() {
            let mut streamer = None;
            for open in fs::read_dir(process.join("fd")).into_iter().flatten().flatten() {
                if fs::read_link(open.path()).is_ok_and(|to| to.starts_with("/dev/dri/"))
                    && let Ok(text) = fs::read_to_string(process.join("fdinfo").join(open.file_name()))
                {
                    let streamer = *streamer.get_or_insert_with(|| runs_streamer(&process));
                    for (key, time) in super::drm_engines(&text) {
                        let known = all.entry(key).or_insert((time, false));
                        known.1 |= streamer;
                    }
                }
            }
        }
        all
    }
}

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
mod system {
    use std::{io, process::Command, time::Duration};

    use super::{Load, is_streamer};

    pub struct Meter {
        cores: f64,
    }

    impl Meter {
        pub fn new(_: Duration) -> io::Result<Self> {
            Ok(Self { cores: std::thread::available_parallelism()?.get() as f64 })
        }

        pub fn read(&mut self) -> io::Result<Load> {
            let output = Command::new("ps").args(["-A", "-o", "%cpu=,comm="]).output()?;
            let (mut cpu, mut streamer_cpu) = (0.0, 0.0);
            for (used, program) in String::from_utf8_lossy(&output.stdout).lines().filter_map(|l| l.trim().split_once(' ')) {
                let used = used.parse::<f64>().unwrap_or_default() / self.cores;
                cpu += used;
                streamer_cpu += if is_streamer(program.trim()) { used } else { 0.0 };
            }
            let cards = Command::new("ioreg").args(["-r", "-d", "1", "-c", "IOAccelerator"]).output()?;
            let gpu = super::ioreg_gpu(&String::from_utf8_lossy(&cards.stdout)).map(|busy| ("3d", busy));
            Ok(Load { cpu: cpu.min(100.0), streamer_cpu, gpu: gpu.into_iter().collect(), ..Load::default() })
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
