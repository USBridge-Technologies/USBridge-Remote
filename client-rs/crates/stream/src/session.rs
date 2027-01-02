use std::{
    ffi::{CString, NulError, c_char, c_int},
    sync::{Arc, Mutex, PoisonError, atomic::{AtomicBool, Ordering}},
};

use crate::pads::{Shape, State};
use crate::{callbacks, ffi, uplink::{Piece, Takes}, words::{Event, KeyAction, MouseButton, Network, RawHid, VideoFormats}};

/// moonlight-common-c keeps its session in globals: one at a time, and never
/// starting while another stops.
static LIBRARY: Mutex<()> = Mutex::new(());
static IN_USE: AtomicBool = AtomicBool::new(false);

pub struct SessionConfig {
    pub address: String,
    pub app_version: String,
    pub gfe_version: String,
    /// As the host gave it at launch.
    pub rtsp_url: String,
    pub codec_support: i32,
    pub formats: VideoFormats,
    pub width: u16,
    pub height: u16,
    pub fps: u16,
    pub bitrate_kbps: u32,
    /// The key sent at launch, and its id.
    pub key: [u8; 16],
    pub key_id: i32,
    /// Smoother with an uneven network, for some delay.
    pub playout_buffer: i32,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("Another session is still running.")]
    Busy,
    #[error("The host sent an address that is not valid text.")]
    Text(#[from] NulError),
    #[error("The stream could not start (error {0}).")]
    Failed(i32),
}

/// Limelight.h: BUTTON_ACTION_PRESS and BUTTON_ACTION_RELEASE.
const PRESS: c_char = 7;
const RELEASE: c_char = 8;

/// A running stream. Dropping it ends the stream.
pub struct Session {
    /// The library keeps pointers to these.
    _text: [CString; 4],
}

/// Frees the slot unless the session took it over.
struct Slot;

impl Drop for Slot {
    fn drop(&mut self) {
        callbacks::listen(None);
        IN_USE.store(false, Ordering::Release);
    }
}

/// Makes a `Session::start` running on another thread give up. With a host that
/// accepts the connection but never answers, that takes up to 15 seconds.
pub fn interrupt() {
    // SAFETY: Limelight.h allows this at any time, from any thread.
    unsafe { ffi::us_interrupt() };
}

impl Session {
    /// Connects, which takes seconds: not for the UI thread.
    pub fn start(config: &SessionConfig, listener: impl Fn(Event) + Send + Sync + 'static) -> Result<Self, StartError> {
        let text = [
            CString::new(config.address.as_str())?,
            CString::new(config.app_version.as_str())?,
            CString::new(config.gfe_version.as_str())?,
            CString::new(config.rtsp_url.as_str())?,
        ];
        if IN_USE.swap(true, Ordering::AcqRel) {
            return Err(StartError::Busy);
        }
        let slot = Slot;
        callbacks::listen(Some(Arc::new(listener)));
        let _library = LIBRARY.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: the strings live in the session, the key is copied, and
        // LIBRARY and IN_USE keep other calls out.
        let result = unsafe {
            ffi::us_start(
                text[0].as_ptr(),
                text[1].as_ptr(),
                text[2].as_ptr(),
                text[3].as_ptr(),
                config.codec_support,
                config.formats.bits(),
                config.width.into(),
                config.height.into(),
                config.fps.into(),
                config.bitrate_kbps.try_into().unwrap_or(c_int::MAX),
                config.key.as_ptr(),
                config.key_id,
                config.playout_buffer,
            )
        };
        if result != 0 {
            return Err(StartError::Failed(result));
        }
        std::mem::forget(slot);
        Ok(Self { _text: text })
    }

    /// What the host chose of the formats it was offered.
    pub fn format(&self) -> VideoFormats {
        VideoFormats::from_bits_retain(callbacks::FORMAT.load(Ordering::Relaxed))
    }

    pub fn network(&self) -> Network {
        let (mut packets, mut trip) = ([0; 7], [0; 2]);
        // SAFETY: they fill these many numbers.
        let known = unsafe {
            ffi::do_get_rtp_video_stats(packets.as_mut_ptr());
            ffi::do_get_estimated_rtt_info(trip.as_mut_ptr()) != 0
        };
        let [video, correction, recovered, failed, _, invalid, _] = packets;
        #[cfg(not(target_os = "android"))]
        // SAFETY: reads a number.
        let bytes = Some(unsafe { ffi::do_get_total_video_bytes() });
        #[cfg(target_os = "android")]
        let bytes = None;
        // SAFETY: they read numbers.
        let (jitter_us, buffer_us, host_tenths_ms) = unsafe { (ffi::do_get_playout_jitter_us(), ffi::do_get_playout_applied_delay_us(), ffi::do_get_last_host_latency_tenths_ms()) };
        Network {
            rtt_ms: known.then_some(trip[0]),
            packets: video.wrapping_add(correction),
            lost: recovered.wrapping_add(failed).wrapping_add(invalid),
            bytes,
            rtt_spread_ms: if known { trip[1] } else { 0 },
            video,
            correction,
            recovered,
            failed,
            invalid,
            jitter_us,
            buffer_us,
            host_tenths_ms,
        }
    }

    pub fn set_muted(&self, muted: bool) {
        // SAFETY: sets a flag.
        unsafe { ffi::us_set_muted(muted.into()) };
    }

