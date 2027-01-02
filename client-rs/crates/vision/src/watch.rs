use crate::{Area, Error, Finder, Glance, Icon, Picture, Text};

/// Looks at a screen over and over, and only at what changed since the last
/// look: it stands still most of the time, and looking is hard work. For one
/// kind: icons and text have a pace of their own.
#[derive(Debug, Default)]
pub struct Watch<T> {
    glance: Glance,
    found: Vec<T>,
}

impl<T> Watch<T> {
    /// What the last look found.
    pub(crate) fn found(&self) -> &[T] {
        &self.found
    }
}

impl Watch<Icon> {
    /// `None` where nothing changed.
    pub fn icons(&mut self, finder: &Finder, picture: &Picture) -> Result<Option<Vec<Icon>>, Error> {
        let glance = Glance::of(picture);
        if glance.changed_areas(&self.glance).is_empty() {
            return Ok(None);
        }
        self.found = finder.icons(picture)?;
        self.glance = glance;
        Ok(Some(self.found.clone()))
    }
}

impl Watch<Text> {
    /// `None` where nothing changed. `placed` as for `Finder::text`.
    pub fn text(&mut self, finder: &Finder, picture: &Picture, placed: impl FnMut(Vec<Text>)) -> Result<Option<Vec<Text>>, Error> {
        let glance = Glance::of(picture);
        let changed = glance.changed_areas(&self.glance);
        if changed.is_empty() {
            return Ok(None);
        }
        let whole = Area { x1: 0.0, y1: 0.0, x2: picture.width as f64, y2: picture.height as f64 };
        let parts = parts(changed, &self.found, &whole);
        /// Each costs a little more than its size.
        const MOST: usize = 6;
        /// A reader needs to see that a letter ends.
        const AROUND: f64 = 16.0;
        if !finder.reads_quickly() || parts.len() > MOST || parts.iter().map(Area::size).sum::<f64>() > whole.size() * 0.7 {
            self.found = finder.text(picture, placed)?;
        } else {
            let mut new = Vec::new();
            for part in &parts {
                let seen = within(&part.grown(AROUND), &whole);
                let mut lines = finder.text(&picture.crop(&seen), |_| ())?;
                lines.iter_mut().for_each(|line| line.bbox = line.bbox.moved(seen.x1, seen.y1));
                // What is only around it may be cut.
                lines.retain(|line| is_in(line, part));
                new.append(&mut lines);
            }
            self.found.retain(|line| !parts.iter().any(|part| is_in(line, part)));
            self.found.append(&mut new);
        }
        self.glance = glance;
        Ok(Some(self.found.clone()))
    }
}

/// What to read again for all the places that changed, none twice.
fn parts(changed: Vec<Area>, lines: &[Text], whole: &Area) -> Vec<Area> {
    let mut parts: Vec<Area> = Vec::new();
    for area in changed {
        let mut new = part(&area, lines, whole);
        // One that grew over others may then reach more.
        while let Some(at) = parts.iter().position(|p| p.touches(&new)) {
            new = part(&parts.swap_remove(at).around(&new), lines, whole);
        }
        parts.push(new);
    }
    parts
}

/// What to read again: what changed, and all of every line it is part of.
fn part(changed: &Area, lines: &[Text], whole: &Area) -> Area {
    /// From one word to the next of a line.
    const BESIDE: f64 = 16.0;
    let mut part = Area { x1: changed.x1 - BESIDE, x2: changed.x2 + BESIDE, ..*changed };
    loop {
        let cut = |line: &&Text| is_in(line, &part) && part.around(&line.bbox) != part;
        let Some(line) = lines.iter().find(cut) else { break };
        part = part.around(&line.bbox);
    }
    within(&part, whole)
}

/// The areas of lines close to each other overlap a little, and still the
/// next one is not part of what changed.
fn is_in(line: &Text, part: &Area) -> bool {
    let edge = line.bbox.height() / 4.0;
    Area { y1: line.bbox.y1 + edge, y2: line.bbox.y2 - edge, ..line.bbox }.touches(part)
}

/// In whole pixels.
fn within(area: &Area, whole: &Area) -> Area {
    Area { x1: area.x1.max(0.0).floor(), y1: area.y1.max(0.0).floor(), x2: area.x2.min(whole.x2).ceil(), y2: area.y2.min(whole.y2).ceil() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_line_is_cut() {
        let line = |x1: f64, y1: f64, x2: f64| Text { bbox: Area { x1, y1, x2, y2: y1 + 20.0 }, ..Text::default() };
        // The second goes on where the first ends, which the change touches. The
        // third is right below.
        let lines = [line(100.0, 100.0, 400.0), line(390.0, 104.0, 600.0), line(100.0, 119.0, 300.0)];
        let whole = Area { x1: 0.0, y1: 0.0, x2: 1000.0, y2: 800.0 };
        let part = part(&Area { x1: 200.0, y1: 104.0, x2: 208.0, y2: 112.0 }, &lines, &whole);
        assert_eq!(part, Area { x1: 100.0, y1: 100.0, x2: 600.0, y2: 124.0 });
        assert_eq!(super::part(&whole, &lines, &whole), whole);
    }

    #[test]
    fn places_far_apart_are_read_apart() {
        let whole = Area { x1: 0.0, y1: 0.0, x2: 1000.0, y2: 800.0 };
        let cell = |x1: f64, y1: f64| Area { x1, y1, x2: x1 + 8.0, y2: y1 + 8.0 };
        let apart = parts(vec![cell(100.0, 100.0), cell(900.0, 700.0)], &[], &whole);
        assert_eq!(apart.len(), 2);
        // Both are in one line.
        let line = Text { bbox: Area { x1: 90.0, y1: 95.0, x2: 950.0, y2: 115.0 }, ..Text::default() };
        assert_eq!(parts(vec![cell(100.0, 100.0), cell(900.0, 100.0)], &[line], &whole).len(), 1);
    }
}
