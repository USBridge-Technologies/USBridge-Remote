//! From the numbers of the models to areas and letters.

use crate::{Area, Icon, area::best_of};

pub(crate) const ICON_SIZE: usize = 640;
/// Places the icon model looks at.
pub(crate) const ANCHORS: usize = 8400;
pub(crate) fn icons(raw: &[f32]) -> Vec<Icon> {
    const SURE: f32 = 0.05;
    const OVERLAP: f64 = 0.1;
    if raw.len() != 5 * ANCHORS {
        return Vec::new();
    }
    let value = |row: usize, i: usize| f64::from(raw[row * ANCHORS + i]);
    let icon = |i: usize| {
        let (x, y, w, h) = (value(0, i), value(1, i), value(2, i) / 2.0, value(3, i) / 2.0);
        Icon { bbox: Area { x1: x - w, y1: y - h, x2: x + w, y2: y + h }, confidence: value(4, i), ..Icon::default() }
    };
    let found = (0..ANCHORS).filter(|i| raw[4 * ANCHORS + i] > SURE).map(icon).collect();
    best_of(found, |i| &i.bbox, |i| i.confidence, OVERLAP)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_come_from_their_middles() {
        let mut raw = vec![0.0; 5 * ANCHORS];
        for (i, sure) in [(7, 0.8), (8, 0.6), (9, 0.04)] {
            for (row, value) in [100.0, 50.0, 20.0, 10.0, sure].into_iter().enumerate() {
                raw[row * ANCHORS + i] = value;
            }
        }
        let found = icons(&raw);
        assert_eq!(found.len(), 1, "one over the other, and one unsure");
        assert_eq!(found[0].bbox, Area { x1: 90.0, y1: 45.0, x2: 110.0, y2: 55.0 });
        assert!(icons(&[0.0; 3]).is_empty());
    }
}