    /// Touchpad, motion and battery of a controller.
    pub fn supports_pad_extensions(&self) -> bool {
        // SAFETY: reads what the host announced.
        unsafe { ffi::us_supports_pad_extensions() != 0 }
    }

    /// USB HID devices passed through as they are.
    pub fn supports_raw_hid(&self) -> bool {
        // SAFETY: as above.
        unsafe { ffi::us_supports_raw_hid() != 0 }
    }

    /// Whether all of it went out, in pieces that the host puts together.
    pub fn raw_hid(&self, what: RawHid, slot: u8, data: &[u8], reliable: bool) -> bool {
        const PIECE: usize = 64;
        let (kind, endpoint) = match what {
            RawHid::Model => (0, 0),
            RawHid::Report(endpoint) => (1, endpoint),
            RawHid::Unplug => (2, 0),
        };
        let (true, Ok(total)) = (self.supports_raw_hid(), u16::try_from(data.len())) else { return false };
        // Half of it is good for nothing.
        let reliable = reliable || data.len() > PIECE;
        let until = std::time::Instant::now() + if reliable { std::time::Duration::from_secs(1) } else { std::time::Duration::ZERO };
        let pieces = data.chunks(PIECE).enumerate().map(|(i, piece)| (i * PIECE, piece)).chain(data.is_empty().then_some((0, data)));
        for (offset, piece) in pieces {
            // SAFETY: the length is that of `piece`, which is copied.
            while unsafe { ffi::LiSendRawHidEvent(kind, slot, endpoint, total, offset as u16, piece.as_ptr(), piece.len() as u16, reliable) } != 0 {
                if std::time::Instant::now() >= until {
                    return false;
                }
                // The queue is full for a moment.
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        true
    }

    /// The devices of this computer the host has a place for.
    pub fn takes(&self) -> Takes {
        // SAFETY: as above.
        Takes::from_bits_truncate(unsafe { ffi::LiGetHostFeatureFlags() })
    }

    // SAFETY, for all input below: the calls only put an event in a queue, and
    // a session is running for as long as `self` exists.

    /// `key` is a Windows virtual-key code; `modifiers` are Limelight's flags.
    pub fn key(&self, key: u8, action: KeyAction, modifiers: u8) {
        unsafe { ffi::LiSendKeyboardEvent(key.into(), action as c_char, modifiers as c_char) };
    }

    pub fn text(&self, text: &str) {
        if let Ok(length) = text.len().try_into() {
            unsafe { ffi::LiSendUtf8TextEvent(text.as_ptr().cast(), length) };
        }
    }

    pub fn move_mouse(&self, dx: i16, dy: i16) {
        unsafe { ffi::LiSendMouseMoveEvent(dx, dy) };
    }

    /// A position within a picture of `size`.
    pub fn place_mouse(&self, x: i16, y: i16, size: (i16, i16)) {
        unsafe { ffi::LiSendMousePositionEvent(x, y, size.0, size.1) };
    }

    pub fn mouse_button(&self, button: MouseButton, pressed: bool) {
        unsafe { ffi::LiSendMouseButtonEvent(if pressed { PRESS } else { RELEASE }, button as c_int) };
    }

    /// In 120ths of a wheel click; up and right are positive.
    pub fn scroll(&self, vertical: i16, horizontal: i16) {
        unsafe {
            if vertical != 0 {
                ffi::LiSendHighResScrollEvent(vertical);
            }
            if horizontal != 0 {
                ffi::LiSendHighResHScrollEvent(horizontal);
            }
        }
    }

    /// Tells the host of a gamepad. `all` has a bit for each one there is.
    pub fn plug_pad(&self, number: u8, all: u16, shape: Shape) {
        let (kind, buttons, abilities) = shape.announced();
        unsafe { ffi::LiSendControllerArrivalEvent(number, all, kind, buttons, abilities) };
    }

    pub fn pad(&self, number: u8, all: u16, state: State) {
        let State { buttons, triggers, left, right } = state;
        unsafe { ffi::LiSendMultiControllerEvent(number.into(), all.cast_signed(), buttons.cast_signed(), triggers[0], triggers[1], left[0], left[1], right[0], right[1]) };
    }

    /// Whether it went out. A host without such a device gets nothing.
    pub fn send(&self, piece: Piece) -> bool {
        let takes = |what| self.takes().contains(what);
        let result = match piece {
            Piece::Midi(data) if takes(Takes::MIDI) => data.len().try_into().map(|length| unsafe { ffi::LiSendMidiEvent(data.as_ptr(), length) }),
            Piece::Voice { number, opus } if takes(Takes::MICROPHONE) => opus.len().try_into().map(|length| unsafe { ffi::LiSendMicAudio(number, opus.as_ptr(), length) }),
            Piece::Picture { number, key, data } if takes(Takes::CAMERA) => data.len().try_into().map(|length| unsafe { ffi::LiSendCameraFrame(number, key.into(), data.as_ptr(), length) }),
            _ => return false,
        };
        result.is_ok_and(|code| code == 0)
    }

    /// `all` is what stays.
    pub fn unplug_pad(&self, number: u8, all: u16) {
        self.pad(number, all, State::default());
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        interrupt();
        let _slot = Slot;
        let _library = LIBRARY.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: started, and nothing else is starting or stopping.
        unsafe { ffi::us_stop() };
    }
}
