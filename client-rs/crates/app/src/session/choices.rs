//! What a stream can be asked for, and how it fits on screen.

use usbridge_core::{api::types::{SystemDevice, VideoInfo}, settings::{Codec, VideoPreferences}};

pub const CODECS: [Codec; 4] = [Codec::H265, Codec::H264, Codec::Av1, Codec::PyroWave];
pub const SIZES: [(u32, u32); 9] = [(3840, 2160), (3440, 1440), (2560, 1600), (2560, 1440), (1920, 1200), (1920, 1080), (1600, 900), (1366, 768), (1280, 720)];
pub const RATES: [u32; 9] = [240, 165, 144, 120, 90, 75, 60, 48, 30];
/// Of a virtual display. One faster than the stream lets the machine time its
/// frames to this computer's screen.
pub const REFRESH_RATES: [u32; 6] = [60, 120, 144, 240, 480, 1000];
pub const REFRESH: u32 = 240;
const BITRATES: [u32; 14] = [1, 2, 5, 10, 15, 20, 30, 40, 50, 60, 80, 100, 120, 150];
/// PyroWave only compresses within a frame, and needs far more.
const PYROWAVE_BITRATES: [u32; 10] = [50, 100, 150, 200, 300, 400, 500, 600, 800, 1000];

pub fn codec_name(codec: Codec) -> &'static str {
    match codec {
        Codec::H264 => "H.264",
        Codec::H265 => "H.265",
        Codec::Av1 => "AV1",
        Codec::PyroWave => "PyroWave",
    }
}

/// What the agent calls it in `supported_modes`.
fn codec_id(codec: Codec) -> &'static str {
    match codec {
        Codec::H264 => "h264",
        Codec::H265 => "h265",
        Codec::Av1 => "av1",
        Codec::PyroWave => "pyrowave",
    }
}

/// The ones the machine says it encodes. One that says nothing gets those
/// every GameStream host may have.
pub fn codecs(info: Option<&VideoInfo>) -> Vec<Codec> {
    let modes = info.map(|i| &i.supported_modes[..]).unwrap_or_default();
    let named: Vec<_> = CODECS.into_iter().filter(|c| modes.iter().any(|m| m.id.eq_ignore_ascii_case(codec_id(*c)))).collect();
    if named.is_empty() { CODECS[..3].to_vec() } else { named }
}

/// In Mbit/s.
pub fn bitrates(codec: Codec) -> &'static [u32] {
    if codec == Codec::PyroWave { &PYROWAVE_BITRATES } else { &BITRATES }
}

/// What the benchmark may choose from: a machine that draws the test picture
/// itself need not be sent one of that size.
pub fn for_bench(info: &VideoInfo) -> VideoInfo {
    let mut info = info.clone();
    if !info.bench_modes.is_empty() {
        info.capture_modes = info.bench_modes.clone();
    }
    info
}

/// A capture card has fixed sizes; a screen is scaled to any.
pub fn sizes(info: Option<&VideoInfo>, wanted: (u32, u32)) -> Vec<(u32, u32)> {
    let captured = info.map(|i| &i.capture_modes[..]).unwrap_or_default().iter().map(|m| (m.width, m.height));
    let mut sizes: Vec<_> = captured.filter(|(w, h)| *w > 0 && *h > 0).collect();
    if sizes.is_empty() {
        sizes = SIZES.to_vec();
        sizes.push(wanted);
    }
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    sizes.dedup();
    sizes
}

pub fn rates(info: Option<&VideoInfo>, size: (u32, u32), wanted: u32) -> Vec<u32> {
    let captured = info.map(|i| &i.capture_modes[..]).unwrap_or_default().iter().filter(|m| (m.width, m.height) == size);
    let mut rates: Vec<_> = captured.flat_map(|m| m.fps.iter().copied()).filter(|f| *f > 0).collect();
    if rates.is_empty() {
        rates = RATES.to_vec();
        rates.push(wanted);
    }
    rates.sort_unstable_by(|a, b| b.cmp(a));
    rates.dedup();
    rates
}

/// The nearest to `wanted` in a list from high to low or low to high.
pub fn nearest(choices: &[u32], wanted: u32) -> usize {
    (0..choices.len()).min_by_key(|i| choices[*i].abs_diff(wanted)).unwrap_or(0)
}

/// `preferences` as this machine can do them.
pub fn fitted(mut preferences: VideoPreferences, info: Option<&VideoInfo>) -> VideoPreferences {
    let codecs = codecs(info);
    if !codecs.contains(&preferences.codec) {
        preferences.codec = codecs[0];
    }
    let bitrates = bitrates(preferences.codec);
    let range = bitrates[0] * 1000..=bitrates[bitrates.len() - 1] * 1000;
    preferences.bitrate_kbps = preferences.bitrate_kbps.clamp(*range.start(), *range.end());
    let wanted = (preferences.width, preferences.height);
    let sizes = sizes(info, wanted);
    if !sizes.contains(&wanted) {
        (preferences.width, preferences.height) = sizes[0];
    }
    let rates = rates(info, (preferences.width, preferences.height), preferences.fps);
    if !rates.contains(&preferences.fps) {
        preferences.fps = rates[nearest(&rates, preferences.fps)];
    }
    preferences
}

pub fn is_virtual(path: &str) -> bool {
    path.starts_with("virtual:")
}

/// The screen to go back to from a virtual one: the main one, else any.
pub fn physical(monitors: &[SystemDevice]) -> Option<&SystemDevice> {
    let mut real = monitors.iter().filter(|m| m.connected && !is_virtual(&m.path) && !m.path.contains("Virtual-"));
    let first = real.clone().next();
    real.find(|m| m.monitor_primary.or(m.primary) == Some(true)).or(first)
}

