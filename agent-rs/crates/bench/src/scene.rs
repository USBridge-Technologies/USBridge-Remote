//! What one sees on the drive. It moves everywhere and turns into another
//! landscape every ten seconds, which is what gives a video codec work.

use std::f64::consts::TAU;

use crate::{paint::{Color, Cut, Paint, Sheet, rgb, text_width}, road::{Car, Drive, EYE, LANES, LENGTH, ROAD, SCALE, SIGHT, Thing, chance}};

const FOG: f64 = 5.0;
const EVERY: f64 = 10.0;
const FADES: f64 = 1.6;
const SKY: [Cut; 3] = [Cut(20.0, 20.0, 1280.0, 640.0), Cut(20.0, 700.0, 1280.0, 640.0), Cut(20.0, 1382.0, 1280.0, 640.0)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Land {
    Night,
    Snow,
    Desert,
}

impl Land {
    const ALL: [Self; 3] = [Self::Night, Self::Snow, Self::Desert];
}

/// Where one is, where one comes from, and how much of the new one is there.
pub fn land(time: f64) -> (Land, Land, f64) {
    let n = (time / EVERY) as usize;
    let part = (time % EVERY / FADES).min(1.0);
    let now = if n == 0 { 1.0 } else { part * part * (3.0 - 2.0 * part) };
    (Land::ALL[n % 3], Land::ALL[(n + 2) % 3], now)
}

struct Colors {
    fog: Color,
    ground: Color,
    tint: Color,
    road: Color,
    edge: Color,
    lane: Color,
    grass: [Color; 2],
}

impl Colors {
    fn of(land: Land, pulse: f64) -> Self {
        match land {
            Land::Snow => Self {
                fog: rgb(225, 240, 255), ground: rgb(232, 244, 255), tint: rgb(232, 244, 255), road: rgb(44, 52, 66), edge: rgb(56, 182, 255), lane: rgb(255, 255, 255),
                grass: [rgb(246, 251, 255).towards(rgb(235, 245, 255), pulse), rgb(220, 236, 250).towards(rgb(205, 226, 245), pulse)],
            },
            Land::Desert => Self {
                fog: rgb(229, 132, 0), ground: rgb(113, 178, 143), tint: rgb(255, 255, 255), road: rgb(25, 25, 25), edge: rgb(206, 206, 206), lane: rgb(206, 206, 206),
                grass: [rgb(204, 165, 0).towards(rgb(193, 126, 0), pulse), rgb(157, 127, 0).towards(rgb(172, 66, 0), pulse)],
            },
            Land::Night => Self {
                fog: rgb(45, 8, 70), ground: rgb(22, 6, 40), tint: rgb(255, 255, 255), road: rgb(9, 9, 16), edge: rgb(0, 255, 255), lane: rgb(0, 255, 255),
                grass: [rgb(255, 0, 255).towards(rgb(110, 0, 221), pulse), rgb(93, 0, 93).towards(rgb(40, 0, 78), pulse)],
            },
        }
    }

    fn towards(&self, new: &Self, part: f64) -> Self {
        let mix = |a: Color, b: Color| a.towards(b, part);
        Self {
            fog: mix(self.fog, new.fog), ground: mix(self.ground, new.ground), tint: mix(self.tint, new.tint), road: mix(self.road, new.road), edge: mix(self.edge, new.edge), lane: mix(self.lane, new.lane),
            grass: [mix(self.grass[0], new.grass[0]), mix(self.grass[1], new.grass[1])],
        }
    }
}

/// A line across the road, as it is seen: its middle, half its width, and how
/// large things are there.
#[derive(Debug, Clone, Copy, Default)]
struct Across {
    x: f64,
    y: f64,
    half: f64,
    scale: f64,
}

impl Across {
    fn between(self, other: Self, part: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * part;
        Self { x: mix(self.x, other.x), y: mix(self.y, other.y), half: mix(self.half, other.half), scale: mix(self.scale, other.scale) }
    }
}

/// A piece of the road in sight.
struct Seen {
    piece: usize,
    near: Across,
    far: Across,
    /// A hill before it hides what is below.
    hidden_below: f64,
}

/// The part of the window the drive has.
pub struct Scene<'a> {
    pub paint: &'a mut Paint,
    pub width: f64,
    pub top: f64,
    pub bottom: f64,
}

