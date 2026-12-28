//! What is on a screen in few words, and what became of it since.
//!
//! Places are in points: the picture is taken for one at most `WIDTH` wide, as
//! the pictures an assistant gets are.

use std::{cmp::Reverse, fmt::Write as _};

use usbridge_vision::{Area, Element, Glance, Picture};

pub const WIDTH: usize = 1280;
/// Letters of a label an assistant is shown.
const LONGEST: usize = 90;
/// Things it is shown at once.
const MOST: usize = 140;

/// Something on the screen, which keeps its number for as long as it is there.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: u32,
    pub label: String,
    pub area: Area,
}

#[derive(Debug, Clone, Default)]
pub struct View {
    pub glance: Glance,
    /// Pixels of the picture to a point.
    pub unit: f64,
    pub items: Vec<Item>,
}

pub fn unit(picture: &Picture) -> f64 {
    (picture.width as f64 / WIDTH as f64).max(1.0)
}

/// Letters and numbers only, and one for all that look alike: a reader takes
/// one alphabet for the other.
pub fn plain(text: &str) -> String {
    let mut plain = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'а' => 'a', 'в' => 'b', 'с' => 'c', 'е' | 'ё' => 'e', 'н' => 'h', 'к' => 'k', 'м' => 'm', 'о' => 'o', 'р' => 'p', 'т' => 't', 'х' => 'x', 'у' => 'y', 'і' => 'i',
            c => c,
        };
        if c.is_alphanumeric() {
            plain.push(c);
        } else if !plain.is_empty() && !plain.ends_with(' ') {
            plain.push(' ');
        }
    }
    plain.truncate(plain.trim_end().len());
    plain
}

/// 1 for the same, 0 for nothing in common.
fn likeness(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<_>, Vec<_>) = (a.chars().collect(), b.chars().collect());
    let longest = a.len().max(b.len());
    if longest == 0 {
        return 1.0;
    }
    let mut row: Vec<_> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (corner + usize::from(x != y)).min(above + 1).min(row[j] + 1);
            corner = above;
        }
    }
    1.0 - row[b.len()] as f64 / longest as f64
}

fn holds(area: &Area, (x, y): (f64, f64)) -> bool {
    (area.x1..=area.x2).contains(&x) && (area.y1..=area.y2).contains(&y)
}

fn one_place(a: &Area, b: &Area) -> bool {
    holds(a, b.middle()) && holds(b, a.middle())
}

impl View {
    /// What was `before` and looks the same is the same. `next` is the number
    /// for something new.
    pub fn new(picture: &Picture, found: Vec<Element>, before: &View, next: &mut u32) -> Self {
        let (unit, glance) = (unit(picture), Glance::of(picture));
        let (mut items, mut old): (Vec<Item>, Vec<Item>) = before.items.iter().cloned().partition(|item| before.unit == unit && before.glance.same_in(&glance, &item.area.scaled(unit)));
        let found: Vec<_> = found.into_iter().map(|e| (plain(&e.label), e.area.scaled(1.0 / unit), e.label)).collect();
        let kept = items.len();
        for (words, area, label) in &found {
            if items[..kept].iter().any(|item| one_place(&item.area, area)) {
                continue;
            }
            let alike = |item: &Item| plain(&item.label) == *words;
            let only = || !words.is_empty() && found.iter().filter(|f| f.0 == *words).count() == 1 && old.iter().filter(|o| alike(o)).count() == 1;
            let same = old.iter().position(|o| alike(o) && one_place(&o.area, area)).or_else(|| if only() { old.iter().position(alike) } else { None });
            let id = same.map_or_else(|| { *next += 1; *next }, |at| old.swap_remove(at).id);
            items.push(Item { id, label: label.clone(), area: *area });
        }
        items.sort_by(|a, b| a.area.middle().1.total_cmp(&b.area.middle().1));
        Self { glance, unit, items }
    }

    pub fn item(&self, id: u32) -> Option<&Item> {
        self.items.iter().find(|item| item.id == id)
    }

    /// Whether something on the screen says exactly this.
    pub fn says(&self, text: &str) -> bool {
        let words = plain(text);
        self.items.iter().any(|item| plain(&item.label) == words)
    }

