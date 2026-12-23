//! Memory, disk, network and how long this computer has been on.

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Stats {
    pub uptime: Duration,
    pub memory_used: u64,
    pub memory: u64,
    /// Of the disk the system is on.
    pub disk_used: u64,
    pub disk: u64,
}

/// Starts programs on macOS: not for the async threads.
pub fn read() -> Stats {
    system::read()
}

/// How much goes over the network.
#[derive(Default)]
pub struct Traffic {
    before: Option<(Instant, u64)>,
    last: u64,
}

impl Traffic {
    /// Bits in a second, since it was asked the last time.
    pub fn bits(&mut self) -> u64 {
        self.count(system::bytes(), Instant::now())
    }

    fn count(&mut self, bytes: u64, now: Instant) -> u64 {
        let Some((at, before)) = self.before else {
            self.before = Some((now, bytes));
            return 0;
        };
        let time = now.duration_since(at);
        // Several clients may ask at the same moment.
        if time >= Duration::from_secs(1) {
            self.last = (bytes.saturating_sub(before) as f64 * 8.0 / time.as_secs_f64()) as u64;
            self.before = Some((now, bytes));
        }
        self.last
    }
}

#[cfg(windows)]
mod system {
    use std::{ptr, time::Duration};

    use windows_sys::Win32::{NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2}, Storage::FileSystem::GetDiskFreeSpaceExW, System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX}};

    use super::Stats;

    pub fn read() -> Stats {
        let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        // SAFETY: the structure knows its size.
        unsafe { GlobalMemoryStatusEx(&raw mut memory) };
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let drive: Vec<u16> = drive.encode_utf16().chain([u16::from(b'\\'), 0]).collect();
        let (mut disk, mut free) = (0, 0);
        // SAFETY: the name ends with zero and the numbers have valid places.
        unsafe { GetDiskFreeSpaceExW(drive.as_ptr(), ptr::null_mut(), &raw mut disk, &raw mut free) };
        Stats {
            // SAFETY: takes nothing.
            uptime: Duration::from_millis(unsafe { GetTickCount64() }),
            memory_used: memory.ullTotalPhys - memory.ullAvailPhys,
            memory: memory.ullTotalPhys,
            disk_used: disk.saturating_sub(free),
            disk,
        }
    }

    /// Of real adapters only: a tunnel's bytes go through one of them too.
    pub fn bytes() -> u64 {
        let mut table = ptr::null_mut();
        // SAFETY: the table is read only if it was made, and freed once.
        unsafe {
            if GetIfTable2(&raw mut table) != 0 {
                return 0;
            }
            let rows = std::slice::from_raw_parts((&raw const (*table).Table).cast::<windows_sys::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2>(), (*table).NumEntries as usize);
            // Hardware, and not a filter on top of it that counts the same.
            let bytes = rows.iter().filter(|r| r.InterfaceAndOperStatusFlags._bitfield & 0b11 == 1).map(|r| r.InOctets + r.OutOctets).sum();
            FreeMibTable(table.cast());
            bytes
        }
    }
}

#[cfg(unix)]
fn root() -> (u64, u64) {
    let mut about = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: the path ends with zero; zeros are a valid answer too.
    let about = unsafe {
        libc::statvfs(c"/".as_ptr(), about.as_mut_ptr());
        about.assume_init()
    };
    let (block, blocks, free) = (about.f_frsize as u64, about.f_blocks as u64, about.f_bfree as u64);
    ((blocks - free) * block, blocks * block)
}

#[cfg(target_os = "linux")]
mod system {
    use std::{fs, path::Path, time::Duration};

    use super::{Stats, meminfo, net_dev, root};

    pub fn read() -> Stats {
        let text = |path: &str| fs::read_to_string(path).unwrap_or_default();
        let (memory_used, memory) = meminfo(&text("/proc/meminfo"));
        let (disk_used, disk) = root();
        let uptime = text("/proc/uptime").split_whitespace().next().and_then(|t| t.parse().ok()).unwrap_or(0.0);
        Stats { uptime: Duration::from_secs_f64(uptime), memory_used, memory, disk_used, disk }
    }

    /// Of real adapters only: a tunnel's bytes go through one of them too.
    pub fn bytes() -> u64 {
        net_dev(&fs::read_to_string("/proc/net/dev").unwrap_or_default(), |name| Path::new("/sys/class/net").join(name).join("device").exists())
    }
}

