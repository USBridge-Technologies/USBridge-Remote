//! The microphone through WASAPI, with the C code of the Go client. Cameras are in
//! `camera`, MIDI is in `midi`.

use std::{
    ffi::{CString, c_char, c_int, c_uchar, c_void},
    ptr::{self, NonNull},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use windows_sys::{
    Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
    core::w,
};

use super::{Capture, CaptureError, Inputs, Piece, Sink, Source, camera, listed, midi, opened, parse, pause};

/// 20 ms at 48 kHz, one Opus frame.
const FRAME: usize = 960;
/// A frame and a half: on time it is there, and a stalled device is noticed.
const FRAME_WAIT_MS: c_int = 30;
/// Limelight.h: LI_MIC_MAX_FRAME.
const LARGEST_VOICE: usize = 200;
/// Until a microphone that went away is looked for again.
const REOPEN: Duration = Duration::from_secs(1);
/// `mic_ring`.
#[repr(C)]
struct CMicrophone(c_void);
#[repr(C)]
struct COpus(c_void);

unsafe extern "C" {
    fn us_mic_list() -> *mut c_char;
    fn us_mic_want(id: *const c_char);
    fn us_mic_read(mic: *mut CMicrophone, pcm: *mut i16, samples: c_int, timeout_ms: c_int) -> c_int;
    fn us_free(text: *mut c_void);
    fn plat_mic_open(error: *mut c_char, length: c_int) -> *mut CMicrophone;
    fn plat_mic_close(mic: *mut CMicrophone);

    fn opus_encoder_create(rate: i32, channels: c_int, application: c_int, error: *mut c_int) -> *mut COpus;
    fn opus_encoder_ctl(encoder: *mut COpus, request: c_int, ...) -> c_int;
    fn opus_encode(encoder: *mut COpus, pcm: *const i16, samples: c_int, out: *mut c_uchar, length: i32) -> i32;
    fn opus_encoder_destroy(encoder: *mut COpus);
}

pub fn inputs() -> Inputs {
    Inputs { microphones: parse(&listed(us_mic_list, us_free), '\x1e', '\x1f'), midi: midi::inputs(), cameras: camera::inputs() }
}

pub fn start(source: &Source, send: Sink) -> Result<Capture, CaptureError> {
    match source.clone() {
        Source::Microphone(id) => {
            let open = move || Ok((Microphone::open(&id)?, Encoder::new()?, id));
            Capture::spawn("microphone", open, |(mic, encoder, id), stop| speak(&id, mic, encoder, send, stop))
        }
        Source::Midi(id) => midi::start(id, send),
        Source::Camera(id) => camera::start(id, send),
    }
}

/// Whether the privacy settings keep desktop apps from `what`: for the whole
/// computer, for this user, or for programs that are not from the store.
pub fn denied(what: &str) -> bool {
    const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
    let says_no = |root: HKEY, path: String| {
        let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
        let mut value = [0u16; 32];
        let mut size = size_of_val(&value) as u32;
        // SAFETY: the path ends with a zero, and `size` is that of the buffer.
        let result = unsafe { RegGetValueW(root, path.as_ptr(), w!("Value"), RRF_RT_REG_SZ, ptr::null_mut(), value.as_mut_ptr().cast(), &mut size) };
        let end = value.iter().position(|c| *c == 0).unwrap_or(value.len());
        result == 0 && String::from_utf16_lossy(&value[..end]).eq_ignore_ascii_case("deny")
    };
    says_no(HKEY_LOCAL_MACHINE, format!(r"{STORE}\{what}")) || says_no(HKEY_CURRENT_USER, format!(r"{STORE}\{what}")) || says_no(HKEY_CURRENT_USER, format!(r"{STORE}\{what}\NonPackaged"))
}

struct Microphone(NonNull<CMicrophone>);

impl Microphone {
    fn open(id: &str) -> Result<Self, CaptureError> {
        let id = CString::new(id).unwrap_or_default();
        // SAFETY: the id is copied; only the one capture of a microphone opens
        // it, so nobody else changes the wanted id meanwhile.
        let open = |error, length| unsafe {
            us_mic_want(id.as_ptr());
            plat_mic_open(error, length)
        };
        opened(open, || denied("microphone").then_some(CaptureError::MicrophoneDenied)).map(Self)
    }

    /// `None` when no whole frame came in time, an error when the device went.
    fn read(&self, pcm: &mut [i16; FRAME]) -> Result<Option<()>, CaptureError> {
        // SAFETY: open, and it fills as many samples as it is told.
        match unsafe { us_mic_read(self.0.as_ptr(), pcm.as_mut_ptr(), FRAME as c_int, FRAME_WAIT_MS) } {
            1 => Ok(Some(())),
            0 => Ok(None),
            _ => Err(CaptureError::Gone),
        }
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        // SAFETY: opened, and closed only here.
        unsafe { plat_mic_close(self.0.as_ptr()) };
    }
}

/// Speech as the hosts expect it: Opus, 48 kHz, mono.
struct Encoder(NonNull<COpus>);

impl Encoder {
    fn new() -> Result<Self, CaptureError> {
        // opus_defines.h
        const APPLICATION_VOIP: c_int = 2048;
        const SET_BITRATE: c_int = 4002;
        const SET_SIGNAL: c_int = 4024;
        const SIGNAL_VOICE: c_int = 3001;
        let mut error = 0;
        // SAFETY: as opus.h describes.
        let encoder = unsafe { opus_encoder_create(48_000, 1, APPLICATION_VOIP, &mut error) };
        let encoder = NonNull::new(encoder).ok_or_else(|| CaptureError::Failed(format!("Opus error {error}")))?;
        // SAFETY: both take one 32-bit number.
        unsafe {
            opus_encoder_ctl(encoder.as_ptr(), SET_BITRATE, 48_000 as c_int);
            opus_encoder_ctl(encoder.as_ptr(), SET_SIGNAL, SIGNAL_VOICE);
        }
        Ok(Self(encoder))
    }

    fn encode<'a>(&mut self, pcm: &[i16; FRAME], out: &'a mut [u8; LARGEST_VOICE]) -> Option<&'a [u8]> {
        // SAFETY: the lengths are those of the buffers.
        let length = unsafe { opus_encode(self.0.as_ptr(), pcm.as_ptr(), FRAME as c_int, out.as_mut_ptr(), LARGEST_VOICE as i32) };
        usize::try_from(length).ok().filter(|l| *l > 0).map(|l| &out[..l])
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: created, and destroyed only here.
        unsafe { opus_encoder_destroy(self.0.as_ptr()) };
    }
}

