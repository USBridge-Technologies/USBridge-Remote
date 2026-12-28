use crate::{Area, Screen};

/// Something on a screen, by what it says.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Element {
    /// Empty for a picture that says nothing.
    pub label: String,
    pub area: Area,
}

impl Screen {
    /// Everything once: a button is the words in it, and an icon has the name
    /// below it. From top to bottom.
    pub fn elements(&self) -> Vec<Element> {
        const SURE: f64 = 0.3;
        let mut named = vec![false; self.text.len()];
        let mut all = Vec::new();
        for icon in &self.icons {
            let inside: Vec<_> = (0..self.text.len()).filter(|t| self.text[*t].bbox.part_in(&icon.bbox) > 0.7).collect();
            match inside[..] {
                // Its words say it better, and where: a box may be a row too
                // high.
                [_, ..] => {}
                [] => match self.caption(&icon.bbox).filter(|t| !named[*t]) {
                    Some(below) => {
                        named[below] = true;
                        all.push(Element { label: self.text[below].text.clone(), area: icon.bbox });
                    }
                    None => all.push(Element { label: String::new(), area: icon.bbox }),
                },
            }
        }
        let rest = self.text.iter().zip(named).filter(|(text, named)| !named && text.confidence >= SURE && !text.text.trim().is_empty());
        all.extend(rest.map(|(text, _)| Element { label: text.text.trim().to_owned(), area: text.bbox }));
        all.sort_by(|a, b| a.area.middle().1.total_cmp(&b.area.middle().1));
        all
    }

    /// The name right below an icon, as on a desktop.
    fn caption(&self, icon: &Area) -> Option<usize> {
        // In heights of the line.
        const GAP: f64 = 1.5;
        let is_square = icon.width() < icon.height() * 1.6 && icon.height() < icon.width() * 1.6;
        let near = |t: &usize| {
            let line = &self.text[*t].bbox;
            let gap = line.y1 - icon.y2;
            gap > -line.height() * 0.5 && gap < line.height() * GAP && icon.aside(line) < icon.width() * 0.2 && line.height() < icon.height() && line.width() < icon.width() * 3.0
        };
        if is_square { (0..self.text.len()).find(near) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Icon, Text};

    #[test]
    fn everything_is_there_once() {
        let area = |x1: f64, y1: f64, x2: f64, y2: f64| Area { x1, y1, x2, y2 };
        let icon = |bbox| Icon { bbox, confidence: 0.9, ..Icon::default() };
        let text = |text: &str, bbox| Text { text: text.into(), bbox, confidence: 0.9, ..Text::default() };
        let screen = Screen {
            icons: vec![icon(area(0.0, 300.0, 100.0, 330.0)), icon(area(500.0, 0.0, 560.0, 60.0)), icon(area(0.0, 500.0, 400.0, 700.0)), icon(area(900.0, 0.0, 930.0, 30.0))],
            text: vec![text("Save", area(30.0, 305.0, 70.0, 325.0)), text("Bin", area(515.0, 64.0, 545.0, 80.0)), text("One", area(10.0, 510.0, 60.0, 530.0)), text("Two", area(10.0, 600.0, 60.0, 620.0))],
            ..Screen::default()
        };
        let found = screen.elements();
        assert_eq!(found.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(), ["", "Bin", "Save", "One", "Two"]);
        assert_eq!((found[1].area, found[2].area), (screen.icons[1].bbox, screen.text[0].bbox));
    }
}
