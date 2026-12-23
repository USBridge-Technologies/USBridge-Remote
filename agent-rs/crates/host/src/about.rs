//! What kind of computer this is. The owner sees it beside their login.

use std::env::consts::ARCH;

use serde::Serialize;

#[derive(Debug, Default, Serialize)]
pub struct About {
    os: &'static str,
    arch: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    cpu: String,
    cores: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    gpu: String,
    ram_mb: u64,
}

/// One line, not too long.
fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect()
}

/// The names of the graphics cards. As slow as `about`.
pub fn graphics() -> Vec<String> {
    system::gpus().iter().map(|g| tidy(g)).filter(|g| !g.is_empty()).collect()
}

/// Reads files and may start programs: not for the async threads.
pub fn about() -> About {
    // As Go names them, which the server knows.
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        os => os,
    };
    let arch = match ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        arch => arch,
    };
    let gpus: Vec<String> = graphics().into_iter().take(2).collect();
    About { os, arch, cpu: tidy(&system::cpu()), cores: std::thread::available_parallelism().map_or(0, usize::from), gpu: tidy(&gpus.join(" + ")), ram_mb: system::memory() >> 20 }
}

#[cfg(windows)]
pub mod system {
    use windows_sys::Win32::{Foundation::ERROR_SUCCESS, System::{Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY, RegGetValueW}, SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX}}};

    /// A text in the machine's part of the registry.
    pub fn registry(key: &str, name: &str) -> Option<String> {
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (key, name) = (wide(key), wide(name));
        let mut value = [0u16; 512];
        let mut size = size_of_val(&value) as u32;
        // SAFETY: both names end with zero, and `size` is the size of `value`.
        let result = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY, std::ptr::null_mut(), value.as_mut_ptr().cast(), &raw mut size) };
        let length = value.iter().position(|c| *c == 0)?;
        (result == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&value[..length]))
    }

    pub fn cpu() -> String {
        registry(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString").unwrap_or_default()
    }

    pub fn gpus() -> Vec<String> {
        const ADAPTERS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        (0..16).filter_map(|n| registry(&format!(r"{ADAPTERS}\{n:04}"), "DriverDesc")).collect()
    }

    pub fn memory() -> u64 {
        let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        // SAFETY: the structure knows its size.
        if unsafe { GlobalMemoryStatusEx(&raw mut memory) } == 0 { 0 } else { memory.ullTotalPhys }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::process::Command;

    fn run(program: &str, args: &[&str]) -> String {
        Command::new(program).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    }

    pub fn cpu() -> String {
        run("sysctl", &["-n", "machdep.cpu.brand_string"])
    }

    pub fn gpus() -> Vec<String> {
        run("system_profiler", &["SPDisplaysDataType"]).lines().filter_map(|l| Some(l.trim().strip_prefix("Chipset Model:")?.to_owned())).collect()
    }

    pub fn memory() -> u64 {
        run("sysctl", &["-n", "hw.memsize"]).trim().parse().unwrap_or(0)
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod system {
    use std::{fs, process::Command};

    pub fn cpu() -> String {
        let text = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        text.lines().filter_map(|l| l.split_once(':')).find(|(key, _)| ["model name", "Model", "Hardware"].contains(&key.trim())).map(|(_, value)| value.to_owned()).unwrap_or_default()
    }

    pub fn gpus() -> Vec<String> {
        let output = Command::new("lspci").arg("-mm").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        output.lines().filter_map(super::gpu).collect()
    }

    pub fn memory() -> u64 {
        let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let kilobytes = || text.lines().find_map(|l| l.strip_prefix("MemTotal:"))?.split_whitespace().next()?.parse::<u64>().ok();
        kilobytes().unwrap_or(0) << 10
    }
}

/// Whether the desktop shows icons beside the clock. Some on Linux do not, and
/// a window that hides there would be lost.
#[cfg(target_os = "linux")]
pub fn has_tray() -> bool {
    let bus = zbus::blocking::Connection::session().and_then(|c| zbus::blocking::fdo::DBusProxy::new(&c));
    bus.is_ok_and(|bus| "org.kde.StatusNotifierWatcher".try_into().is_ok_and(|name| bus.name_has_owner(name).unwrap_or(false)))
}

#[cfg(not(target_os = "linux"))]
pub fn has_tray() -> bool {
    true
}

/// The card in a line of `lspci -mm`: `01:00.0 "class" "vendor" "device" …`.
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
fn gpu(line: &str) -> Option<String> {
    let mut quoted = line.split('"').skip(1).step_by(2);
    let (class, vendor, device) = (quoted.next()?.to_lowercase(), quoted.next()?, quoted.next()?);
    if !["vga", "3d controller", "display controller"].iter().any(|c| class.contains(c)) {
        return None;
    }
    // The name people know is in brackets.
    let known = device.split_once('[').and_then(|(_, rest)| Some(rest.rsplit_once(']')?.0.trim())).filter(|n| !n.is_empty());
    Some(known.map_or_else(|| format!("{vendor} {device}"), str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_has_the_name_people_know() {
        assert_eq!(gpu(r#"01:00.0 "VGA compatible controller" "NVIDIA Corporation" "AD104 [GeForce RTX 4070]" -ra1 "ASUS" "x""#).unwrap(), "GeForce RTX 4070");
        assert_eq!(gpu(r#"00:02.0 "Display controller" "Intel" "UHD 630""#).unwrap(), "Intel UHD 630");
        assert_eq!(gpu(r#"00:1f.3 "Audio device" "Intel" "HDA""#), None);
    }

    #[test]
    fn this_computer_has_something_to_say() {
        let about = about();
        assert!(about.cores > 0 && about.ram_mb > 100, "{about:?}");
    }
}