    /// Those that say it best, and where in each. The whole label goes before
    /// words of it, those before a part of a word, and that before what is
    /// only much like it.
    pub fn find(&self, text: &str) -> Vec<(&Item, (f64, f64))> {
        const ALIKE: f64 = 0.75;
        const LONG_ENOUGH: usize = 4;
        let words = plain(text);
        let signs = text.trim().to_lowercase();
        let rank = |item: &Item| {
            let label = plain(&item.label);
            // Nothing but signs, such as "+".
            if words.is_empty() {
                return (!signs.is_empty() && item.label.trim().to_lowercase() == signs).then_some((0, item.area.middle()));
            }
            if label == words {
                return Some((0, item.area.middle()));
            }
            if let Some(at) = label.find(&words) {
                let count = |part: &str| part.chars().count() as f64;
                // The words themselves may be a link in a longer line.
                let along = (count(&label[..at]) + count(&words) / 2.0) / count(&label);
                let place = (item.area.x1 + item.area.width() * along, item.area.middle().1);
                let whole = (at == 0 || label[..at].ends_with(' ')) && label[at + words.len()..].chars().next().is_none_or(|c| c == ' ');
                return Some((if whole { 1 } else { 2 }, place));
            }
            (words.chars().count() >= LONG_ENOUGH && likeness(&label, &words) >= ALIKE).then(|| (3, item.area.middle()))
        };
        let ranked: Vec<_> = self.items.iter().filter_map(|item| rank(item).map(|(rank, place)| (rank, item, place))).collect();
        let best = ranked.iter().map(|r| r.0).min();
        ranked.into_iter().filter(|r| Some(r.0) == best).map(|(_, item, place)| (item, place)).collect()
    }

    /// Labels somebody may have meant.
    pub fn like(&self, text: &str) -> Vec<&Item> {
        let words = plain(text);
        let mut near: Vec<_> = self.items.iter().map(|item| (likeness(&plain(&item.label), &words), item)).filter(|(like, _)| *like > 0.4).collect();
        near.sort_by(|a, b| b.0.total_cmp(&a.0));
        near.into_iter().take(4).map(|(_, item)| item).collect()
    }

    /// What is there now and was not in `before`, and how much is gone. The
    /// rest of a line that something covers now is not new.
    pub fn since<'a>(&'a self, before: &View) -> (Vec<&'a Item>, usize) {
        const LEVEL: f64 = 8.0;
        let is_rest = |item: &Item| {
            let words = plain(&item.label);
            before.items.iter().any(|old| {
                let level = (old.area.middle().1 - item.area.middle().1).abs() < LEVEL && old.area.x1 - LEVEL < item.area.x1 && old.area.x2 + LEVEL > item.area.x2;
                // Its ends may be cut in the middle of a letter.
                let core = words.char_indices().nth(1).map_or("", |(at, _)| &words[at..]);
                level && old.label.len() > item.label.len() && core.len() > 1 && plain(&old.label).contains(core)
            })
        };
        // Seen only now, though it was there before.
        let is_late = |item: &Item| before.unit == self.unit && before.glance.same_in(&self.glance, &item.area.scaled(self.unit));
        let new = self.items.iter().filter(|item| before.item(item.id).is_none() && !is_late(item) && !is_rest(item)).collect();
        (new, before.items.iter().filter(|item| self.item(item.id).is_none()).count())
    }
}

pub fn named(item: &Item) -> String {
    let (x, y) = item.area.middle();
    format!("[{}]{:?} at {x:.0},{y:.0}", item.id, short(&item.label))
}

fn short(label: &str) -> String {
    match label.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", &label[..end]),
        None => label.to_owned(),
    }
}

