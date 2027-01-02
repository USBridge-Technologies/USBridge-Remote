//! The words of a session, the same with every way to stream.

bitflags::bitflags! {
    /// Limelight.h: VIDEO_FORMAT_*.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct VideoFormats: i32 {
        const H264 = 0x0001;
        const H264_444 = 0x0004;
        const HEVC = 0x0100;
        const HEVC_MAIN10 = 0x0200;
        const HEVC_444 = 0x0400;
        const HEVC_444_10 = 0x0800;
        const AV1 = 0x1000;
        const AV1_MAIN10 = 0x2000;
        const AV1_444 = 0x4000;
        const AV1_444_10 = 0x8000;
        const PYROWAVE = 0x10000;
        const PYROWAVE_444 = 0x20000;
        const PYROWAVE_HDR = 0x40000;
        const PYROWAVE_444_HDR = 0x80000;
    }
}

/// Counted since the stream began; the counts of packets start over at their
/// largest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Network {
    pub rtt_ms: Option<u32>,
    pub packets: u32,
    /// Whether they could be made up for or not.
    pub lost: u32,
    /// Of video. Not counted on Android.
    pub bytes: Option<u64>,
    /// How much the round trip varies.
    pub rtt_spread_ms: u32,
    /// The parts of `packets` and `lost`: video, error correction, packets
    /// made up for by it, those it could not, and those that made no sense.
    pub video: u32,
    pub correction: u32,
    pub recovered: u32,
    pub failed: u32,
    pub invalid: u32,
    /// How unevenly packets arrive here, and what the playout buffer holds
    /// back for it.
    pub jitter_us: u64,
    pub buffer_us: u64,
    /// What the host took to capture and encode the last frame, from the
    /// frame's own header; 0 when it does not say.
    pub host_tenths_ms: u16,
}

/// Comes from the library's threads. A listener must not drop the session
/// itself: stopping waits for those threads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Stage { name: String },
    StageFailed { name: String, error: i32 },
    Connected,
    /// The host ended the session; `error` is 0 when it meant to.
    Ended { error: i32 },
    VideoFormat(i32),
    DecoderRejected { level: i32, reason: String },
    Rumble { pad: u16, low: u16, high: u16 },
    MotionRate { pad: u16, kind: u8, rate_hz: u16 },
    Light { pad: u16, rgb: [u8; 3] },
    Triggers { pad: u16, flags: u8, left: (u8, Vec<u8>), right: (u8, Vec<u8>) },
    Haptics { pad: u16, sequence: u32, pcm: Vec<u8> },
    PadAudio { pad: u16, sequence: u32, format: u8, data: Vec<u8>, frames: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Down = 3,
    Up = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left = 1,
    Middle = 2,
    Right = 3,
    Back = 4,
    Forward = 5,
}

/// What is said of a USB device that the host makes anew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawHid {
    /// All that its driver asks.
    Model,
    /// What it told at this endpoint.
    Report(u8),
    Unplug,
}
