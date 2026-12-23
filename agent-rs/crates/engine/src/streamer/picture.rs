//! How the streamer sends the picture: with which codecs and colors, and how
//! much is sent twice for a bad network.

use std::{fs::File, io::{Read, Seek, SeekFrom}, path::Path, time::{Duration, Instant}};

use serde::{Deserialize, Serialize};

use super::{Result, StreamerError, Streamer, kind::{Family, Kind}};
use crate::engine::lock;

pub const H264: &str = "h264";
/// Codecs do not change while it runs, but it may still be finding them.
const CODECS: Duration = Duration::from_secs(60);
/// Punktfunk speaks Moonlight's language only here.
const PUNKTFUNK: u16 = 47989;

/// Bits of a codec in `/serverinfo`, the last of which are for full color.
const H264_FULL: u32 = 0x4_0000;
const HEVC_FULL: u32 = 0x18_0000;
const AV1_FULL: u32 = 0x60_0000;
const FAMILIES: [(&str, u32); 4] = [(H264, 1 | H264_FULL), ("h265", 0x300 | HEVC_FULL), ("av1", 0x3_0000 | AV1_FULL), ("pyrowave", 0x780_0000)];

/// What of the picture is sent twice, in percent.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Fec {
    pub percent: u32,
    pub auto: bool,
    pub auto_supported: bool,
    pub min_percent: u32,
    pub max_percent: u32,
}

const FEC: Fec = Fec { percent: 20, auto: false, auto_supported: false, min_percent: 1, max_percent: 50 };

/// Which size the screen is captured in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    /// `auto`, `capture` or `manual`.
    pub mode: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub width: u32,
    #[serde(skip_serializing_if = "is_zero")]
    pub height: u32,
    pub auto_supported: bool,
    /// Whether the picture gets the shape of the source or of the desktop.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub picture_shape: String,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// What the USBridge Streamer says about itself.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Colors {
    pub active_video_codec: String,
    pub active_chroma_444: bool,
    pub color_444_available: bool,
    pub active_hdr: bool,
    pub hdr_available: bool,
    pub pyrowave_color_444_available: bool,
    pub pyrowave_hdr_available: bool,
}

/// How it sends now, and how it could.
pub struct Sends {
    pub codecs: Vec<&'static str>,
    pub colors: Colors,
}

fn codecs(flags: u32) -> Vec<&'static str> {
    FAMILIES.into_iter().filter(|(codec, bits)| *codec == H264 || flags & bits != 0).map(|(codec, _)| codec).collect()
}

fn flags(serverinfo: &str) -> Option<u32> {
    serverinfo.split_once("<ServerCodecModeSupport>")?.1.split_once('<')?.0.trim().parse().ok()
}

fn codec_of(line: &str) -> Option<&'static str> {
    let encoder = line.split_once("Creating encoder [")?.1.split_once(']')?.0.to_lowercase();
    let has = |part| encoder.contains(part);
    match () {
        () if has("hevc") || has("265") => Some("h265"),
        () if has("av1") => Some("av1"),
        () if has("264") => Some(H264),
        () => None,
    }
}

/// The codec of the present session, or of the last one.
fn codec_in(log: &str) -> &'static str {
    let came = |line: &str| line.contains("CLIENT CONNECTED") || line.contains("New streaming session started");
    let mut codec = H264;
    for line in log.lines() {
        if came(line) {
            codec = H264;
        }
        codec = codec_of(line).unwrap_or(codec);
    }
    codec
}

fn end_of(log: &Path) -> std::io::Result<String> {
    const MOST: u64 = 32 << 10;
    let mut file = File::open(log)?;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(MOST)))?;
    let mut end = Vec::new();
    file.take(MOST).read_to_end(&mut end)?;
    Ok(String::from_utf8_lossy(&end).into_owned())
}

impl Streamer {
    async fn codec_flags(&self) -> Option<u32> {
        let web = self.web().ok()?;
        if let Some((_, flags)) = lock(&self.live).as_ref().and_then(|l| l.codecs).filter(|(asked, _)| asked.elapsed() < CODECS) {
            return Some(flags);
        }
        let port = if web.kind == Kind::Punktfunk { PUNKTFUNK } else { web.port - 1 };
        let flags = flags(&self.http.get(format!("http://127.0.0.1:{port}/serverinfo")).send().await.ok()?.text().await.ok()?)?;
        if let Some(live) = lock(&self.live).as_mut() {
            live.codecs = Some((Instant::now(), flags));
        }
        Some(flags)
    }

    pub async fn sends(&self) -> Sends {
        let flags = self.codec_flags().await.unwrap_or_default();
        let colors = match self.kind().family() {
            Family::Usbridge => match self.web() {
                Ok(web) => web.colors().await.unwrap_or_default(),
                Err(_) => Colors::default(),
            },
            Family::Sunshine => {
                let log = self.places.log();
                let codec = tokio::task::spawn_blocking(move || end_of(&log).map_or(H264, |end| codec_in(&end))).await.unwrap_or(H264);
                Colors { active_video_codec: codec.into(), color_444_available: flags & (H264_FULL | HEVC_FULL | AV1_FULL) != 0, ..Default::default() }
            }
            Family::Punktfunk => Colors::default(),
        };
        Sends { codecs: codecs(flags), colors }
    }

