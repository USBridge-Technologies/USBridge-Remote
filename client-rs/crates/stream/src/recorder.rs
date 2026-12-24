//! Notes every frame while a benchmark runs.

use std::ffi::c_int;

use crate::ffi;

/// Times are microseconds of the library's clock, `captured` of the host's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub bytes: u32,
    /// What the host took from capture to encoded.
    pub encode_ms: f64,
    pub complete: u64,
    pub decoded: u64,
    pub captured: u64,
}

/// There is one place for frames, so only one of these may be used at a time.
/// Dropping it ends the recording.
pub struct Recorder(());

const AT_ONCE: usize = 256;

// SAFETY, for every call: the C side copies at most as much as it is told
// there is room for, and is made for one reader next to the decoder.
impl Recorder {
    pub fn start() -> Self {
        unsafe { ffi::bench_frames_enable(1) };
        let this = Self(());
        // Left over from the last time.
        this.barcodes();
        this
    }

    /// Now, on the clock of the frames.
    pub fn clock(&self) -> u64 {
        unsafe { ffi::bench_now_us() }
    }

    /// The frames since the last call. They have to be fetched every minute.
    pub fn frames(&self) -> Vec<Frame> {
        let mut all = Vec::new();
        loop {
            let mut some = [ffi::BenchFrame::default(); AT_ONCE];
            let count = unsafe { ffi::bench_frames_drain(some.as_mut_ptr(), AT_ONCE as c_int) }.max(0) as usize;
            all.extend(some[..count].iter().map(|f| Frame {
                bytes: f.bytes,
                encode_ms: f64::from(f.host_tenths_ms) / 10.0,
                complete: f.enqueue_us,
                decoded: f.submit_us,
                captured: f.presentation_us,
            }));
            if count < AT_ONCE {
                return all;
            }
        }
    }

    /// The times drawn on frames: when each was decoded, by `wall_clock`, and
    /// what it said, in tenths of a millisecond.
    pub fn barcodes(&self) -> Vec<(i64, u32)> {
        let mut all = Vec::new();
        loop {
            let (mut at, mut drawn) = ([0; AT_ONCE], [0; AT_ONCE]);
            let count = unsafe { ffi::bench_latency_drain(at.as_mut_ptr(), drawn.as_mut_ptr(), AT_ONCE as c_int) }.max(0) as usize;
            all.extend(at.into_iter().zip(drawn).take(count));
            if count < AT_ONCE {
                return all;
            }
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        unsafe { ffi::bench_frames_enable(0) };
    }
}

/// Microseconds since 1970, by the clock the barcodes are timed with.
pub fn wall_clock() -> i64 {
    // SAFETY: reads the clock.
    unsafe { ffi::bench_wall_us() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_starts_empty_and_the_clocks_go() {
        let recorder = Recorder::start();
        assert!(recorder.frames().is_empty() && recorder.barcodes().is_empty());
        let (clock, wall) = (recorder.clock(), wall_clock());
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(recorder.clock() - clock >= 4000 && wall_clock() - wall >= 4000);
        assert!((wall_clock() / 1_000_000 - seconds_now()).abs() <= 1);
    }

    fn seconds_now() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs().cast_signed()
    }
}
