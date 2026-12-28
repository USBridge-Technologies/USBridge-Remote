//! Strokes of a pen, written as the `d` of an SVG path: assistants know it,
//! and a curve takes few words.

type Point = (f64, f64);

/// One is held down from the first to the last.
pub type Stroke = Vec<Point>;

/// Between two places of the pen, in points.
const APART: f64 = 2.5;
/// Of all strokes: more would take minutes.
const MOST: usize = 20_000;

/// Splits into letters and numbers: `M10-5.5.5` is M, 10, -5.5 and .5.
struct Reader<'a> {
    rest: &'a str,
}

impl Reader<'_> {
    fn skip(&mut self) {
        self.rest = self.rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
    }

    fn letter(&mut self) -> Option<char> {
        self.skip();
        let c = self.rest.chars().next().filter(char::is_ascii_alphabetic)?;
        self.rest = &self.rest[1..];
        Some(c)
    }

    fn has_number(&mut self) -> bool {
        self.skip();
        self.rest.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.'))
    }

    fn number(&mut self) -> Result<f64, String> {
        self.skip();
        let (mut end, mut dot, mut exponent) = (0, false, false);
        let bytes = self.rest.as_bytes();
        while let Some(c) = bytes.get(end) {
            match c {
                b'0'..=b'9' => {}
                b'-' | b'+' if end == 0 || matches!(bytes[end - 1], b'e' | b'E') => {}
                b'.' if !dot && !exponent => dot = true,
                b'e' | b'E' if !exponent && end > 0 => exponent = true,
                _ => break,
            }
            end += 1;
        }
        let number = self.rest[..end].parse::<f64>().ok().filter(|n| n.is_finite());
        let number = number.ok_or_else(|| format!("a number is missing in the path before {:?}", self.rest.chars().take(12).collect::<String>()))?;
        self.rest = &self.rest[end..];
        Ok(number)
    }

    /// The flags of an arc may stand without anything between them.
    fn flag(&mut self) -> Result<bool, String> {
        self.skip();
        let flag = match self.rest.as_bytes().first() {
            Some(b'0') => false,
            Some(b'1') => true,
            _ => return Err("the flags of an arc are 0 or 1".into()),
        };
        self.rest = &self.rest[1..];
        Ok(flag)
    }
}

fn distance(a: Point, b: Point) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Adds the way `at` describes from 0 to 1, about `length` long.
fn follow(stroke: &mut Stroke, length: f64, at: impl Fn(f64) -> Point) -> Result<(), String> {
    let parts = (length / APART).ceil().max(1.0);
    if parts + stroke.len() as f64 > MOST as f64 {
        return Err("the path is too long".into());
    }
    stroke.extend((1..=parts as usize).map(|i| at(i as f64 / parts)));
    Ok(())
}

fn curve(stroke: &mut Stroke, a: Point, b: Point, c: Point, d: Point) -> Result<(), String> {
    follow(stroke, distance(a, b) + distance(b, c) + distance(c, d), |t| {
        let u = 1.0 - t;
        let mix = |a: f64, b: f64, c: f64, d: f64| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
        (mix(a.0, b.0, c.0, d.0), mix(a.1, b.1, c.1, d.1))
    })
}

/// After the notes on arcs of the SVG standard, F.6.5.
fn arc(stroke: &mut Stroke, from: Point, to: Point, (rx, ry): Point, turned: f64, large: bool, sweep: bool) -> Result<(), String> {
    use std::f64::consts::TAU;
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx < 1e-9 || ry < 1e-9 || distance(from, to) < 1e-9 {
        return follow(stroke, distance(from, to), |t| (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t));
    }
    let (sin, cos) = turned.to_radians().sin_cos();
    let half = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let (x, y) = (cos * half.0 + sin * half.1, -sin * half.0 + cos * half.1);
    let short = (x / rx).powi(2) + (y / ry).powi(2);
    if short > 1.0 {
        rx *= short.sqrt();
        ry *= short.sqrt();
    }
    let below = (rx * y).powi(2) + (ry * x).powi(2);
    let mut root = (((rx * ry).powi(2) - below) / below).max(0.0).sqrt();
    if large == sweep {
        root = -root;
    }
    let (cx, cy) = (root * rx * y / ry, -root * ry * x / rx);
    let middle = (cos * cx - sin * cy + (from.0 + to.0) / 2.0, sin * cx + cos * cy + (from.1 + to.1) / 2.0);
    let start = ((y - cy) / ry).atan2((x - cx) / rx);
    let mut turn = ((-y - cy) / ry).atan2((-x - cx) / rx) - start;
    if sweep && turn < 0.0 {
        turn += TAU;
    } else if !sweep && turn > 0.0 {
        turn -= TAU;
    }
    follow(stroke, turn.abs() * rx.max(ry), |t| {
        let (s, c) = (start + turn * t).sin_cos();
        (middle.0 + cos * rx * c - sin * ry * s, middle.1 + sin * rx * c + cos * ry * s)
    })
}

