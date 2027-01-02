//! The cursor of the Go client (`cursor-pointer.svg`), for a renderer that
//! draws one itself.

const SIZE: (f32, f32) = (18.0, 24.0);
const CORNERS: [(f32, f32); 7] = [(1.0, 1.0), (1.0, 18.0), (5.0, 14.0), (8.0, 22.0), (11.0, 21.0), (8.0, 13.0), (14.0, 13.0)];
/// How large it is on a phone.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub const CURSOR_SCALE: f32 = 0.7;
const FILL: [u8; 4] = [0x93, 0xC5, 0x72, 0xFF];
const EDGE: [u8; 4] = [0, 0, 0, 0xFF];
/// To either side of the outline.
const EDGE_WIDTH: f32 = 0.75;

/// Red, green, blue and alpha of its pixels, clear or solid, and its size.
pub fn arrow(scale: f32) -> (Vec<u8>, u32, u32) {
    let (width, height) = ((SIZE.0 * scale).round() as u32, (SIZE.1 * scale).round() as u32);
    let at = |v: u32| (v as f32 + 0.5) / scale;
    let pixels = (0..height).flat_map(|y| (0..width).flat_map(move |x| color((at(x), at(y))))).collect();
    (pixels, width, height)
}

fn color((x, y): (f32, f32)) -> [u8; 4] {
    let (mut inside, mut nearest) = (false, f32::MAX);
    for (i, &(ax, ay)) in CORNERS.iter().enumerate() {
        let (bx, by) = CORNERS[(i + 1) % CORNERS.len()];
        let (dx, dy) = (bx - ax, by - ay);
        if (ay > y) != (by > y) && x < ax + dx * (y - ay) / dy {
            inside = !inside;
        }
        let along = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        nearest = nearest.min((x - ax - along * dx).hypot(y - ay - along * dy));
    }
    if nearest <= EDGE_WIDTH { EDGE } else if inside { FILL } else { [0; 4] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_points_up_left() {
        let (pixels, width, height) = arrow(2.0);
        assert_eq!((width, height, pixels.len()), (36, 48, 36 * 48 * 4));
        let at = |x: u32, y: u32| &pixels[((y * width + x) * 4) as usize..][..4];
        assert_eq!((at(2, 2), at(6, 20), at(30, 4)), (&EDGE[..], &FILL[..], &[0; 4][..]));
    }
}
