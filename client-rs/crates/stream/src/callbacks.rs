//! What the C code calls. The names are the Go client's, which exports the
//! same functions.

use std::{
    ffi::{CStr, c_char, c_double, c_float, c_int, c_uchar, c_uint, c_ushort},
    slice,
    sync::{Arc, PoisonError, RwLock, atomic::{AtomicI32, Ordering}},
};

use crate::{ffi, sample, session::Event, smoothing};

type Listener = Arc<dyn Fn(Event) + Send + Sync>;
/// What the host chose to send.
pub static FORMAT: AtomicI32 = AtomicI32::new(0);
static LISTENER: RwLock<Option<Listener>> = RwLock::new(None);

pub fn listen(listener: Option<Listener>) {
    *LISTENER.write().unwrap_or_else(PoisonError::into_inner) = listener;
}

fn send(event: Event) {
    // Cloned, so a listener may run long or end the session.
    let listener = LISTENER.read().unwrap_or_else(PoisonError::into_inner).clone();
    if let Some(listener) = listener {
        listener(event);
    }
}

/// # Safety
/// `text` is null or a C string that outlives the call.
unsafe fn text(text: *const c_char) -> String {
    if text.is_null() { String::new() } else { unsafe { CStr::from_ptr(text) }.to_string_lossy().trim_end().to_owned() }
}

/// # Safety
/// `data` is null or points to `length` bytes.
unsafe fn bytes(data: *const c_uchar, length: usize) -> Vec<u8> {
    if data.is_null() { Vec::new() } else { unsafe { slice::from_raw_parts(data, length) }.to_vec() }
}

fn log(source: &'static str, level: c_int, message: *const c_char) {
    // SAFETY: the C side passes a buffer of its own that lives through the call.
    let message = unsafe { text(message) };
    match level {
        2 => tracing::error!(target: "video", source, "{message}"),
        1 => tracing::warn!(target: "video", source, "{message}"),
        _ => tracing::info!(target: "video", source, "{message}"),
    }
}

#[unsafe(no_mangle)]
extern "C" fn goVTLog(message: *mut c_char) {
    log("session", 0, message);
}

#[unsafe(no_mangle)]
extern "C" fn goVKLog(message: *mut c_char, level: c_int) {
    log("renderer", level, message);
}

#[unsafe(no_mangle)]
extern "C" fn goMetalLog(message: *mut c_char, level: c_int) {
    log("metal", level, message);
}

#[unsafe(no_mangle)]
extern "C" fn goGLLog(message: *mut c_char, level: c_int) {
    log("opengl", level, message);
}

#[unsafe(no_mangle)]
extern "C" fn goGPUSafeModeDecoderRejected(level: c_int, reason: *const c_char) {
    // SAFETY: as in `log`.
    let reason = unsafe { text(reason) };
    tracing::warn!(target: "video", level, reason, "the GPU's decoder is not safe to use");
    send(Event::DecoderRejected { level, reason });
}

#[unsafe(no_mangle)]
extern "C" fn goMoonlightStage(stage: c_int, result: c_int, error: c_int) {
    // SAFETY: returns a static string for every stage number.
    let name = unsafe { text(ffi::LiGetStageName(stage)) };
    if result < 0 {
        tracing::error!(target: "session", name, error, "a stage failed");
        send(Event::StageFailed { name, error });
    } else {
        tracing::debug!(target: "session", name, result, "stage");
        send(Event::Stage { name });
    }
}

#[unsafe(no_mangle)]
extern "C" fn goMoonlightConnected() {
    send(Event::Connected);
}

#[unsafe(no_mangle)]
extern "C" fn goMoonlightTerminated(error: c_int) {
    tracing::info!(target: "session", error, "ended by the host");
    send(Event::Ended { error });
}

#[unsafe(no_mangle)]
extern "C" fn goVideoFormatNegotiated(format: c_int) {
    FORMAT.store(format, Ordering::Relaxed);
    send(Event::VideoFormat(format));
}

/// A frame no renderer took. The renderer is created before the session, so
/// there is nobody to give it to.
#[unsafe(no_mangle)]
extern "C" fn goVTFrame(_rgba: *mut u8, _width: c_int, _height: c_int, _stride: c_int) {}

#[unsafe(no_mangle)]
extern "C" fn goMoonlightRumble(pad: c_ushort, low: c_ushort, high: c_ushort) {
    send(Event::Rumble { pad, low, high });
}

