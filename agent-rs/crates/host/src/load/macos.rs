//! `ps` and `ioreg`.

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
