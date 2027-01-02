//! `/proc`, and what the drivers of graphics cards tell.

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
