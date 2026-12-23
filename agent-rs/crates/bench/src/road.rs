//! A drive on an endless round course: always the same, so that every
//! streamer is measured with the same picture. After the example of
//! js-racer-turbo.

use std::f64::consts::PI;

use crate::paint::Cut;

pub const ROAD: f64 = 2000.0;
pub const LENGTH: f64 = 450.0;
pub const LANES: usize = 4;
/// How many pieces of the road one sees.
pub const SIGHT: usize = 240;
pub const EYE: f64 = 1000.0;
/// From the width of a picture to that of the road.
pub const SCALE: f64 = 0.3 / 470.0;
const STEP: f64 = 1.0 / 120.0;
const FASTEST: f64 = LENGTH * 60.0;
const CARS: usize = 48;
const PLAYER: f64 = 470.0 * SCALE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Thing {
    Streetlight,
    Palm,
    Tree(u8),
    Cactus,
    Bush(u8),
    DeadTree(u8),
    Stump,
    Boulder(u8),
    Billboard(u8),
}

use Thing::*;

const PLANTS: [Thing; 12] = [Palm, Tree(0), Tree(1), Cactus, Bush(0), Bush(1), DeadTree(0), DeadTree(1), Stump, Boulder(0), Boulder(1), Boulder(2)];
const BILLBOARDS: [Cut; 9] = [
    Cut(14.0, 52.0, 291.0, 167.0), Cut(14.0, 229.0, 213.0, 225.0), Cut(14.0, 463.0, 232.0, 226.0), Cut(14.0, 711.0, 271.0, 186.0), Cut(14.0, 904.0, 311.0, 212.0),
    Cut(14.0, 1125.0, 298.0, 209.0), Cut(311.0, 51.0, 299.0, 198.0), Cut(320.0, 258.0, 290.0, 248.0), Cut(293.0, 514.0, 317.0, 220.0),
];
const VEHICLES: [Cut; 6] = [
    Cut(22.0, 35.0, 232.0, 144.0), Cut(265.0, 35.0, 232.0, 139.0), Cut(507.0, 35.0, 230.0, 159.0), Cut(750.0, 35.0, 232.0, 125.0), Cut(991.0, 35.0, 259.0, 196.0), Cut(1260.0, 35.0, 298.0, 367.0),
];

impl Thing {
    pub fn cut(self) -> Cut {
        match self {
            Streetlight => Cut(578.0, 744.0, 319.0, 590.0),
            Palm => Cut(619.0, 21.0, 277.0, 690.0),
            Tree(0) => Cut(1105.0, 80.0, 378.0, 377.0),
            Tree(_) => Cut(1149.0, 489.0, 334.0, 344.0),
            Cactus => Cut(293.0, 754.0, 277.0, 142.0),
            Bush(0) => Cut(346.0, 904.0, 223.0, 212.0),
            Bush(_) => Cut(335.0, 1124.0, 235.0, 212.0),
            DeadTree(0) => Cut(906.0, 21.0, 189.0, 437.0),
            DeadTree(_) => Cut(906.0, 488.0, 234.0, 474.0),
            Stump => Cut(907.0, 988.0, 226.0, 173.0),
            Boulder(0) => Cut(1213.0, 845.0, 271.0, 239.0),
            Boulder(1) => Cut(907.0, 1187.0, 224.0, 147.0),
            Boulder(_) => Cut(1142.0, 1094.0, 342.0, 240.0),
            Billboard(n) => BILLBOARDS[usize::from(n)],
        }
    }
}

#[derive(Debug, Default)]
pub struct Piece {
    /// The heights of its ends.
    pub from: f64,
    pub to: f64,
    pub curve: f64,
    /// What stands beside it, and how far from the middle.
    pub things: Vec<(Thing, f64)>,
    pub cars: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct Car {
    pub cut: Cut,
    pub side: f64,
    at: f64,
    speed: f64,
}

impl Car {
    /// How much of its piece of the road it has behind it.
    pub fn progress(&self) -> f64 {
        self.at % LENGTH / LENGTH
    }

    fn width(&self) -> f64 {
        self.cut.2 * SCALE
    }
}

/// Numbers that look like chance, from 0 up to 1.
pub fn chance(of: u32) -> f64 {
    let mut x = of;
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb_352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    f64::from(x & 0x00ff_ffff) / f64::from(0x0100_0000)
}

struct Dice(u32);

impl Dice {
    fn next(&mut self) -> f64 {
        self.0 += 1;
        chance(self.0)
    }

    fn below(&mut self, end: usize) -> usize {
        (self.next() * end as f64) as usize
    }

    fn side(&mut self) -> f64 {
        if self.below(2) == 0 { -1.0 } else { 1.0 }
    }