/// A line for each row of the screen: `y131: [12]YouTube@125 [13]@560`.
pub fn list(items: &[&Item]) -> String {
    let mut shown = items.to_vec();
    // Those without words go first, the smallest before the others.
    shown.sort_by_key(|item| (item.label.is_empty(), Reverse((item.area.width() * item.area.height()) as u64 * u64::from(item.label.is_empty()))));
    shown.truncate(MOST);
    shown.sort_by(|a, b| a.area.middle().1.total_cmp(&b.area.middle().1));
    let mut rows: Vec<(f64, Vec<&Item>)> = Vec::new();
    for item in shown {
        const LEVEL: f64 = 6.0;
        let y = item.area.middle().1;
        match rows.last_mut() {
            Some((row, items)) if y - *row <= LEVEL => items.push(item),
            _ => rows.push((y, vec![item])),
        }
    }
    let mut text = String::new();
    for (y, mut items) in rows {
        items.sort_by(|a, b| a.area.x1.total_cmp(&b.area.x1));
        let _ = write!(text, "y{y:.0}:");
        for item in items {
            let _ = write!(text, " [{}]{}@{:.0}", item.id, short(&item.label), item.area.middle().0);
        }
        text.push('\n');
    }
    if items.len() > MOST {
        let _ = writeln!(text, "and {} more: look with find or area", items.len() - MOST);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(label: &str, x: f64, y: f64) -> Element {
        Element { label: label.into(), area: Area { x1: x, y1: y, x2: x + 100.0, y2: y + 20.0 } }
    }

    /// Gray, with a bright mark at each of `marks`.
    fn picture(marks: &[(usize, usize)]) -> Picture {
        let mut pixels = vec![60; 1280 * 720 * 3];
        for (x, y) in marks {
            (0..16).for_each(|row| pixels[((y + row) * 1280 + x) * 3..][..90].fill(220));
        }
        Picture { width: 1280, height: 720, pixels }
    }

    #[test]
    fn things_keep_their_numbers() {
        let mut next = 0;
        let first = View::new(&picture(&[(0, 100), (0, 200), (0, 300)]), vec![element("Save", 0.0, 100.0), element("Open", 0.0, 200.0), element("", 0.0, 300.0)], &View::default(), &mut next);
        assert_eq!(first.items.iter().map(|i| i.id).collect::<Vec<_>>(), [1, 2, 3]);
        // Read wrong the second time, moved, and gone for something else.
        let second = View::new(&picture(&[(0, 100), (0, 400), (0, 308)]), vec![element("5ave", 0.0, 100.0), element("Open", 0.0, 400.0), element("Close", 0.0, 300.0)], &first, &mut next);
        assert_eq!(second.items.iter().map(|i| (i.id, i.label.as_str())).collect::<Vec<_>>(), [(1, "Save"), (4, "Close"), (2, "Open")]);
        let (new, gone) = second.since(&first);
        assert_eq!((list(&new), gone), ("y310: [4]Close@50\n".into(), 1));
    }

    #[test]
    fn what_is_left_of_a_covered_line_is_no_news() {
        let line = |id, label: &str, x: f64| Item { id, label: label.into(), area: element("", x, 100.0).area };
        let long = Item { area: Area { x1: 0.0, y1: 100.0, x2: 600.0, y2: 120.0 }, ..line(1, "Yes, I checked it on both servers", 0.0) };
        let before = View { items: vec![long], ..View::default() };
        let now = View { items: vec![line(2, "Jon both servers", 450.0), line(3, "Search", 100.0)], ..View::default() };
        assert_eq!(now.since(&before).0.iter().map(|i| i.id).collect::<Vec<_>>(), [3]);
    }

    #[test]
    fn the_best_match_wins() {
        let labels = ["Save as", "Save", "Autosave", "Сохранить", "Terms and Conditions", "+", "Cancel", "Sign in", "Sign in"];
        let items = labels.iter().zip(1..).map(|(label, id)| Item { id, label: (*label).into(), area: element("", 0.0, f64::from(id) * 30.0).area }).collect();
        let view = View { items, unit: 1.0, ..View::default() };
        let ids = |text: &str| view.find(text).iter().map(|f| f.0.id).collect::<Vec<_>>();
        assert_eq!((ids("save"), ids("SAVE AS"), ids("autos"), ids("+")), (vec![2], vec![1], vec![3], vec![6]));
        assert_eq!(ids("Coxpанить"), [4], "with letters of another alphabet");
        assert_eq!((ids("Cancei"), ids("sign in"), ids("Print")), (vec![7], vec![8, 9], vec![]));
        assert!(view.find("Conditions")[0].1.0 > 60.0, "the word itself");
        assert_eq!(view.like("Save all")[0].label, "Save as");
    }
}
