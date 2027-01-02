use serde::Serialize;

/// In pixels of the whole picture.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Area {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

impl Area {
    pub fn width(&self) -> f64 {
        self.x2 - self.x1
    }

    pub fn height(&self) -> f64 {
        self.y2 - self.y1
    }

    pub fn middle(&self) -> (f64, f64) {
        ((self.x1 + self.x2) / 2.0, (self.y1 + self.y2) / 2.0)
    }

    pub fn scaled(&self, by: f64) -> Self {
        Self { x1: self.x1 * by, y1: self.y1 * by, x2: self.x2 * by, y2: self.y2 * by }
    }

    pub(crate) fn moved(&self, x: f64, y: f64) -> Self {
        Self { x1: self.x1 + x, y1: self.y1 + y, x2: self.x2 + x, y2: self.y2 + y }
    }

    /// How much of it lies in `other`, up to 1.
    pub(crate) fn part_in(&self, other: &Self) -> f64 {
        if !self.touches(other) || self.size() <= 0.0 {
            return 0.0;
        }
        (self.x2.min(other.x2) - self.x1.max(other.x1)) * (self.y2.min(other.y2) - self.y1.max(other.y1)) / self.size()
    }

    pub(crate) fn size(&self) -> f64 {
        self.width() * self.height()
    }

    pub(crate) fn grown(&self, by: f64) -> Self {
        Self { x1: self.x1 - by, y1: self.y1 - by, x2: self.x2 + by, y2: self.y2 + by }
    }

    pub(crate) fn around(&self, other: &Self) -> Self {
        Self { x1: self.x1.min(other.x1), y1: self.y1.min(other.y1), x2: self.x2.max(other.x2), y2: self.y2.max(other.y2) }
    }

    pub(crate) fn touches(&self, other: &Self) -> bool {
        self.x1 < other.x2 && self.x2 > other.x1 && self.y1 < other.y2 && self.y2 > other.y1
    }

    /// How far apart their middles are from side to side.
    pub(crate) fn aside(&self, other: &Self) -> f64 {
        ((self.x1 + self.x2) - (other.x1 + other.x2)).abs() / 2.0
    }

    /// What they share of what they cover together.
    fn overlap(&self, other: &Self) -> f64 {
        if !self.touches(other) {
            return 0.0;
        }
        let shared = (self.x2.min(other.x2) - self.x1.max(other.x1)) * (self.y2.min(other.y2) - self.y1.max(other.y1));
        shared / (self.size() + other.size() - shared)
    }
}

/// The best of those that lie over each other by more than `most`.
pub(crate) fn best_of<T>(mut found: Vec<T>, area: impl Fn(&T) -> &Area, worth: impl Fn(&T) -> f64, most: f64) -> Vec<T> {
    found.sort_by(|a, b| worth(b).total_cmp(&worth(a)));
    let mut kept: Vec<T> = Vec::new();
    for one in found {
        if kept.iter().all(|k| area(k).overlap(area(&one)) <= most) {
            kept.push(one);
        }
    }
    kept
}

/// Where small things sit so close together that a closer look may tell more.
pub(crate) fn crowded(areas: impl Iterator<Item = Area>) -> Vec<Area> {
    const SMALL: f64 = 56.0;
    const CLOSE: f64 = 0.6;
    const FEWEST: usize = 3;
    const MARGIN: f64 = 12.0;
    const MOST: usize = 6;
    let near = |a: &Area, b: &Area| {
        let across = (b.x1 - a.x2).max(a.x1 - b.x2).max(0.0);
        let down = (b.y1 - a.y2).max(a.y1 - b.y2).max(0.0);
        let size = (a.width() + a.height() + b.width() + b.height()) / 4.0;
        (across <= size * CLOSE && down <= size * 2.0) || (down <= size * CLOSE && across <= size * 2.0)
    };
    let mut left: Vec<Area> = areas.filter(|a| a.width() > 0.0 && a.height() > 0.0 && a.width() <= SMALL && a.height() <= SMALL).collect();
    // The surest first.
    left.reverse();
    let mut found = Vec::new();
    while let (Some(first), true) = (left.pop(), found.len() < MOST) {
        let mut group = vec![first];
        let mut at = 0;
        while at < group.len() {
            let one = group[at];
            group.extend(left.extract_if(.., |other| near(&one, other)));
            at += 1;
        }
        if group.len() >= FEWEST {
            found.push(group.iter().fold(first, |all, a| all.around(a)).grown(MARGIN));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x1: f64, y1: f64, x2: f64, y2: f64) -> Area {
        Area { x1, y1, x2, y2 }
    }

    #[test]
    fn of_two_over_each_other_the_better_stays() {
        let found = vec![(area(0.0, 0.0, 10.0, 10.0), 0.4), (area(1.0, 0.0, 11.0, 10.0), 0.9), (area(50.0, 0.0, 60.0, 10.0), 0.1)];
        let kept = best_of(found, |f| &f.0, |f| f.1, 0.1);
        assert_eq!(kept.iter().map(|k| k.1).collect::<Vec<_>>(), [0.9, 0.1]);
    }

    #[test]
    fn a_row_of_small_icons_is_crowded() {
        let icon = |x: f64| area(x, 0.0, x + 20.0, 20.0);
        assert_eq!(crowded([icon(0.0), icon(25.0), icon(50.0), icon(500.0)].into_iter()), [area(-12.0, -12.0, 82.0, 32.0)]);
        assert!(crowded([icon(0.0), icon(25.0)].into_iter()).is_empty());
    }
}