    fn plant(&mut self) -> Thing {
        PLANTS[self.below(PLANTS.len())]
    }
}

#[derive(Debug, Default)]
pub struct Drive {
    pub pieces: Vec<Piece>,
    pub cars: Vec<Car>,
    time: f64,
    /// Along the course.
    pub at: f64,
    /// Across it: -1 and 1 are its edges.
    pub side: f64,
    /// -1 to the left, 1 to the right.
    pub steer: i8,
    /// How far the sky, the hills and the trees have turned.
    pub turned: [f64; 3],
}

fn overlap(one: f64, wide: f64, other: f64, other_wide: f64, part: f64) -> bool {
    (one - other).abs() <= (wide + other_wide) * part / 2.0
}

/// Which side to pass on: away from the edge, or from the other one.
fn past(me: f64, other: f64) -> f64 {
    if other <= 0.5 && (other < -0.5 || me > other) { 1.0 } else { -1.0 }
}

impl Drive {
    pub fn new() -> Self {
        let mut new = Self::default();
        new.build();
        new.furnish();
        new.fill();
        new
    }

    pub fn depth() -> f64 {
        1.0 / (100.0_f64 / 2.0).to_radians().tan()
    }

    /// How far before the eye the own car is.
    pub fn ahead() -> f64 {
        EYE * Self::depth()
    }

    pub fn length(&self) -> f64 {
        self.pieces.len() as f64 * LENGTH
    }

    fn height(&self) -> f64 {
        self.pieces.last().map_or(0.0, |p| p.to)
    }

    /// Goes into a curve, through it and out again, `n` pieces each, and up by
    /// `rise` lengths meanwhile.
    fn road(&mut self, n: usize, curve: f64, rise: f64) {
        let (start, all) = (self.height(), 3.0 * n as f64);
        for i in 0..3 * n {
            let part = (i % n) as f64 / n as f64;
            let curve = match i / n {
                0 => curve * part * part,
                1 => curve,
                _ => curve * (0.5 + (part * PI).cos() / 2.0),
            };
            let to = start + rise * LENGTH * (0.5 - (i as f64 / all * PI).cos() / 2.0);
            self.pieces.push(Piece { from: self.height(), to, curve, ..Piece::default() });
        }
    }

    fn build(&mut self) {
        const BUMPS: [(usize, f64, f64); 8] = [(10, 0.0, 5.0), (10, 0.0, -2.0), (10, 0.0, -5.0), (10, 0.0, 8.0), (10, 0.0, 5.0), (10, 0.0, -7.0), (10, 0.0, 5.0), (10, 0.0, -2.0)];
        const HILLS: [(usize, f64, f64); 6] = [(25, 0.0, 10.0), (25, 0.0, -20.0), (25, 2.0, 20.0), (25, 0.0, 0.0), (25, -2.0, 10.0), (25, 0.0, 0.0)];
        const SNAKE: [(usize, f64, f64); 5] = [(25, -2.0, 0.0), (25, 4.0, 20.0), (25, 2.0, -20.0), (25, -4.0, 40.0), (25, -2.0, -40.0)];
        let course: [&[(usize, f64, f64)]; 14] = [
            &[(25, 0.0, 0.0)], &HILLS, &SNAKE, &[(50, 4.0, 20.0)], &BUMPS, &HILLS, &[(100, 4.0, 40.0), (50, 0.0, 0.0), (50, 0.0, 60.0)], &SNAKE,
            &[(100, -4.0, 0.0), (100, 0.0, 60.0), (100, 4.0, -20.0)], &BUMPS, &[(100, 0.0, -40.0)], &[(50, 0.0, 0.0)], &SNAKE, &[],
        ];
        for &(n, curve, rise) in course.into_iter().flatten() {
            self.road(n, curve, rise);
        }
        // Down to where it began.
        self.road(150, -2.0, -self.height() / LENGTH);
    }

    fn put(&mut self, piece: usize, thing: Thing, side: f64) {
        if let Some(piece) = self.pieces.get_mut(piece) {
            piece.things.push((thing, side));
        }
    }

    fn furnish(&mut self) {
        let mut dice = Dice(42_000);
        let all = self.pieces.len();
        for n in 0..9_u8 {
            self.put(20 + usize::from(n) * 20, Billboard(n), -1.0);
        }
        for at in [240, all - 25] {
            self.put(at, Billboard(6), -1.2);
            self.put(at, Billboard(5), 1.2);
        }
        let mut n = 10;
        while n < 200 {
            self.put(n, Palm, 0.5 + dice.next() * 0.5);
            self.put(n, Palm, 1.0 + dice.next() * 2.0);
            n += 4 + n / 100;
        }
        for n in (250..all.min(1000)).step_by(5) {
            self.put(n, Streetlight, 1.1);
            for tree in [Tree(0), Tree(1)] {
                self.put(n + dice.below(5), tree, -1.0 - dice.next() * 2.0);
            }
        }
        for n in (200..all).step_by(3) {
            self.put(n, dice.plant(), dice.side() * (2.0 + dice.next() * 5.0));
        }
        for n in (1000..all - 50).step_by(100) {
            let side = dice.side();
            self.put(n + dice.below(50), Billboard(dice.below(BILLBOARDS.len()) as u8), -side);
            for _ in 0..16 {
                self.put(n + dice.below(50), dice.plant(), side * (1.5 + dice.next()));
            }
        }
    }