    /// None if it cannot be told.
    pub fn fec(&self) -> Option<Fec> {
        let auto_supported = self.kind() == Kind::Usbridge;
        if !auto_supported && self.kind() != Kind::Sunshine {
            return None;
        }
        let percent = self.setting("fec_percentage").parse().ok().filter(|p| *p > 0).unwrap_or(FEC.percent);
        Some(Fec { percent, auto: auto_supported && self.setting("fec_auto").eq_ignore_ascii_case("true"), auto_supported, ..FEC })
    }

    /// Tells if it has to start anew to notice, like the next one.
    pub fn set_fec(&self, percent: u32, auto: bool) -> Result<bool> {
        let refused = |why: &str| Err(StreamerError::Refused(why.into()));
        match self.fec() {
            None => refused("this streamer has no such setting"),
            Some(_) if !(FEC.min_percent..=FEC.max_percent).contains(&percent) => refused("it must be from 1 to 50 percent"),
            Some(fec) if auto && !fec.auto_supported => refused("this streamer cannot choose by itself"),
            Some(fec) if fec.auto_supported => self.set(&[("fec_percentage", &percent.to_string()), ("fec_auto", &auto.to_string())]),
            Some(_) => self.set(&[("fec_percentage", &percent.to_string())]),
        }
    }

    pub fn source(&self) -> Option<Source> {
        if self.kind() != Kind::Usbridge {
            return None;
        }
        let number = |key| self.setting(key).parse().unwrap_or(0);
        let (width, height) = (number("source_width"), number("source_height"));
        let auto = Source { mode: "auto".into(), auto_supported: true, ..Default::default() };
        Some(match self.setting("source_mode").to_lowercase().as_str() {
            "capture" => Source { mode: "capture".into(), ..auto },
            "manual" if width > 0 && height > 0 => Source { mode: "manual".into(), width, height, ..auto },
            _ => auto,
        })
    }

    pub fn set_source(&self, mode: &str, width: u32, height: u32) -> Result<bool> {
        let refused = |why: &str| Err(StreamerError::Refused(why.into()));
        if self.kind() != Kind::Usbridge {
            return refused("this streamer has no such setting");
        }
        let mode = mode.trim().to_lowercase();
        let (mode, width, height) = match mode.as_str() {
            "" | "auto" => ("auto", String::new(), String::new()),
            "capture" => ("capture", String::new(), String::new()),
            "manual" if [width, height].iter().all(|n| (1..=16384).contains(n)) => ("manual", width.to_string(), height.to_string()),
            "manual" => return refused("width and height must be from 1 to 16384"),
            _ => return refused("it must be auto, capture or manual"),
        };
        self.set(&[("source_mode", mode), ("source_width", &width), ("source_height", &height)])
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use usbridge_agent_host::screens::Stage;

    use super::*;
    use crate::{config::Config, streamer::kind::Places};

    #[test]
    fn codecs_come_as_bits() {
        assert_eq!(codecs(0), ["h264"]);
        assert_eq!(codecs(0x0100_0000 | 0x200 | 1), ["h264", "h265", "pyrowave"]);
        assert_eq!(flags("<?xml version=\"1.0\"?><root><ServerCodecModeSupport>3843</ServerCodecModeSupport></root>"), Some(3843));
        assert_eq!(flags("<root/>"), None);
    }

    #[test]
    fn the_log_tells_the_codec_of_the_last_session() {
        assert_eq!(codec_in("Creating encoder [hevc_nvenc]\nCreating encoder [av1_nvenc]\n"), "av1");
        assert_eq!(codec_in("Creating encoder [av1_nvenc]\nCLIENT CONNECTED\nCreating encoder [hevc_nvenc]\nCLIENT DISCONNECTED"), "h265");
        assert_eq!(codec_in("Creating encoder [av1_nvenc]\nCLIENT CONNECTED\n"), "h264");
    }

    #[test]
    fn settings_are_checked() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places { state: folder.path().join("state"), program: folder.path().join("program"), settings: folder.path().into(), signalling: 0 };
        let streamer = Streamer::new(places, &Config::default(), Arc::new(Mutex::new(Box::new(Stage::default()))));
        assert_eq!(streamer.fec(), Some(Fec { auto_supported: true, ..FEC }));
        assert!(streamer.set_fec(35, true).unwrap() && !streamer.set_fec(35, true).unwrap());
        assert_eq!(streamer.fec().map(|f| (f.percent, f.auto)), Some((35, true)));
        assert!(streamer.set_fec(0, false).is_err() && streamer.set_fec(51, false).is_err());

        assert_eq!(streamer.source().unwrap().mode, "auto");
        assert!(streamer.set_source("manual", 0, 1080).is_err() && streamer.set_source("best", 0, 0).is_err());
        assert!(streamer.set_source("Manual", 1920, 1080).unwrap());
        assert_eq!(streamer.source().map(|s| (s.mode, s.width, s.height)), Some(("manual".into(), 1920, 1080)));
        assert!(streamer.set_source("capture", 5, 5).unwrap());
        assert_eq!(streamer.source().map(|s| (s.mode, s.width)), Some(("capture".into(), 0)));
    }
}
