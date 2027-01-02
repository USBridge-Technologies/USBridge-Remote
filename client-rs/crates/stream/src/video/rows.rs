//! Gaps with rounded corners for renderers that only cut out rectangles.

use std::ffi::c_int;

use super::{Hole, Rect};

/// All of them, in no more than `most` rectangles.
pub fn rows(holes: &[Hole], most: usize) -> Vec<[c_int; 4]> {
    let each = most / holes.len().max(1);
    holes.iter().flat_map(|hole| split(hole, each)).collect()
}

/// Rounded corners as rows, each as wide as the shape is there; coarser ones
/// when that would be more than `most` rectangles.
fn split(hole: &Hole, most: usize) -> Vec<[c_int; 4]> {
    let Rect { x, y, width, height } = hole.area;
    if width <= 0 || height <= 0 {
        return Vec::new();
    }
    let radius = hole.radius.clamp(0, width.min(height) / 2);
    let mut rows = vec![[x, y + radius, width, height - 2 * radius]];
    rows.retain(|row| row[3] > 0);
    let steps = radius.min((most.saturating_sub(1) / 2).try_into().unwrap_or(c_int::MAX));
    for step in 0..steps {
        let (from, to) = (radius * step / steps, radius * (step + 1) / steps);
        // From the middle of the row to the middle of the corner's circle.
        let up = f64::from(radius) - f64::from(from + to) / 2.0;
        let inset = (f64::from(radius) - (f64::from(radius).powi(2) - up * up).sqrt()).round() as c_int;
        let wide = width - 2 * inset;
        if wide > 0 {
            rows.push([x + inset, y + from, wide, to - from]);
            rows.push([x + inset, y + height - to, wide, to - from]);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn covers(rows: &[[c_int; 4]], x: c_int, y: c_int) -> usize {
        rows.iter().filter(|[left, top, width, height]| (*left..left + width).contains(&x) && (*top..top + height).contains(&y)).count()
    }

    #[test]
    fn a_rounded_hole_is_whole_but_for_its_corners() {
        let hole = Hole { area: Rect { x: 10, y: 20, width: 60, height: 40 }, radius: 12 };
        let rows = split(&hole, 200);
        assert_eq!(rows.len(), 25);
        for (x, y) in [(10, 20), (69, 20), (10, 59), (69, 59)] {
            assert_eq!(covers(&rows, x, y), 0, "the corner {x}, {y}");
        }
        for (x, y) in [(40, 20), (40, 59), (10, 40), (69, 40), (14, 24)] {
            assert_eq!(covers(&rows, x, y), 1, "{x}, {y}");
        }
        let area: c_int = rows.iter().map(|r| r[2] * r[3]).sum();
        let exact = 60.0 * 40.0 - (4.0 - std::f64::consts::PI) * 144.0;
        assert!((f64::from(area) - exact).abs() < 20.0, "{area} for {exact}");
    }

    #[test]
    fn holes_stay_within_what_the_renderer_takes() {
        let hole = |width, height, radius| Hole { area: Rect { x: 0, y: 0, width, height }, radius };
        assert_eq!(split(&hole(50, 30, 0), 9), [[0, 0, 50, 30]]);
        assert!(split(&hole(0, 30, 5), 9).is_empty());
        let circle = split(&hole(400, 400, 1000), 41);
        assert!(circle.len() <= 41, "{}", circle.len());
        assert_eq!((covers(&circle, 200, 0), covers(&circle, 200, 399), covers(&circle, 0, 0)), (1, 1, 0));
        assert!(rows(&[hole(400, 400, 100), hole(400, 400, 100)], 100).len() <= 100, "together");
        assert_eq!(split(&hole(400, 400, 20), 1), [[0, 20, 400, 360]], "at least most of it");
    }
}