/// Used and all memory.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn meminfo(text: &str) -> (u64, u64) {
    let of = |name: &str| text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':')?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0) << 10;
    let all = of("MemTotal");
    (all - of("MemAvailable").min(all), all)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn net_dev(text: &str, is_real: impl Fn(&str) -> bool) -> u64 {
    let rows = text.lines().filter_map(|l| l.split_once(':')).filter(|(name, _)| is_real(name.trim()));
    rows.map(|(_, numbers)| numbers.split_whitespace().step_by(8).take(2).filter_map(|n| n.parse::<u64>().ok()).sum::<u64>()).sum()
}

#[cfg(target_os = "macos")]
mod system {
    use std::{process::Command, time::{Duration, SystemTime, UNIX_EPOCH}};

    use super::{Stats, netstat, root, vm_stat};

    fn run(program: &str, args: &[&str]) -> String {
        Command::new(program).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    }

    pub fn read() -> Stats {
        // `{ sec = 1700000000, usec = 0 } …`
        let boot = run("sysctl", &["-n", "kern.boottime"]).split("sec = ").nth(1).and_then(|t| t.split(',').next()?.trim().parse().ok()).unwrap_or(0);
        let memory = run("sysctl", &["-n", "hw.memsize"]).trim().parse().unwrap_or(0);
        let (disk_used, disk) = root();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Stats { uptime: now.saturating_sub(Duration::from_secs(boot)), memory_used: vm_stat(&run("vm_stat", &[])).min(memory), memory, disk_used, disk }
    }

    pub fn bytes() -> u64 {
        netstat(&run("netstat", &["-ibn"]))
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn vm_stat(text: &str) -> u64 {
    let page = text.split("page size of ").nth(1).and_then(|t| t.split_whitespace().next()?.parse().ok()).unwrap_or(4096);
    let used = ["Pages active", "Pages wired down", "Pages occupied by compressor"];
    let rows = text.lines().filter_map(|l| l.split_once(':')).filter(|(name, _)| used.contains(name));
    rows.filter_map(|(_, n)| n.trim_matches([' ', '.']).parse::<u64>().ok()).sum::<u64>() * page
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn netstat(text: &str) -> u64 {
    let rows = text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>()).filter(|f| f.len() >= 10 && f[0].starts_with("en") && f[2].starts_with("<Link"));
    rows.map(|f| [5, 2].iter().filter_map(|from_end| f[f.len() - from_end].parse::<u64>().ok()).sum::<u64>()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_makes_sense() {
        let stats = read();
        assert!(!stats.uptime.is_zero() && stats.memory_used > 0 && stats.memory_used < stats.memory && stats.disk_used > 0 && stats.disk_used <= stats.disk, "{stats:?}");
    }

    #[test]
    fn traffic_is_counted_between_two_looks() {
        let (mut traffic, start) = (Traffic::default(), Instant::now());
        let after = |ms| start + Duration::from_millis(ms);
        assert_eq!(traffic.count(5000, start), 0);
        assert_eq!(traffic.count(6000, after(2000)), 4000);
        assert_eq!(traffic.count(9000, after(2100)), 4000, "somebody else right after");
        assert_eq!(traffic.count(10, after(4000)), 0, "it began anew");
    }

    #[test]
    fn reads_what_the_systems_say() {
        assert_eq!(meminfo("MemTotal: 100 kB\nMemFree: 1 kB\nMemAvailable: 60 kB\n"), (40 << 10, 100 << 10));
        assert_eq!(net_dev("Inter-|   Receive\n face |bytes\n  eth0: 10 0 0 0 0 0 0 0 5 0\n    lo: 99 0 0 0 0 0 0 0 99 0\n", |n| n == "eth0"), 15);
        assert_eq!(vm_stat("Mach: (page size of 16384 bytes)\nPages free: 9.\nPages active: 2.\nPages wired down: 3.\nPages occupied by compressor: 1.\n"), 6 * 16384);
        assert_eq!(netstat("Name Mtu Network Address Ipkts Ierrs Ibytes Opkts Oerrs Obytes Coll\nlo0 16384 <Link#1> 1 0 99 1 0 99 0\nen0 1500 <Link#4> aa:bb 1 0 10 1 0 5 0\nen0 1500 192.168.1 192.168.1.2 1 - 10 1 - 5 -\n"), 15);
    }
}