/// A straight way, as the pen goes it.
pub fn line(from: Point, to: Point) -> Stroke {
    let mut stroke = vec![from];
    // As long as a screen at most.
    let _ = follow(&mut stroke, distance(from, to), |t| (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t));
    stroke
}

/// How long to stay at each place, in milliseconds. A program looks at the
/// mouse once a frame, so the pen is slow where it turns, and rests in corners.
pub fn pace(stroke: &[Point]) -> Vec<f64> {
    const STEP: f64 = 4.0;
    const DEGREE: f64 = 1.6;
    const CORNER: f64 = 40.0;
    let turn = |a: Point, b: Point, c: Point| {
        let (before, after) = ((b.1 - a.1).atan2(b.0 - a.0), (c.1 - b.1).atan2(c.0 - b.0));
        let turn = (after - before).to_degrees().abs();
        turn.min(360.0 - turn)
    };
    (0..stroke.len()).map(|i| match (i.checked_sub(1).and_then(|i| stroke.get(i)), stroke.get(i + 1)) {
        (Some(before), Some(after)) => STEP + (turn(*before, stroke[i], *after) * DEGREE).min(CORNER),
        _ => STEP,
    }).collect()
}

pub fn strokes(path: &str) -> Result<Vec<Stroke>, String> {
    let mut reader = Reader { rest: path };
    let mut strokes: Vec<Stroke> = Vec::new();
    let (mut at, mut start) = ((0.0, 0.0), (0.0, 0.0));
    // The last control point, for S and T.
    let (mut cubic, mut square) = (None, None);
    let mut command = None;
    loop {
        let letter = reader.letter();
        if letter.is_none() && !reader.has_number() {
            break;
        }
        let kind = letter.or(command).ok_or("a path begins with M")?;
        let from = at;
        let origin = if kind.is_ascii_lowercase() { at } else { (0.0, 0.0) };
        let place = |reader: &mut Reader| -> Result<Point, String> { Ok((origin.0 + reader.number()?, origin.1 + reader.number()?)) };
        let upper = kind.to_ascii_uppercase();
        // Numbers that go on after M are lines.
        command = Some(match kind { 'M' => 'L', 'm' => 'l', other => other });
        if upper == 'M' {
            at = place(&mut reader)?;
            start = at;
            strokes.push(vec![at]);
            (cubic, square) = (None, None);
            continue;
        }
        if strokes.last().is_none() {
            return Err("a path begins with M".into());
        }
        // After Z the pen is up again, at the start.
        if strokes.last().is_some_and(Vec::is_empty) {
            strokes.pop();
            strokes.push(vec![at]);
        }
        let used: usize = strokes.iter().map(Vec::len).sum();
        if used > MOST {
            return Err("the path is too long".into());
        }
        let stroke = strokes.last_mut().expect("checked");
        let mirrored = |control: Option<Point>| control.map_or(from, |c: Point| (2.0 * from.0 - c.0, 2.0 * from.1 - c.1));
        let (mut new_cubic, mut new_square) = (None, None);
        let straight = |stroke: &mut Stroke, to: Point| follow(stroke, distance(from, to), |t| (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t));
        match upper {
            'L' => { at = place(&mut reader)?; straight(stroke, at)?; }
            'H' => { at = (origin.0 + reader.number()?, at.1); straight(stroke, at)?; }
            'V' => { at = (at.0, origin.1 + reader.number()?); straight(stroke, at)?; }
            'C' | 'S' => {
                let first = if upper == 'C' { place(&mut reader)? } else { mirrored(cubic) };
                let second = place(&mut reader)?;
                at = place(&mut reader)?;
                curve(stroke, from, first, second, at)?;
                new_cubic = Some(second);
            }
            'Q' | 'T' => {
                let control = if upper == 'Q' { place(&mut reader)? } else { mirrored(square) };
                at = place(&mut reader)?;
                let near = |end: Point| (end.0 + (control.0 - end.0) * 2.0 / 3.0, end.1 + (control.1 - end.1) * 2.0 / 3.0);
                curve(stroke, from, near(from), near(at), at)?;
                new_square = Some(control);
            }
            'A' => {
                let radii = (reader.number()?, reader.number()?);
                let turned = reader.number()?;
                let (large, sweep) = (reader.flag()?, reader.flag()?);
                at = place(&mut reader)?;
                arc(stroke, from, at, radii, turned, large, sweep)?;
            }
            'Z' => {
                at = start;
                straight(stroke, at)?;
                strokes.push(Vec::new());
                command = None;
            }
            _ => return Err(format!("{kind} is no command of a path")),
        }
        (cubic, square) = (new_cubic, new_square);
    }
    if !reader.rest.is_empty() {
        return Err(format!("the path cannot be read from {:?}", reader.rest.chars().take(12).collect::<String>()));
    }
    strokes.retain(|stroke| !stroke.is_empty());
    if strokes.is_empty() { Err("the path is empty".into()) } else { Ok(strokes) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Point, b: Point) -> bool {
        distance(a, b) < 1e-6
    }

    #[test]
    fn lines_and_strokes() {
        let two = strokes("M10,10 20 10h5v-5z m100 0l0-10").unwrap();
        assert_eq!(two.len(), 2);
        assert!(near(two[0][0], (10.0, 10.0)) && near(*two[0].last().unwrap(), (10.0, 10.0)), "closed");
        assert!(two[0].windows(2).all(|w| distance(w[0], w[1]) <= APART + 1e-6), "a steady pen");
        assert!(two[0].iter().any(|p| near(*p, (25.0, 5.0))) && near(two[1][0], (110.0, 10.0)) && near(two[1][two[1].len() - 1], (110.0, 0.0)));
        assert_eq!(strokes("M1.5.5").unwrap(), [[(1.5, 0.5)]], "a dot");
        assert_eq!(strokes("M0 0L10 0ZL0 10").unwrap().len(), 2, "on from where it closed");
    }

    #[test]
    fn curves_go_where_they_should() {
        // Two halves of a circle of 50 around 100, 100.
        let circle = strokes("M50 100a50 50 0 1 0 100 0a50 50 0 1 0-100 0").unwrap().remove(0);
        assert!(circle.iter().all(|p| (distance(*p, (100.0, 100.0)) - 50.0).abs() < 1e-6) && circle.len() > 100);
        assert!(circle.iter().any(|p| p.1 > 149.0) && circle.iter().any(|p| p.1 < 51.0));
        let quarter = strokes("M0 0A10 10 0 0110 10").unwrap().remove(0);
        assert!(near(quarter[quarter.len() - 1], (10.0, 10.0)) && quarter.iter().all(|p| (distance(*p, (0.0, 10.0)) - 10.0).abs() < 1e-6));
        let wave = strokes("M0 0C0 40 100 40 100 0S200-40 200 0Q250 50 300 0T400 0").unwrap().remove(0);
        assert!(wave.iter().any(|p| near(*p, (100.0, 0.0))) && near(wave[wave.len() - 1], (400.0, 0.0)));
        assert!(wave.iter().any(|p| p.0 > 140.0 && p.0 < 160.0 && p.1 < -25.0), "S goes on the other way");
    }

    #[test]
    fn the_pen_rests_in_corners() {
        let square = strokes("M0 0H50V50").unwrap().remove(0);
        let pace = pace(&square);
        assert_eq!((pace[5], pace[20], pace[30]), (4.0, 44.0, 4.0));
        assert_eq!(square[20], (50.0, 0.0));
    }

    #[test]
    fn nonsense_is_refused() {
        for wrong in ["", "L1 1", "M1", "M0 0L5", "M0 0X3 3", "M0 0 ?", "M0 0L1e9 0", "10 10", "M0 0A5 5 0 2 0 1 1", "M0 0Z5"] {
            assert!(strokes(wrong).is_err(), "{wrong:?}");
        }
    }
}