#[unsafe(no_mangle)]
extern "C" fn goMoonlightPadMotion(pad: c_ushort, kind: c_uchar, rate_hz: c_ushort) {
    send(Event::MotionRate { pad, kind, rate_hz });
}

#[unsafe(no_mangle)]
extern "C" fn goMoonlightPadLight(pad: c_ushort, r: c_uchar, g: c_uchar, b: c_uchar) {
    send(Event::Light { pad, rgb: [r, g, b] });
}

/// Limelight.h: DS_EFFECT_PAYLOAD_SIZE.
const TRIGGER_EFFECT: usize = 10;

#[unsafe(no_mangle)]
extern "C" fn goMoonlightPadTriggers(pad: c_ushort, flags: c_uchar, left_kind: c_uchar, right_kind: c_uchar, left: *mut c_uchar, right: *mut c_uchar) {
    // SAFETY: both point to DS_EFFECT_PAYLOAD_SIZE bytes.
    let (left, right) = unsafe { (bytes(left, TRIGGER_EFFECT), bytes(right, TRIGGER_EFFECT)) };
    send(Event::Triggers { pad, flags, left: (left_kind, left), right: (right_kind, right) });
}

#[unsafe(no_mangle)]
extern "C" fn goMoonlightPadHaptics(pad: c_ushort, sequence: c_uint, pcm: *mut c_uchar, frames: c_ushort) {
    // SAFETY: two channels of 16-bit samples per frame.
    let pcm = unsafe { bytes(pcm, usize::from(frames) * 4) };
    send(Event::Haptics { pad, sequence, pcm });
}

#[unsafe(no_mangle)]
extern "C" fn goMoonlightPadAudio(pad: c_ushort, sequence: c_uint, format: c_uchar, data: *mut c_uchar, length: c_ushort, frames: c_ushort) {
    // SAFETY: `data` holds `length` bytes.
    let data = unsafe { bytes(data, length.into()) };
    send(Event::PadAudio { pad, sequence, format, data, frames });
}

#[unsafe(no_mangle)]
extern "C" fn goFrameSmoothingDecide(elapsed_ms: c_double, expected_ms: c_double, consecutive: c_int, step: *mut c_float) -> c_int {
    let Some(value) = smoothing::conceal(elapsed_ms, expected_ms, consecutive) else { return 0 };
    if !step.is_null() {
        // SAFETY: a valid out parameter when not null.
        unsafe { *step = value };
    }
    1
}

#[unsafe(no_mangle)]
extern "C" fn goFrameSmoothingMaxConsecutive() -> c_int {
    smoothing::MAX_CONSECUTIVE
}

#[unsafe(no_mangle)]
extern "C" fn goFrameSmoothingUpdateInterval(average_ms: c_double, interval_ms: c_double) -> c_double {
    smoothing::update_interval(average_ms, interval_ms)
}

/// The Go client's tuning aid.
#[unsafe(no_mangle)]
extern "C" fn goFrameSmoothingTraceWrite(_concealed: c_int, _t: c_double, _cx: c_double, _cy: c_double, _wx: c_double, _wy: c_double, _nonzero: c_double, _gap: c_double) {}

// Drawing over a frame on the CPU happens only without a renderer.
#[unsafe(no_mangle)]
extern "C" fn goNetGraphOverlay(_rgba: *mut u8, _width: c_int, _height: c_int, _stride: c_int, _bgr: c_int) {}
/// Frames the CPU has anyway.
#[unsafe(no_mangle)]
extern "C" fn goAIVisionOverlay(rgba: *mut u8, width: c_int, height: c_int, stride: c_int) {
    goAIVisionSample(rgba, width, height, stride);
}
/// Asked for every frame that stays in the graphics card.
#[unsafe(no_mangle)]
extern "C" fn goAIVisionShouldSample() -> c_int {
    sample::is_wanted().into()
}
#[unsafe(no_mangle)]
extern "C" fn goAIVisionSample(rgba: *mut u8, width: c_int, height: c_int, stride: c_int) {
    let (Ok(width), Ok(height), Ok(stride)) = (usize::try_from(width), usize::try_from(height), usize::try_from(stride)) else { return };
    if !rgba.is_null() && sample::is_wanted() {
        // SAFETY: the C code hands over a picture of this size for the call.
        sample::offer(unsafe { slice::from_raw_parts(rgba, stride * height) }, width, height, stride);
    }
}
/// Whether OpenGL is to be given frames the CPU has, too.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
extern "C" fn goCPUOverlayWanted() -> c_int {
    sample::is_wanted().into()
}
