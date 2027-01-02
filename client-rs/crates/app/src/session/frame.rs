//! Where the machine's screen is in the frames of the stream. A streamer that
//! is asked for another shape than the screen has puts black bars beside it.

use usbridge_core::api::types::VideoInfo;

use super::choices::fit;

/// Shapes closer than this are the same: sizes are rounded.
const CLOSE: f32 = 0.004;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    size: (u32, u32),
    /// The screen in it: where it begins and its size, in parts of the frame.
    screen: [f32; 4],
    /// The host places the mouse on its screen, not in the frame with the bars.
    on_desktop: bool,
}

/// The largest mode is the screen itself.
fn desktop(info: &VideoInfo) -> (u32, u32) {
    let modes = info.capture_modes.iter().map(|m| (m.width, m.height));
    modes.chain([(info.width, info.height)]).max_by_key(|(w, h)| u64::from(*w) * u64::from(*h)).unwrap_or_default()
}

fn aspect((width, height): (u32, u32)) -> Option<f32> {
    (width > 0 && height > 0).then(|| width as f32 / height as f32)
}

/// Where a picture of one shape is in the middle of a frame of another.
fn within(frame: (u32, u32), picture: (u32, u32)) -> [f32; 4] {
    let (Some(outer), Some(inner)) = (aspect(frame), aspect(picture)) else { return [0.0, 0.0, 1.0, 1.0] };
    let share = inner / outer;
    if (share - 1.0).abs() <= CLOSE {
        [0.0, 0.0, 1.0, 1.0]
    } else if share > 1.0 {
        [0.0, (1.0 - 1.0 / share) / 2.0, 1.0, 1.0 / share]
    } else {
        [(1.0 - share) / 2.0, 0.0, share, 1.0]
    }
}

impl Frame {
    /// Of a stream in the size `asked`. `info` is what the machine says of its
    /// screen; what a KVM captures is the whole screen in any size.
    pub fn new(asked: (u32, u32), info: Option<&VideoInfo>, kvm: bool, on_desktop: bool) -> Self {
        let whole = Self { size: asked, screen: [0.0, 0.0, 1.0, 1.0], on_desktop };
        let Some(info) = info.filter(|_| !kvm) else { return whole };
        let desktop = desktop(info);
        // Some streamers send the picture in its own shape, without bars.
        let shape = info.source.as_ref().and_then(|source| match source.picture_shape.as_str() {
            "source" if source.width > 0 && source.height > 0 => Some((source.width, source.height)),
            "source" | "desktop" => Some(desktop),
            _ => None,
        });
        let size = match shape.filter(|s| aspect(*s).is_some()) {
            Some(shape) => {
                let (_, _, width, height) = fit((0, 0, asked.0 as i32, asked.1 as i32), shape);
                (width.unsigned_abs(), height.unsigned_abs())
            }
            None => asked,
        };
        Self { size, screen: within(size, desktop), ..whole }
    }

    pub fn screen(&self) -> [f32; 4] {
        self.screen
    }

    /// The shape of what is seen: the screen alone if the bars are cut off.
    pub fn shown(&self, cut: bool) -> (u32, u32) {
        let [_, _, width, height] = if cut { self.screen } else { [0.0, 0.0, 1.0, 1.0] };
        let side = |size: u32, share: f32| (size as f32 * share).round() as u32;
        (side(self.size.0, width), side(self.size.1, height))
    }

    /// A place on the screen as one in the frame. Both are in parts of it.
    pub fn in_frame(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let [left, top, width, height] = self.screen;
        (left + x * width, top + y * height)
    }

    /// Where the host is to put the mouse for a place in what is seen.
    pub fn for_host(&self, (x, y): (f32, f32), cut: bool) -> (f32, f32) {
        let [left, top, width, height] = self.screen;
        let inside = |v: f32| v.clamp(0.0, 1.0);
        let on_screen = if cut { (x, y) } else { ((x - left) / width, (y - top) / height) };
        let on_screen = (inside(on_screen.0), inside(on_screen.1));
        if self.on_desktop { on_screen } else { self.in_frame(on_screen) }
    }
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::{CaptureMode, VideoSource};

    use super::*;

    fn info(size: (u32, u32), shape: &str) -> VideoInfo {
        let modes = [size, (1280, 720)].map(|(width, height)| CaptureMode { width, height, ..Default::default() });
        VideoInfo { width: size.0, height: size.1, capture_modes: modes.into(), source: Some(VideoSource { picture_shape: shape.into(), ..Default::default() }), ..Default::default() }
    }

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 0.001 && (a.1 - b.1).abs() < 0.001
    }

    #[test]
    fn bars_are_cut_off_and_the_mouse_knows_of_them() {
        let frame = Frame::new((1920, 1080), Some(&info((1440, 900), "")), false, true);
        assert_eq!((frame.shown(true), frame.shown(false)), ((1728, 1080), (1920, 1080)));
        assert!(near(frame.for_host((0.0, 1.0), true), (0.0, 1.0)));
        assert!(near(frame.in_frame((0.0, 1.0)), (0.05, 1.0)));
        // With the bars in sight a place on them is the edge of the screen.
        assert!(near(frame.for_host((0.02, 0.5), false), (0.0, 0.5)));
        assert!(near(frame.for_host((0.05 + 0.45, 0.5), false), (0.5, 0.5)));
    }

    #[test]
    fn sunshine_counts_the_bars() {
        let frame = Frame::new((1920, 1080), Some(&info((1440, 900), "")), false, false);
        assert!(near(frame.for_host((1.0, 0.5), true), (0.95, 0.5)));
        assert!(near(frame.for_host((0.3, 0.5), false), (0.3, 0.5)));
    }

    #[test]
    fn a_picture_in_its_own_shape_has_no_bars() {
        for shape in ["source", "desktop"] {
            let frame = Frame::new((1920, 1080), Some(&info((1440, 900), shape)), false, true);
            assert_eq!((frame.shown(true), frame.screen()), ((1728, 1080), [0.0, 0.0, 1.0, 1.0]), "{shape}");
        }
    }

    #[test]
    fn what_is_not_known_or_captured_is_the_whole_frame() {
        let size = (1920, 1080);
        for frame in [Frame::new(size, None, false, true), Frame::new(size, Some(&info((1440, 900), "")), true, true), Frame::new(size, Some(&info((0, 0), "")), false, true)] {
            assert_eq!(frame.shown(true).1, 1080);
        }
        assert_eq!(Frame::new(size, Some(&info((1440, 900), "")), true, true).screen(), [0.0, 0.0, 1.0, 1.0]);
    }
}
