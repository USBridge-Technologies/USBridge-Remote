//! How the picture is asked for and drawn.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoRenderer {
    #[default]
    Auto,
    Vulkan,
    D3d11,
    Software,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    H264,
    #[default]
    H265,
    Av1,
    /// Intra-only and lossless-like, for fast local networks.
    PyroWave,
}

/// What to ask a machine to stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoPreferences {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub hdr: bool,
    pub color_444: bool,
    /// 0 is off; more is smoother on an uneven network, and later.
    pub playout_buffer: u8,
    pub smooth_gaps: bool,
}

impl Default for VideoPreferences {
    fn default() -> Self {
        Self { codec: Codec::H265, width: 1920, height: 1080, fps: 60, bitrate_kbps: 20_000, hdr: false, color_444: false, playout_buffer: 0, smooth_gaps: false }
    }
}
