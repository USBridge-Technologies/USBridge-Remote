//! Copies of single frames, for those who want to look at the picture.
//!
//! Frames stay in the graphics card, so each copy is asked for.

use std::{sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::{AtomicBool, Ordering}, mpsc::{SyncSender, sync_channel}}, time::Duration};

/// Rows of red, green, blue and alpha without gaps.
#[derive(Debug, PartialEq)]
pub struct Sample {
    pub pixels: Vec<u8>,
    pub width: usize,
    pub height: usize,
}

type Waiting = Vec<SyncSender<Arc<Sample>>>;

static WAITING: Mutex<Waiting> = Mutex::new(Vec::new());
/// Asked for every frame, without a lock.
static WANTED: AtomicBool = AtomicBool::new(false);

fn waiting() -> MutexGuard<'static, Waiting> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The next frame, or `None` when none comes in time.
pub fn next_frame(within: Duration) -> Option<Arc<Sample>> {
    let (sender, receiver) = sync_channel(1);
    {
        let mut waiting = waiting();
        waiting.push(sender);
        WANTED.store(true, Ordering::Relaxed);
    }
    // One that comes later finds nobody; it costs a copy.
    receiver.recv_timeout(within).ok()
}

pub(crate) fn is_wanted() -> bool {
    WANTED.load(Ordering::Relaxed)
}

/// `rows` are `stride` bytes apart.
pub(crate) fn offer(rows: &[u8], width: usize, height: usize, stride: usize) {
    if !is_wanted() || width == 0 || stride < width * 4 || rows.len() < stride * height {
        return;
    }
    let everyone = {
        let mut waiting = waiting();
        WANTED.store(false, Ordering::Relaxed);
        std::mem::take(&mut *waiting)
    };
    // On the decoder's thread: a copy of whole rows, never pixel by pixel.
    let line = width * 4;
    let pixels = if stride == line {
        rows[..line * height].to_vec()
    } else {
        let mut pixels = Vec::with_capacity(line * height);
        rows.chunks(stride).take(height).for_each(|row| pixels.extend_from_slice(&row[..line]));
        pixels
    };
    let sample = Arc::new(Sample { pixels, width, height });
    for one in everyone {
        let _ = one.try_send(sample.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_who_wait_get_the_same_frame_once() {
        offer(&[1; 16], 2, 2, 8);
        let ask = || std::thread::spawn(|| next_frame(Duration::from_secs(5)));
        let two = [ask(), ask()];
        while waiting().len() < 2 {
            std::thread::yield_now();
        }
        // Too short to be one, and then one with gaps between its rows.
        offer(&[1; 8], 2, 2, 8);
        offer(&[1, 1, 1, 1, 9, 9, 2, 2, 2, 2, 9, 9], 1, 2, 6);
        for one in two {
            let sample = one.join().unwrap().unwrap();
            assert_eq!((sample.pixels.as_slice(), sample.width, sample.height), (&[1, 1, 1, 1, 2, 2, 2, 2][..], 1, 2));
        }
        assert!(!is_wanted() && next_frame(Duration::from_millis(1)).is_none());
    }
}
