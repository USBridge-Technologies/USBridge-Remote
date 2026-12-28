use crate::{Area, Picture};

/// What a screen looks like in coarse: enough to tell where it changed, and
/// blind to the noise of a compressed video.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Glance {
    columns: usize,
    /// How bright each cell is, and how uneven.
    cells: Vec<(u8, u8)>,
    /// Pixels of the picture to a cell.
    side: f64,
}

/// In `Glance`s of a picture 1280 wide, about the height of a small letter.
const ACROSS: usize = 160;
/// A step on either scale that is no noise.
const STEP: u8 = 5;

impl Glance {
    pub fn of(picture: &Picture) -> Self {
        if picture.is_empty() {
            return Self::default();
        }
        let side = picture.width.div_ceil(ACROSS).max(1);
        let (columns, rows) = (picture.width.div_ceil(side), picture.height.div_ceil(side));
        // Every pixel of a big picture would take longer and tell no more.
        let step = (side / 8).max(1);
        let mut cells = vec![(0, 0); columns * rows];
        crate::picture::by_rows(&mut cells, columns, |row, line| {
            let mut values = Vec::new();
            for (column, cell) in line.iter_mut().enumerate() {
                values.clear();
                for y in (row * side..((row + 1) * side).min(picture.height)).step_by(step) {
                    let line = &picture.pixels[y * picture.width * 3..][..picture.width * 3];
                    let part = &line[column * side * 3..((column + 1) * side * 3).min(line.len())];
                    values.extend(part.chunks_exact(3).step_by(step).map(|p| (u32::from(p[0]) * 3 + u32::from(p[1]) * 6 + u32::from(p[2])) / 10));
                }
                let count = values.len().max(1) as u32;
                let mean = values.iter().sum::<u32>() / count;
                let uneven = values.iter().map(|v| v.abs_diff(mean)).sum::<u32>() / count;
                *cell = (mean as u8, uneven as u8);
            }
        });
        Self { columns, cells, side: side as f64 }
    }

    /// The cells that differ. All of them if the pictures differ in size.
    pub fn changed(&self, other: &Self) -> Vec<bool> {
        if (self.columns, self.cells.len()) != (other.columns, other.cells.len()) {
            return vec![true; other.cells.len()];
        }
        let differs = |a: u8, b: u8| a.abs_diff(b) > STEP;
        self.cells.iter().zip(&other.cells).map(|(a, b)| differs(a.0, b.0) || differs(a.1, b.1)).collect()
    }

    /// What holds all that differs, in pixels of the picture.
    pub fn changed_area(&self, other: &Self) -> Option<Area> {
        let cells = other.changed(self).into_iter().enumerate().filter(|(_, changed)| *changed);
        let columns = self.columns.max(1);
        let place = |cell: usize| ((cell % columns) as f64 * self.side, (cell / columns) as f64 * self.side);
        cells.map(|(cell, _)| place(cell)).map(|(x, y)| Area { x1: x, y1: y, x2: x + self.side, y2: y + self.side }).reduce(|a, b| a.around(&b))
    }

    /// Whether `area` of the picture looks the same in both.
    pub fn same_in(&self, other: &Self, area: &Area) -> bool {
        let changed = self.changed(other);
        self.columns == other.columns && !changed.is_empty() && self.within(area).all(|cell| changed.get(cell) == Some(&false))
    }

    fn within(&self, area: &Area) -> impl Iterator<Item = usize> + use<> {
        let columns = self.columns;
        let cell = |v: f64| (v.max(0.0) / self.side.max(1.0)) as usize;
        let (left, right) = (cell(area.x1), cell(area.x2).min(columns.saturating_sub(1)));
        let (top, bottom) = (cell(area.y1), cell(area.y2).min((self.cells.len() / columns.max(1)).saturating_sub(1)));
        (top..=bottom).flat_map(move |y| (left..=right).map(move |x| y * columns + x))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_sees_a_word_come_and_no_noise() {
        let mut before = Picture::new(1920, 1080, 100);
        let first = Glance::of(&before);
        for (i, v) in before.pixels.iter_mut().enumerate() {
            *v += (i % 3) as u8;
        }
        assert!(!first.changed(&Glance::of(&before)).contains(&true), "noise");
        for y in 500..514 {
            for x in (300..340).filter(|x| x % 6 < 2) {
                before.pixels[(y * 1920 + x) * 3..][..3].fill(230);
            }
        }
        let then = Glance::of(&before);
        assert!(!first.same_in(&then, &Area { x1: 295.0, y1: 495.0, x2: 345.0, y2: 520.0 }));
        assert!(first.same_in(&then, &Area { x1: 900.0, y1: 495.0, x2: 1000.0, y2: 520.0 }));
        let area = then.changed_area(&first).unwrap();
        assert!(area.x1 <= 300.0 && area.x2 >= 340.0 && area.width() < 80.0 && area.height() < 50.0 && then.changed_area(&then).is_none(), "{area:?}");
        assert!(first.changed(&Glance::of(&Picture::new(800, 600, 100))).iter().all(|c| *c), "another size");
    }
}
