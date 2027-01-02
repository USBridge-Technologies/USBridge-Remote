use crate::{Area, Error, Finder, Glance, Icon, Picture, Text};

/// Looks at a video over and over, and only at what changed since the last
/// look: a screen stands still most of the time, and looking is hard work.
/// The marks of one kind: icons and text have a pace of their own.
#[derive(Debug, Default)]
pub struct Watch<T> {
    glance: Glance,
    found: Vec<T>,
}

impl Watch<Icon> {
    /// `None` where nothing changed.
    pub fn icons(&mut self, finder: &Finder, picture: &Picture) -> Result<Option<Vec<Icon>>, Error> {
        let glance = Glance::of(picture);
        if glance.changed_area(&self.glance).is_none() {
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
        let Some(changed) = glance.changed_area(&self.glance) else { return Ok(None) };
        let whole = Area { x1: 0.0, y1: 0.0, x2: picture.width as f64, y2: picture.height as f64 };
        let part = part(&changed, &self.found, &whole);
        // The models look at squares of their own, near icons.
        if !finder.reads_quickly() || part.size() > whole.size() * 0.7 {
            self.found = finder.text(picture, placed)?;
        } else {
            let mut new = finder.text(&picture.crop(&part), |_| ())?;
            for line in &mut new {
                let a = line.bbox;
                line.bbox = Area { x1: a.x1 + part.x1, y1: a.y1 + part.y1, x2: a.x2 + part.x1, y2: a.y2 + part.y1 };
            }
            self.found.retain(|line| !line.bbox.touches(&part));
            self.found.append(&mut new);
        }
        self.glance = glance;
        Ok(Some(self.found.clone()))
    }
}

/// What to read again: what changed, and all of every line it is part of. In
/// whole pixels.
fn part(changed: &Area, lines: &[Text], whole: &Area) -> Area {
    /// A reader needs to see that a letter ends.
    const MARGIN: f64 = 16.0;
    let mut part = changed.grown(MARGIN);
    loop {
        let cut = |line: &&Text| line.bbox.touches(&part) && part.around(&line.bbox.grown(MARGIN)) != part;
        let Some(line) = lines.iter().find(cut) else { break };
        part = part.around(&line.bbox.grown(MARGIN));
    }
    Area { x1: part.x1.max(0.0).floor(), y1: part.y1.max(0.0).floor(), x2: part.x2.min(whole.x2).ceil(), y2: part.y2.min(whole.y2).ceil() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_line_is_cut() {
        let line = |x1: f64, y1: f64, x2: f64| Text { bbox: Area { x1, y1, x2, y2: y1 + 20.0 }, ..Text::default() };
        // The second touches only the first, which the change touches.
        let lines = [line(100.0, 100.0, 400.0), line(390.0, 130.0, 600.0), line(100.0, 500.0, 300.0)];
        let whole = Area { x1: 0.0, y1: 0.0, x2: 1000.0, y2: 800.0 };
        let part = part(&Area { x1: 200.0, y1: 104.0, x2: 208.0, y2: 112.0 }, &lines, &whole);
        assert_eq!(part, Area { x1: 84.0, y1: 84.0, x2: 616.0, y2: 166.0 });
        assert_eq!(super::part(&whole, &lines, &whole), whole);
    }
}