impl Scene<'_> {
    fn height(&self) -> f64 {
        self.bottom - self.top
    }

    pub fn draw(&mut self, drive: &Drive, time: f64, plate: &str) {
        if self.height() <= 10.0 || self.width <= 10.0 {
            return;
        }
        let (now, before, part) = land(time);
        let pulse = 0.5 - 0.5 * (time * 1.2).cos();
        let colors = Colors::of(before, pulse).towards(&Colors::of(now, pulse), part);
        let own = drive.at + Drive::ahead();
        let piece = &drive.pieces[drive.piece_at(own)];
        let level = piece.from + (piece.to - piece.from) * (own % LENGTH / LENGTH);

        self.paint.rect((0.0, self.top), (self.width, self.bottom), colors.ground);
        if part < 1.0 {
            self.sky(before, drive, level, colors.tint);
        }
        self.sky(now, drive, level, colors.tint.alpha(part * 255.0));
        let seen = self.road(drive, level, &colors);
        let looks = if part < 0.5 { before } else { now };
        for seen in seen.iter().skip(1).rev() {
            self.beside(drive, seen, looks, colors.tint);
        }
        self.own_car(drive, piece.to > piece.from, time, plate, colors.tint);
        self.streaks(time);
        let share = |land| if now == land { part } else if before == land { 1.0 - part } else { 0.0 };
        self.rain(time, share(Land::Night));
        self.snow(time, share(Land::Snow));
    }

    fn sky(&mut self, land: Land, drive: &Drive, level: f64, tint: Color) {
        let sheet = match land {
            Land::Snow => return self.winter_sky(drive.turned[1], level, tint.3),
            Land::Desert => Sheet::Day,
            Land::Night => Sheet::Night,
        };
        for ((cut, turned), rise) in SKY.into_iter().zip(drive.turned).zip([0.0, 0.001, 0.002]) {
            let (y, height) = (self.top - rise * level * 0.25, self.height());
            // Around the horizon and back to where it began.
            let gone = (cut.2 * turned).floor();
            let first = self.width * (cut.2 - gone) / cut.2;
            self.paint.picture(sheet, Cut(cut.0 + gone, cut.1, cut.2 - gone, cut.3), (0.0, y), (first, height), tint);
            if gone > 0.0 {
                self.paint.picture(sheet, Cut(cut.0, cut.1, gone, cut.3), (first - 1.0, y), (self.width - first + 1.0, height), tint);
            }
        }
    }

    fn winter_sky(&mut self, turned: f64, level: f64, alpha: u8) {
        const PEAKS: [(f64, f64); 11] = [(0.0, 65.0), (0.09, 130.0), (0.18, 80.0), (0.29, 155.0), (0.4, 75.0), (0.52, 140.0), (0.63, 90.0), (0.75, 160.0), (0.86, 85.0), (0.95, 125.0), (1.0, 65.0)];
        let color = |r, g, b| Color(r, g, b, alpha);
        let (width, tall) = (self.width, self.height() / 540.0);
        let horizon = (self.top + self.height() * 0.52 - level * 0.015).clamp(self.top + self.height() * 0.4, self.top + self.height() * 0.55).round();
        self.paint.fade((0.0, self.top), (width, horizon), color(185, 218, 245), color(242, 248, 255));
        self.paint.rect((0.0, horizon), (width, self.bottom), color(236, 245, 255));
        for start in [-width, 0.0, width] {
            for pair in PEAKS.windows(2) {
                let [one, other] = [pair[0], pair[1]].map(|(x, height)| ((x - turned) * width + start, horizon - height * tall));
                if other.0 < 0.0 || one.0 > width {
                    continue;
                }
                self.paint.triangle([one, other, (other.0, horizon)], color(165, 198, 228));
                self.paint.triangle([one, (other.0, horizon), (one.0, horizon)], color(190, 218, 242));
            }
        }
    }

    /// From the front to the back, so that hills hide what is behind them.
    fn road(&mut self, drive: &Drive, level: f64, colors: &Colors) -> Vec<Seen> {
        let depth = Drive::depth();
        let (width, height, top) = (self.width, self.height(), self.top);
        let project = |side: f64, up: f64, along: f64| {
            let scale = depth / along.max(1.0);
            Across { x: (width / 2.0 + scale * side * width / 2.0).round(), y: (height / 2.0 - scale * up * height / 2.0).round() + top, half: (scale * ROAD * width / 2.0).round(), scale }
        };
        let first = drive.piece_at(drive.at);
        let gone = drive.at % LENGTH;
        let (mut x, mut dx) = (0.0, -drive.pieces[first].curve * gone / LENGTH);
        let mut hidden_below = self.bottom;
        let mut untouched = true;
        let mut all = Vec::with_capacity(SIGHT);
        for n in 0..SIGHT {
            let index = (first + n) % drive.pieces.len();
            let piece = &drive.pieces[index];
            let along = n as f64 * LENGTH - gone;
            let side = -drive.side * ROAD;
            let near = project(side + x, piece.from - level - EYE, along);
            let far = project(side + x + dx, piece.to - level - EYE, along + LENGTH);
            all.push(Seen { piece: index, near, far, hidden_below });
            x += dx;
            dx += piece.curve;
            if along <= depth || far.y >= near.y || far.y >= hidden_below {
                continue;
            }
            // The nearest one reaches down to the edge, whatever the slope.
            let near = if untouched || near.y > self.bottom { Across { y: self.bottom, ..far.between(near, (self.bottom - far.y) / (near.y - far.y)) } } else { near };
            untouched = false;
            self.piece(index, near, far, colors);
            let clear = (-(n as f64 / SIGHT as f64 * FOG).powi(2)).exp();
            if clear < 0.99 {
                self.paint.rect((0.0, far.y), (width, near.y), colors.fog.alpha(((1.0 - clear) * 235.0).round()));
            }
            hidden_below = far.y;
        }
        all
    }

    fn piece(&mut self, index: usize, near: Across, far: Across, colors: &Colors) {
        let start = index < 3;
        let dark = !start && index / 3 % 2 == 1;
        let grass = colors.grass[usize::from(dark)];
        // Between two places, told in halves of the road's width.
        let mut strip = |from: f64, to: f64, color| {
            let at = |line: Across, side: f64| (line.x + line.half * side, line.y);
            self.paint.quad([at(near, from), at(near, to), at(far, to), at(far, from)], color);
        };
        strip(-1.0 - 1.0 / 8.0, -1.0, colors.edge);
        strip(1.0, 1.0 + 1.0 / 8.0, colors.edge);
        strip(-1.0, 1.0, if start { grass } else { colors.road });
        if !dark {
            for lane in 1..LANES {
                let middle = -1.0 + 2.0 * lane as f64 / LANES as f64;
                strip(middle - 1.0 / 64.0, middle + 1.0 / 64.0, colors.lane);
            }
        }
        // Beside the road rather than below it: nothing is drawn twice.
        let (left, right) = (1.0 + 1.0 / 8.0, self.width);
        let end = |line: Across, side: f64| line.x + side * line.half * left;
        self.paint.quad([(0.0, near.y), (end(near, -1.0), near.y), (end(far, -1.0), far.y), (0.0, far.y)], grass);
        self.paint.quad([(end(near, 1.0), near.y), (right, near.y), (right, far.y), (end(far, 1.0), far.y)], grass);
    }

    fn beside(&mut self, drive: &Drive, seen: &Seen, land: Land, tint: Color) {
        let Seen { piece: index, near, far, hidden_below } = *seen;
        let piece = &drive.pieces[index];
        for &(thing, side) in &piece.things {
            let at = (near.x + near.scale * side * ROAD * self.width / 2.0, near.y);
            let left = if side < 0.0 { -1.0 } else { 0.0 };
            let place = Place { at, left, scale: near.scale, hidden_below };
            let thing = match (land, thing) {
                (Land::Snow, Thing::Boulder(_) | Thing::Billboard(_)) => thing,
                (Land::Snow, _) => {
                    if (index + (side.abs() * 10.0) as usize).is_multiple_of(17) { self.snowman(place) } else { self.pine(place) }
                    continue;
                }
                (Land::Desert, Thing::Streetlight) => Thing::DeadTree(0),
                (Land::Desert, Thing::Palm) if index.is_multiple_of(8) => Thing::Cactus,
                (Land::Desert, Thing::Tree(0)) => Thing::DeadTree(1),
                _ => thing,
            };
            self.stand(Sheet::Objects, thing.cut(), place, tint);
        }
        for car in piece.cars.iter().map(|c| &drive.cars[*c]) {
            let Car { cut, side, .. } = *car;
            let line = near.between(far, car.progress());
            let at = (line.x + line.scale * side * ROAD * self.width / 2.0, line.y);
            self.stand(Sheet::Traffic, cut, Place { at, left: -0.5, scale: line.scale, hidden_below }, tint);
        }
    }

    fn size(&self, width: f64, height: f64, scale: f64) -> (f64, f64) {
        let all = scale * self.width / 2.0 * SCALE * ROAD;
        (width * all, height * all)
    }

    /// Stands on the ground, as far as no hill hides it.
    fn stand(&mut self, sheet: Sheet, cut: Cut, place: Place, tint: Color) {
        let (width, height) = self.size(cut.2, cut.3, place.scale);
        let (x, y) = (place.at.0 + width * place.left, place.at.1 - height);
        if x > self.width || x + width < 0.0 {
            return;
        }
        let shown = height.min(place.hidden_below - y);
        if shown > 0.0 && height > 0.0 {
            self.paint.picture(sheet, Cut(cut.0, cut.1, cut.2, cut.3 * shown / height), (x, y), (width, shown), tint);
        }
    }

    fn own_car(&mut self, drive: &Drive, uphill: bool, time: f64, plate: &str, tint: Color) {
        let column = usize::from((drive.steer + 1).unsigned_abs());
        let cut = Cut([52.0, 560.0, 1060.0][column], if uphill { 380.0 } else { 80.0 }, 470.0, 270.0);
        let bounce = 1.5 * (time * 42.0).sin() * self.height() / 540.0;
        let scale = Drive::depth() / Drive::ahead();
        let at = (self.width / 2.0, self.bottom - self.height() * 0.03 + bounce);
        self.stand(Sheet::Player, cut, Place { at, left: -0.5, scale, hidden_below: self.bottom }, tint);
        if plate.is_empty() {
            return;
        }
        // Where the plate is on each of the pictures.
        let (left, right, up, down) = match (drive.steer, uphill) {
            (-1, true) => (0.423, 0.611, 0.696, 0.763),
            (-1, false) => (0.419, 0.609, 0.711, 0.774),
            (1, true) => (0.419, 0.606, 0.7, 0.767),
            (1, false) => (0.421, 0.609, 0.722, 0.785),
            (_, true) => (0.413, 0.6, 0.689, 0.752),
            (_, false) => (0.411, 0.598, 0.707, 0.77),
        };
        let (width, height) = self.size(cut.2, cut.3, scale);
        let on = |right: f64, down: f64| (at.0 + width * (right - 0.5), at.1 - height * (1.0 - down));
        let (from, to) = (on(left - 0.015, up - 0.004), on(right + 0.015, down + 0.004));
        let (back, border, letters) = plate_colors(plate);
        self.paint.rect(from, to, border);
        self.paint.rect((from.0 + 2.0, from.1 + 2.0), (to.0 - 2.0, to.1 - 2.0), back);
        let size = ((to.0 - from.0) * 0.9 / (plate.len() * 7) as f64).min((to.1 - from.1) * 0.72 / 7.0).floor().max(1.0) as i64;
        let bold = if size >= 3 { 2 } else { 1 };
        let middle = |a: f64, b: f64| ((a + b) / 2.0).round() as i64;
        self.paint.text(plate, (middle(from.0, to.0) - text_width(plate, size, bold) / 2, middle(from.1, to.1) - 7 * size / 2), size, bold, letters);
    }

    /// Speed, along the edges of the picture.
    fn streaks(&mut self, time: f64) {
        for n in 0..20_u32 {
            let part = (time * 3.0 + chance(n * 17 + 3)) % 1.0;
            let angle = f64::from(n) / 20.0 * TAU + 0.15;
            let start = 0.38 + part * 0.34;
            let [from, to] = [start, start + 0.1].map(|r| (self.width * (0.5 + angle.cos() * 0.55 * r), self.top + self.height() * (0.48 + angle.sin() * 0.55 * r)));
            if [from.1, to.1].iter().all(|y| (self.top..=self.bottom).contains(y)) {
                self.paint.line(from, to, rgb(0, 240, 255).alpha(70.0 * (1.0 - part)));
            }
        }
    }

    fn rain(&mut self, time: f64, share: f64) {
        if share <= 0.02 {
            return;
        }
        let (width, height) = (self.width, self.height());
        let (sx, sy) = (width / 1920.0, height / 1080.0);
        for n in 1..=150_u32 {
            let [a, b, c] = [n * 11, n * 23 + 7, n * 41 + 19].map(chance);
            let x = (a * width + time * (32.0 + c * 28.0) * sx) % width;
            let y = self.top + (b * height + time * (1100.0 + c * 750.0) * sy) % height;
            let end = (y + (22.0 + c * 24.0) * sy).min(self.bottom);
            self.paint.line((x, y), (x - 2.0 * sx, end), rgb(175, 237, 255).alpha((85.0 + c * 85.0) * share));
        }
    }

    fn snow(&mut self, time: f64, share: f64) {
        if share <= 0.02 {
            return;
        }
        let (width, height) = (self.width, self.height());
        let (sx, sy) = (width / 1920.0, height / 1080.0);
        for n in 500..660_u32 {
            let [a, b, c, d] = [n * 13, n * 29 + 5, n * 47 + 11, n * 61 + 23].map(chance);
            // The nearer ones are larger, and faster.
            let layer = f64::from((n - 500) % 3);
            let often = 0.7 + d * 1.2;
            let sway = (18.0 + layer * 14.0 + c * 18.0) * sx * (0.65 * (time * often + a * TAU).sin() + 0.35 * (time * often * 1.73 + d * TAU).sin());
            let x = (a * width + sway).rem_euclid(width).trunc();
            let y = (self.top + (b * height + time * (34.0 + layer * 22.0 + c * 22.0) * sy) % height).trunc();
            let size = ((2.0 + layer * 1.3) * sy).round().max(2.0);
            if y + size <= self.bottom {
                self.paint.rect((x - size, y - size), (x + size, y + size), rgb(255, 255, 255).alpha((130.0 + layer * 35.0 + c * 30.0) * share));
            }
        }
    }

    fn pine(&mut self, place: Place) {
        let (width, height) = self.size(320.0, 520.0, place.scale);
        let (x, y) = (place.at.0 + width * (place.left + 0.5), place.at.1 - height);
        if width < 4.0 || height < 6.0 || y >= place.hidden_below || x + width < 0.0 || x - width > self.width {
            return;
        }
        let down = |y: f64| y.min(place.hidden_below);
        let trunk = y + height * 0.82;
        if trunk < place.hidden_below {
            self.paint.rect((x - width * 0.11, trunk), (x + width * 0.11, down(place.at.1)), rgb(72, 48, 34));
        }
        for (top, bottom, half) in [(0.34, 0.84, 0.48), (0.16, 0.6, 0.38), (0.0, 0.36, 0.26)] {
            let (top, bottom, half) = (y + height * top, y + height * bottom, width * half);
            if top < place.hidden_below {
                let mut tier = |bottom: f64, half: f64, color| self.paint.triangle([(x, top), (x - half, down(bottom)), (x + half, down(bottom))], color);
                tier(bottom, half, rgb(26, 74, 62));
                tier(top + (bottom - top) * 0.48, half * 0.5, rgb(242, 249, 255));
            }
        }
    }

    fn snowman(&mut self, place: Place) {
        let (width, height) = self.size(220.0, 310.0, place.scale);
        let x = place.at.0 + width * (place.left + 0.5);
        if width < 5.0 || height < 7.0 || place.at.1 - height >= place.hidden_below || x + width < 0.0 || x - width > self.width {
            return;
        }
        // Told in parts of its width from its middle, and of its height from
        // the ground.
        let mut part = |left: f64, right: f64, up: f64, down: f64, color| {
            let (from, to) = (place.at.1 - height * up, place.at.1 - height * down);
            if from < place.hidden_below {
                self.paint.rect((x + width * left, from), (x + width * right, to.min(place.hidden_below)), color);
            }
        };
        let flat = width / height;
        for (middle, r, color) in [(0.24, 0.36, rgb(238, 246, 255)), (0.54, 0.27, rgb(245, 250, 255)), (0.78, 0.2, rgb(252, 254, 255))] {
            part(-r, r, middle + r * 0.85 * flat, middle - r * 0.85 * flat, color);
            part(-r * 0.72, r * 0.72, middle + r * flat, middle - r * flat, color);
        }
        part(-0.22, 0.22, 0.67, 0.61, rgb(220, 40, 55));
        part(-0.24, 0.24, 0.95, 0.91, rgb(22, 24, 32));
        part(-0.14, 0.14, 1.04, 0.91, rgb(28, 30, 40));
        part(0.0, 0.14, 0.8, 0.76, rgb(255, 130, 20));
        for eye in [-0.09, 0.05] {
            part(eye, eye + 0.04, 0.84, 0.84 - 0.04 * flat, rgb(20, 22, 28));
        }
    }
}

