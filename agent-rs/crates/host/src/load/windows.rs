//! The performance counters of Windows.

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