fn speak(id: &str, mic: Microphone, mut encoder: Encoder, mut send: Sink, stop: &AtomicBool) {
    let (mut mic, mut number) = (Some(mic), 0u16);
    let (mut pcm, mut out) = ([0; FRAME], [0; LARGEST_VOICE]);
    while !stop.load(Ordering::Acquire) {
        let Some(open) = &mic else {
            // Plugged in anew, or another one is the system's own now.
            mic = Microphone::open(id).ok();
            if mic.is_none() {
                pause(REOPEN, stop);
            }
            continue;
        };
        match open.read(&mut pcm) {
            Ok(Some(())) => {
                number = number.wrapping_add(1);
                if let Some(opus) = encoder.encode(&pcm, &mut out) {
                    send(Piece::Voice { number, opus });
                }
            }
            Ok(None) => {}
            Err(_) => {
                tracing::info!(target: "uplink", "the microphone went away or another one is wanted, opening again");
                mic = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::Input, *};

    #[test]
    fn lists_are_read_record_by_record() {
        let named = |id: &str, name: &str| Input { id: id.into(), name: name.into() };
        assert_eq!(parse("{0.1}\x1fHeadset (Jabra)\x1e{0.2}\x1f\x1e", '\x1e', '\x1f'), [named("{0.1}", "Headset (Jabra)"), named("{0.2}", "{0.2}")]);
        assert_eq!(parse("\\\\?\\usb#a\tHD Webcam\n\n\tno id\n", '\n', '\t'), [named("\\\\?\\usb#a", "HD Webcam")]);
        assert!(parse("", '\n', '\t').is_empty());
    }

    /// For a look at a real computer; it turns nothing on.
    #[test]
    #[ignore = "depends on what is connected"]
    fn devices_of_this_computer() {
        let started = std::time::Instant::now();
        let found = inputs();
        println!("{} microphones, {} MIDI inputs, {} cameras in {:?}", found.microphones.len(), found.midi.len(), found.cameras.len(), started.elapsed());
    }

    #[test]
    fn a_frame_of_speech_fits_a_message() {
        let mut encoder = Encoder::new().unwrap();
        // Noise is the hardest to pack.
        let mut seed = 1u32;
        for _ in 0..50 {
            let pcm = std::array::from_fn(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) as i16
            });
            let mut out = [0; LARGEST_VOICE];
            assert!(encoder.encode(&pcm, &mut out).is_some());
        }
    }
}