/// Where something stands: its foot, how much of its width is to the left of
/// that, and how large things are there.
#[derive(Debug, Clone, Copy)]
struct Place {
    at: (f64, f64),
    left: f64,
    scale: f64,
    hidden_below: f64,
}

/// Behind the letters, around them, and theirs.
fn plate_colors(plate: &str) -> (Color, Color, Color) {
    match plate {
        "PUNKTFNK" => (rgb(24, 8, 40), rgb(255, 40, 175), rgb(255, 85, 205)),
        "SUNSHINE" => (rgb(36, 20, 4), rgb(255, 165, 10), rgb(255, 215, 45)),
        "VIBEPOLLO" => (rgb(6, 32, 24), rgb(30, 255, 155), rgb(70, 255, 185)),
        "RUBYLIGHT" => (rgb(36, 6, 16), rgb(220, 30, 75), rgb(255, 80, 120)),
        "APOLLO" => (rgb(34, 8, 20), rgb(255, 65, 65), rgb(255, 115, 95)),
        _ => (rgb(10, 20, 38), rgb(0, 225, 255), rgb(0, 245, 255)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_land_changes() {
        assert_eq!([1.0, 14.0, 25.0, 34.0].map(|t| land(t).0), [Land::Night, Land::Snow, Land::Desert, Land::Night]);
        assert_eq!((land(1.0).2, land(10.0).2, land(12.0).2), (1.0, 0.0, 1.0));
        assert_eq!(land(10.1).1, Land::Night);
    }

    #[test]
    fn every_land_can_be_seen() {
        for time in [0.2, 10.5, 15.0, 21.0, 25.0] {
            let mut drive = Drive::new();
            drive.advance(time);
            let mut paint = Paint::default();
            Scene { paint: &mut paint, width: 1920.0, top: 42.0, bottom: 964.0 }.draw(&drive, time, "SUNSHINE");
            assert!(paint.vertices.len() > 3000, "{time}");
            assert!(paint.vertices.iter().all(|v| v.at.iter().chain(&v.from).all(|n| n.is_finite())));
            assert!(paint.batches.iter().any(|b| b.sheet == Sheet::Player));
        }
    }
}