    fn fill(&mut self) {
        let mut dice = Dice(1_337_000);
        for n in 0..CARS {
            let car = Car { side: dice.next() * 1.6 - 0.8, at: dice.next() * self.length(), cut: VEHICLES[dice.below(VEHICLES.len())], speed: FASTEST * (0.28 + dice.next() * 0.38) };
            let piece = self.piece_at(car.at);
            self.pieces[piece].cars.push(n);
            self.cars.push(car);
        }
    }

    pub fn piece_at(&self, at: f64) -> usize {
        (at / LENGTH) as usize % self.pieces.len()
    }

    /// The pieces from one on, over the end of the course.
    fn from(&self, piece: usize) -> impl Iterator<Item = (usize, &Piece)> {
        (piece..).map(|n| n % self.pieces.len()).map(|n| (n, &self.pieces[n]))
    }

    fn speed() -> f64 {
        FASTEST * 0.92
    }

    /// How a car gets out of the way of a slower one, or of the edge.
    fn dodge(&self, car: &Car, here: usize, own: usize) -> f64 {
        if here > own + SIGHT {
            return 0.0;
        }
        for (n, (at, piece)) in self.from(here).enumerate().take(20).skip(1) {
            let away = |slower: f64| (car.speed - slower) / FASTEST / n as f64;
            if at == own && car.speed > Self::speed() && overlap(self.side, PLAYER, car.side, car.width(), 1.2) {
                return past(car.side, self.side) * away(Self::speed());
            }
            for other in piece.cars.iter().map(|c| &self.cars[*c]) {
                if car.speed > other.speed && overlap(car.side, car.width(), other.side, other.width(), 1.2) {
                    return past(car.side, other.side) * away(other.speed);
                }
            }
        }
        if car.side < -0.9 { 0.1 } else if car.side > 0.9 { -0.1 } else { 0.0 }
    }

    /// The lane that is free the longest, if possible close by.
    fn best_lane(&self, own: usize) -> f64 {
        let score = |lane: f64| {
            let free = self.from(own).take(30).position(|(_, piece)| piece.cars.iter().map(|c| &self.cars[*c]).any(|c| overlap(lane, PLAYER, c.side, c.width(), 1.35)));
            free.map_or(999.0, |n| n as f64) - (lane - self.side).abs() * 0.6
        };
        let lanes = [-0.72, -0.36, 0.0, 0.36, 0.72].map(|lane| (lane, score(lane)));
        lanes.into_iter().reduce(|best, lane| if lane.1 > best.1 { lane } else { best }).map_or(0.0, |(lane, _)| lane)
    }

    fn step(&mut self) {
        let own = self.piece_at(self.at + Self::ahead());
        let length = self.length();
        for n in 0..self.cars.len() {
            let here = self.piece_at(self.cars[n].at);
            let aside = self.dodge(&self.cars[n], here, own);
            let car = &mut self.cars[n];
            car.side += aside;
            car.at = (car.at + STEP * car.speed) % length;
            let there = self.piece_at(self.cars[n].at);
            if there != here {
                self.pieces[here].cars.retain(|c| *c != n);
                self.pieces[there].cars.push(n);
            }
        }
        let way = self.best_lane(own) - self.side;
        self.steer = if way.abs() < 0.03 { 0 } else { way.signum() as i8 };
        if self.steer != 0 {
            let most = STEP * 2.1 * Self::speed() / FASTEST;
            self.side = (self.side + way.clamp(-most, most)).clamp(-0.85, 0.85);
        }
        let moved = STEP * Self::speed();
        self.at = (self.at + moved) % length;
        for (turned, part) in self.turned.iter_mut().zip([0.001, 0.002, 0.003]) {
            *turned = (*turned + part * self.pieces[own].curve * moved / LENGTH).rem_euclid(1.0);
        }
        self.time += STEP;
    }

    /// To so many seconds after the start.
    pub fn advance(&mut self, time: f64) {
        while self.time + STEP <= time {
            self.step();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_the_same_each_time() {
        let (mut one, mut other) = (Drive::new(), Drive::new());
        assert!(one.pieces.len() > 3000 && one.cars.len() == CARS);
        assert!(one.pieces.last().unwrap().to.abs() < LENGTH, "the course closes");
        one.advance(2.0);
        for n in 0..=20 {
            other.advance(f64::from(n) / 10.0);
        }
        assert_eq!((one.at, one.side, one.turned), (other.at, other.side, other.turned));
        assert!(one.at > 10.0 * LENGTH);
    }

    #[test]
    fn nobody_leaves_the_road() {
        let mut drive = Drive::new();
        for _ in 0..30 * 120 {
            drive.step();
            assert!(drive.side.abs() <= 0.85);
        }
        assert_eq!(drive.pieces.iter().map(|p| p.cars.len()).sum::<usize>(), CARS);
        assert!(drive.cars.iter().all(|c| c.side.abs() < 1.5));
    }
}