/// What the menu of screens has: the path and name of each. The last is made
/// when it is chosen, has the size and rate `offered`, and has no path yet.
pub fn displays(monitors: &[SystemDevice], offered: Option<(u32, u32, u32)>) -> Vec<(String, String)> {
    let virtual_name = |size: &str| format!("Virtual Display ({size})");
    let name = |m: &SystemDevice| match m.path.strip_prefix("virtual:") {
        Some(size) => virtual_name(size),
        None => [&m.name, &m.description, &m.path].into_iter().find(|n| !n.is_empty()).cloned().unwrap_or_default(),
    };
    let mut all: Vec<_> = monitors.iter().filter(|m| m.connected || is_virtual(&m.path)).map(|m| (m.path.clone(), name(m))).collect();
    if let Some((width, height, fps)) = offered.filter(|_| !monitors.iter().any(|m| is_virtual(&m.path))) {
        all.push((String::new(), virtual_name(&format!("{width}x{height}@{fps}"))));
    }
    all
}

/// The largest area of `size`'s shape in the middle of `width` x `height`.
pub fn fit((x, y, width, height): (i32, i32, i32, i32), size: (u32, u32)) -> (i32, i32, i32, i32) {
    let (w, h) = (i64::from(width), i64::from(height));
    let (from_w, from_h) = (i64::from(size.0.max(1)), i64::from(size.1.max(1)));
    let (fit_w, fit_h) = if w * from_h > h * from_w { (h * from_w / from_h, h) } else { (w, w * from_h / from_w) };
    // No larger than the window, so it fits the type it came from.
    (x + ((w - fit_w) / 2) as i32, y + ((h - fit_h) / 2) as i32, fit_w as i32, fit_h as i32)
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::{CaptureMode, VideoMode};

    use super::*;

    #[test]
    fn a_virtual_screen_is_offered_until_there_is_one() {
        let monitor = |name: &str, path: &str, connected| SystemDevice { name: name.into(), path: path.into(), connected, ..Default::default() };
        let mut all = vec![monitor("Dell", "card1-DP-1", true), monitor("", "card1-HDMI-A-2", true), monitor("Old", "card1-VGA-1", false)];
        let names = |all: &[SystemDevice], offered| displays(all, offered).into_iter().map(|d| d.1).collect::<Vec<_>>();
        assert_eq!(names(&all, None), ["Dell", "card1-HDMI-A-2"]);
        assert_eq!(displays(&all, Some((1920, 1080, 60))).last().unwrap(), &(String::new(), "Virtual Display (1920x1080@60)".into()));
        all.push(monitor("", "virtual:2560x1440@120", true));
        assert_eq!(names(&all, Some((1920, 1080, 60))), ["Dell", "card1-HDMI-A-2", "Virtual Display (2560x1440@120)"]);
    }

    #[test]
    fn pictures_keep_their_shape() {
        assert_eq!(fit((0, 48, 1280, 752), (1920, 1080)), (0, 64, 1280, 720));
        assert_eq!(fit((10, 0, 400, 100), (100, 100)), (160, 0, 100, 100));
        assert_eq!(fit((0, 0, 100, 100), (0, 0)), (0, 0, 100, 100));
    }

    #[test]
    fn a_machine_limits_what_is_offered() {
        let info = VideoInfo {
            supported_modes: vec![VideoMode { id: "H264".into(), ..Default::default() }],
            capture_modes: vec![CaptureMode { width: 1920, height: 1080, fps: vec![30, 60], ..Default::default() }],
            ..Default::default()
        };
        let wanted = VideoPreferences { codec: Codec::PyroWave, width: 3840, height: 2160, fps: 120, bitrate_kbps: 300_000, ..Default::default() };
        let got = fitted(wanted, Some(&info));
        assert_eq!((got.codec, got.width, got.height, got.fps, got.bitrate_kbps), (Codec::H264, 1920, 1080, 60, 150_000));
        let any = fitted(VideoPreferences { width: 1000, height: 700, fps: 61, ..Default::default() }, None);
        assert_eq!((any.width, any.height, any.fps), (1000, 700, 61), "an unusual choice is kept");
    }

    #[test]
    fn a_benchmark_may_do_more_than_is_captured() {
        let mode = |width, height, fps: &[u32]| CaptureMode { width, height, fps: fps.to_vec(), ..Default::default() };
        let mut info = VideoInfo { capture_modes: vec![mode(1920, 1080, &[60])], bench_modes: vec![mode(1920, 1080, &[60, 120]), mode(3840, 2160, &[30])], ..Default::default() };
        let bench = for_bench(&info);
        assert_eq!(sizes(Some(&bench), (0, 0)), [(3840, 2160), (1920, 1080)]);
        assert_eq!(rates(Some(&bench), (1920, 1080), 0), [120, 60]);
        info.bench_modes.clear();
        assert_eq!(sizes(Some(&for_bench(&info)), (0, 0)), [(1920, 1080)]);
    }

    #[test]
    fn leaving_a_virtual_screen_finds_the_main_real_one() {
        let monitor = |path: &str, connected, primary| SystemDevice { path: path.into(), connected, monitor_primary: Some(primary), ..Default::default() };
        let all = [monitor("virtual:1920x1080@60", true, true), monitor("a", false, true), monitor("b", true, false), monitor("c", true, true)];
        assert_eq!(physical(&all).unwrap().path, "c");
        assert_eq!(physical(&all[..3]).unwrap().path, "b");
        assert!(physical(&all[..2]).is_none());
    }
}
