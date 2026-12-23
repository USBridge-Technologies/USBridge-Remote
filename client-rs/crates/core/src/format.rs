//! Text the UI shows for numbers and times.

use std::time::Duration;

/// `6.2 GB`. Binary units under their everyday names, as in the Go client.
pub fn bytes(value: u64) -> String {
    const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];
    if value < 1024 {
        return format!("{value} B");
    }
    let mut scaled = value as f64 / 1024.0;
    let mut unit = 0;
    while scaled >= 1024.0 && unit + 1 < UNITS.len() {
        scaled /= 1024.0;
        unit += 1;
    }
    format!("{scaled:.1} {}", UNITS[unit])
}

/// `6.2 / 16 GB`: both in the total's unit.
pub fn usage(used: u64, total: u64) -> String {
    let total_text = bytes(total);
    let Some((number, unit)) = total_text.split_once(' ') else { return total_text };
    let scale = total as f64 / number.parse::<f64>().unwrap_or(1.0).max(f64::MIN_POSITIVE);
    let used = if total == 0 { 0.0 } else { used as f64 / scale };
    format!("{used:.1} / {} {unit}", number.trim_end_matches(".0"))
}

/// `14d 6h`, `6h 12m`, `12m`.
pub fn uptime(duration: Duration) -> String {
    let minutes = duration.as_secs() / 60;
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, m) => format!("{m}m"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

/// `just now`, `5m ago`, `2h ago`, `1d ago`.
pub fn ago(elapsed: Duration) -> String {
    match elapsed.as_secs() {
        0..60 => "just now".into(),
        s @ 60..3600 => format!("{}m ago", s / 60),
        s @ 3600..86400 => format!("{}h ago", s / 3600),
        s => format!("{}d ago", s / 86400),
    }
}

/// `1.2 ms` below 10 ms, whole milliseconds above.
pub fn latency(rtt: Duration) -> String {
    let ms = rtt.as_secs_f64() * 1000.0;
    if ms < 10.0 { format!("{ms:.1} ms") } else { format!("{ms:.0} ms") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1536), "1.5 KB");
        assert_eq!(bytes(u64::MAX), "16.0 EB");
        const GB: u64 = 1 << 30;
        assert_eq!(usage(GB * 62 / 10, 16 * GB), "6.2 / 16 GB");
        assert_eq!(usage(0, 0), "0.0 / 0 B");
    }

    #[test]
    fn times() {
        let secs = Duration::from_secs;
        assert_eq!(uptime(secs(14 * 86400 + 6 * 3600)), "14d 6h");
        assert_eq!(uptime(secs(6 * 3600 + 720)), "6h 12m");
        assert_eq!(uptime(secs(59)), "0m");
        assert_eq!(ago(secs(7200)), "2h ago");
        assert_eq!(ago(secs(0)), "just now");
        assert_eq!(latency(Duration::from_micros(1200)), "1.2 ms");
        assert_eq!(latency(Duration::from_millis(28)), "28 ms");
    }
}
