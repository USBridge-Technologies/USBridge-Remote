//! Reads with the text recognition that comes with Windows.

use std::{borrow::Cow, fmt::Display, thread};

use windows::{Globalization::Language, Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap}, Media::Ocr::{OcrEngine, OcrWord}, Storage::Streams::DataWriter, core::HSTRING};

use super::Reader;
use crate::{Area, Error, Picture, Text, picture::by_rows};

/// It does not say how sure it is.
const SURE: f64 = 0.9;
/// Letters on a screen this wide are large enough.
const LARGE: usize = 2560;

/// Each misses some words, now and then a whole button, so two look, and not at
/// the same: one only at how red everything is, where white on blue stands out
/// and red on white is lost, the other at all colours.
pub(crate) struct Windows {
    latin: OcrEngine,
    /// Knows Latin letters as well, but not as surely. Without Russian in this
    /// Windows, the same as the first.
    russian: OcrEngine,
}

impl Windows {
    /// `None` where Windows has nothing to read with.
    pub(crate) fn find() -> Option<Self> {
        let engine = |tag: &str| OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&HSTRING::from(tag)).ok()?).ok();
        let russian = engine("ru");
        let latin = engine("en-US").or_else(|| engine("en-GB")).or_else(|| OcrEngine::TryCreateFromUserProfileLanguages().ok()).or_else(|| russian.clone())?;
        Some(Self { russian: russian.unwrap_or_else(|| latin.clone()), latin })
    }
}

impl Reader for Windows {
    fn is_quick(&self) -> bool {
        true
    }

    fn read(&self, picture: &Picture, wanted: &dyn Fn(&Area) -> bool, _placed: &mut dyn FnMut(Vec<Text>)) -> Result<Vec<Text>, Error> {
        if picture.is_empty() {
            return Ok(Vec::new());
        }
        // A little larger, fewer lines are missed.
        let mut lines = self.lines(picture, if picture.width <= LARGE { 1.25 } else { 1.0 })?;
        for row in unread(picture, &lines) {
            // What is missed in one size is often seen in another.
            for scale in [1.875, 2.5] {
                let width = |lines: &[Text]| lines.iter().map(|line| line.bbox.width()).sum::<f64>();
                let (had, others): (Vec<_>, Vec<_>) = lines.into_iter().partition(|line| is_same(&line.bbox, &row));
                let mut again = self.lines(&picture.crop(&row), scale)?;
                again.iter_mut().for_each(|line| line.bbox = line.bbox.moved(row.x1, row.y1));
                // Pictures have none at any size.
                let none = again.is_empty();
                let best = if width(&again) > width(&had) { again } else { had };
                let done = none || width(&best) > row.width() * 0.8;
                lines = others.into_iter().chain(best).collect();
                if done {
                    break;
                }
            }
        }
        lines.retain(|line| wanted(&line.bbox));
        Ok(lines)
    }
}

impl Windows {
    /// What both see in a picture made larger.
    fn lines(&self, picture: &Picture, scale: f64) -> Result<Vec<Text>, Error> {
        let larger = |size: usize| (size as f64 * scale) as usize;
        let seen = if scale > 1.0 { Cow::Owned(picture.resize(larger(picture.width), larger(picture.height))) } else { Cow::Borrowed(picture) };
        let (latin, russian) = thread::scope(|scope| {
            let russian = scope.spawn(|| look(&self.russian, &bitmap(&seen, |p| [p[2], p[1], p[0]])?));
            let latin = bitmap(&seen, |p| [p[0]; 3]).and_then(|bitmap| look(&self.latin, &bitmap));
            (latin, russian.join().unwrap_or_else(|_| Ok(Vec::new())))
        });
        let mut lines: Vec<_> = chosen(latin.map_err(failed)?, russian.map_err(failed)?).into_iter().flat_map(apart).collect();
        lines.iter_mut().for_each(|line| line.bbox = line.bbox.scaled(1.0 / scale));
        Ok(lines)
    }
}

/// Rows where something stands beside a line that was read, on the same plain
/// ground, and was not read: a long path is often left out. Alone and larger it
/// is read.
fn unread(picture: &Picture, lines: &[Text]) -> Vec<Area> {
    /// A row takes some ten milliseconds.
    const MOST: usize = 12;
    /// Windows sees nothing in less than 40 pixels, and little without a margin.
    const MARGIN: f64 = 10.0;
    let mut rows: Vec<Area> = Vec::new();
    for line in lines {
        let area = &line.bbox;
        if rows.len() == MOST {
            break;
        }
        if rows.iter().any(|row| is_same(area, row)) {
            continue;
        }
        let beside: Vec<Area> = lines.iter().map(|l| l.bbox).filter(|other| other.y1 < area.y2 && other.y2 > area.y1).collect();
        if let Some(row) = row_around(picture, area, &beside) {
            rows.push(row.grown(MARGIN));
        }
    }
    // In whole pixels and inside, as they are cut out.
    let (width, height) = (picture.width as f64, picture.height as f64);
    rows.iter().map(|a| Area { x1: a.x1.max(0.0).floor(), y1: a.y1.max(0.0).floor(), x2: a.x2.min(width).ceil(), y2: a.y2.min(height).ceil() }).collect()
}

/// All that is on the ground of `line` at its height, if more than `read`.
fn row_around(picture: &Picture, line: &Area, read: &[Area]) -> Option<Area> {
    const DIFFERS: u8 = 40;
    let (top, bottom) = ((line.y1 - 3.0).max(0.0) as usize, (line.y2 + 3.0) as usize);
    let height = line.height();
    if bottom >= picture.height || line.x1 < 3.0 || height < 6.0 {
        return None;
    }
    let pixel = |x: usize, y: usize| &picture.pixels[(y * picture.width + x) * 3..][..3];
    let ground = pixel(line.x1 as usize - 3, top);
    let differs = |x: usize, y: usize| pixel(x, y).iter().zip(ground).any(|(a, b)| a.abs_diff(*b) > DIFFERS);
    // Further than this it is another thing.
    let far = height * 2.5;
    let mut row = *line;
    let mut missed = 0;
    let mut go = |columns: &mut dyn Iterator<Item = usize>| {
        let mut empty = 0.0;
        for x in columns {
            let at = x as f64;
            // The edge of a window; a letter reaches out on one side only.
            if differs(x, top) && differs(x, bottom) || empty > far {
                break;
            }
            let known = read.iter().any(|area| (area.x1 - 2.0..=area.x2 + 2.0).contains(&at));
            if known || (top + 3..bottom - 2).any(|y| differs(x, y)) {
                (row.x1, row.x2) = (row.x1.min(at), row.x2.max(at));
                missed += usize::from(!known);
                empty = 0.0;
            } else {
                empty += 1.0;
            }
        }
    };
    go(&mut (line.x2 as usize..picture.width));
    go(&mut (0..line.x1 as usize).rev());
    (missed as f64 > height * 1.5).then_some(row)
}

fn failed(error: impl Display) -> Error {
    Error::Text(error.to_string())
}

/// `seen` gives blue, green and red for red, green and blue.
fn bitmap(picture: &Picture, seen: impl Fn(&[u8]) -> [u8; 3] + Sync) -> windows::core::Result<SoftwareBitmap> {
    let (width, row) = (picture.width, picture.width * 4);
    let mut pixels = vec![255; row * picture.height];
    by_rows(&mut pixels, row, |y, line| {
        for (to, from) in line.chunks_exact_mut(4).zip(picture.pixels[y * width * 3..].chunks_exact(3)) {
            to[..3].copy_from_slice(&seen(from));
        }
    });
    let writer = DataWriter::new()?;
    writer.WriteBytes(&pixels)?;
    SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, width as i32, picture.height as i32)
}

#[derive(Debug, Clone, PartialEq)]
struct Word {
    text: String,
    bbox: Area,
}

type Line = Vec<Word>;

fn look(engine: &OcrEngine, bitmap: &SoftwareBitmap) -> windows::core::Result<Vec<Line>> {
    let word = |word: OcrWord| {
        let (area, text) = (word.BoundingRect()?, word.Text()?.to_string());
        let (x1, y1) = (f64::from(area.X), f64::from(area.Y));
        Ok(Word { text: with_hyphens(&text), bbox: Area { x1, y1, x2: x1 + f64::from(area.Width), y2: y1 + f64::from(area.Height) } })
    };
    let found = engine.RecognizeAsync(bitmap)?.join()?.Lines()?;
    found.into_iter().map(|line| line.Words()?.into_iter().map(word).collect()).collect()
}

/// Inside a word it takes them for dashes: `25—40`.
fn with_hyphens(word: &str) -> String {
    let inside = |at: usize| at > 0 && word[at..].chars().nth(1).is_some();
    word.char_indices().map(|(at, c)| if matches!(c, '–' | '—') && inside(at) { '-' } else { c }).collect()
}

fn is_russian(letter: char) -> bool {
    ('\u{400}'..='\u{4ff}').contains(&letter)
}

/// Nothing but letters, and capitals only where a word has them.
fn is_clean(word: &str) -> bool {
    let word = word.trim_matches(|c: char| c.is_ascii_punctuation());
    let rest = word.chars().skip(1).collect::<String>();
    !word.is_empty() && word.chars().all(char::is_alphabetic) && (word.chars().all(char::is_uppercase) || rest.chars().all(char::is_lowercase))
}

/// No Latin letter looks like them, or was taken for one of them.
const OWN: &str = "бвжзийлнфцчщъыьэюяБГДЖЗИЙЛПФЦЧШЩЪЫЬЭЮЯ";

/// Which of the two readings of a word is right, if they tell. English read as
/// Russian may look whole, too: `бог` is what becomes of `for`.
fn russian_is_right(latin: &str, russian: &str) -> Option<bool> {
    /// No Russian letter is taken for them.
    const LATIN: &str = "dfgjktzDFGQWZ";
    let letters = latin.chars().filter(|c| c.is_alphabetic()).count();
    if letters == 0 || !russian.chars().any(is_russian) {
        return Some(false);
    }
    let (pure, whole) = (russian.chars().filter(|c| c.is_alphabetic()).all(is_russian), is_clean(russian));
    if is_clean(latin) && (!(pure && whole) || latin.contains(|c| LATIN.contains(c))) {
        return Some(false);
    }
    // A capital after a small letter: `TecT`.
    let odd = latin.chars().zip(latin.chars().skip(1)).any(|(a, b)| a.is_lowercase() && b.is_uppercase());
    if is_clean(latin) || letters < 3 {
        return None;
    }
    (russian.contains(|c| OWN.contains(c)) || odd && pure && whole).then_some(true)
}

/// A word with Latin letters or digits and no Russian ones but those that look
/// the same, such as `1080р`, in Latin letters.
fn in_latin(word: &str) -> String {
    const SAME: (&str, &str) = ("аекорсухАВЕКМНОРСТУХ", "aekopcyxABEKMHOPCTYX");
    let latin = |c: char| if is_russian(c) { SAME.1.chars().nth(SAME.0.chars().position(|same| same == c)?) } else { Some(c) };
    let mixed = word.chars().any(|c| c.is_ascii_alphanumeric());
    mixed.then(|| word.chars().map(latin).collect()).flatten().unwrap_or_else(|| word.into())
}

/// The lines of the first, with the words that only the second reads right, and
/// then those that only the second sees.
fn chosen(latin: Vec<Line>, russian: Vec<Line>) -> Vec<Line> {
    let mut others: Vec<Option<Word>> = russian.iter().flatten().cloned().map(Some).collect();
    let seen: Vec<Area> = latin.iter().flatten().map(|word| word.bbox).collect();
    let mut lines = latin;
    for line in &mut lines {
        let pairs: Vec<_> = line
            .iter()
            .map(|word| {
                let same = others.iter_mut().find(|other| other.as_ref().is_some_and(|other| is_same(&word.bbox, &other.bbox)));
                let other = same.and_then(Option::take);
                let right = other.as_ref().and_then(|other| russian_is_right(&word.text, &other.text));
                (other, right)
            })
            .collect();
        // Words that do not tell, such as prepositions, are as most beside them.
        let count = |which| pairs.iter().filter(|(_, right)| *right == Some(which)).count();
        // Where none tells, as on a button, it is Russian if it has letters of its own.
        let own = || pairs.iter().flat_map(|(other, _)| other).any(|other| other.text.contains(|c| OWN.contains(c)));
        let (yes, no) = (count(true), count(false));
        let mostly = yes > no || yes == no && own();
        for (word, (other, right)) in line.iter_mut().zip(pairs) {
            if let (Some(other), true) = (other, right.unwrap_or(mostly)) {
                *word = other;
            }
        }
    }
    let unseen = |line: Line| {
        let words = line.into_iter().filter(|word| !seen.iter().any(|area| area.touches(&word.bbox)));
        words.map(|word| Word { text: in_latin(&word.text), ..word }).collect()
    };
    lines.extend(russian.into_iter().map(unseen).filter(|line: &Line| !line.is_empty()));
    lines
}

fn is_same(a: &Area, b: &Area) -> bool {
    let middle = ((a.x1 + a.x2) / 2.0, (a.y1 + a.y2) / 2.0);
    (b.x1..=b.x2).contains(&middle.0) && (b.y1..=b.y2).contains(&middle.1)
}

/// Things beside each other, as in a menu, come as one line.
fn apart(line: Line) -> Vec<Text> {
    /// Of the height of the line. A space is a third of it, and in a terminal
    /// up to nine tenths.
    const GAP: f64 = 1.2;
    let height = line.iter().map(|word| word.bbox.height()).fold(0.0, f64::max);
    let mut found: Vec<Text> = Vec::new();
    for word in line {
        match found.last_mut().filter(|before| word.bbox.x1 - before.bbox.x2 < height * GAP) {
            Some(before) => {
                let space = if is_one(&before.text, &word.text, (word.bbox.x1 - before.bbox.x2) / height) { "" } else { " " };
                before.text = format!("{}{space}{}", before.text, word.text);
                before.bbox = before.bbox.around(&word.bbox);
            }
            None => found.push(Text { id: String::new(), bbox: word.bbox, text: word.text, confidence: SURE }),
        }
    }
    found
}

/// Whether a dot or the like was taken for a word: `menu. png`. The gap is as
/// for `apart`.
fn is_one(before: &str, next: &str, gap: f64) -> bool {
    gap < 0.3 && before.ends_with(['.', '\\', '/']) || gap < 0.5 && next.chars().all(|c| ".,:;)\\".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, x1: f64, x2: f64) -> Word {
        Word { text: text.into(), bbox: Area { x1, y1: 0.0, x2, y2: 10.0 } }
    }

    #[test]
    fn of_two_readings_the_right_one_stays() {
        // As Windows reads them.
        for (latin, russian, right) in [
            ("CoxpaHMTb", "Сохранить", Some(true)),
            ("nanKa", "Папка", Some(true)),
            ("for", "бог", Some(false)),
            ("4K", "цк", None),
            ("25-40", "25-цэ", Some(false)),
            ("you", "уои", None),
            ("naponb", "Пароль", None),
            ("OKHO", "Окно", None),
            ("noAKnl-oueH0", "Подключено", Some(true)),
            ("TecT", "тест", Some(true)),
            ("Backup", "ВасКир", Some(false)),
            ("Apply", "Арр1у", Some(false)),
            ("Keyboard", "keyboard", Some(false)),
            ("1429", "1429", Some(false)),
            ("Open", "Ореп", None),
            ("OT", "от", None),
        ] {
            assert_eq!(russian_is_right(latin, russian), right, "{latin} {russian}");
        }
    }

    #[test]
    fn a_word_that_does_not_tell_is_as_the_line_and_none_is_lost() {
        let latin = vec![vec![word("OT", 0.0, 10.0), word("napons", 13.0, 40.0)], vec![word("Open", 100.0, 140.0)]];
        let russian = vec![vec![word("от", 0.0, 10.0), word("Пароль", 13.0, 40.0), word("Ореп", 100.0, 140.0), word("Error", 200.0, 240.0)]];
        let lines = chosen(latin, russian);
        assert_eq!(lines, [vec![word("от", 0.0, 10.0), word("Пароль", 13.0, 40.0)], vec![word("Open", 100.0, 140.0)], vec![word("Error", 200.0, 240.0)]]);
        let lines = chosen(vec![vec![word("Do", 0.0, 10.0), word("you", 13.0, 40.0), word("want", 43.0, 60.0)]], vec![vec![word("Do", 0.0, 10.0), word("уои", 13.0, 40.0), word("want", 43.0, 60.0), word("1080р", 80.0, 99.0)]]);
        assert_eq!(lines.iter().flatten().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["Do", "you", "want", "1080p"]);
    }

    #[test]
    fn a_menu_is_not_one_line() {
        let found = apart(vec![word("Save", 0.0, 20.0), word("as", 23.0, 33.0), word("Edit", 50.0, 70.0)]);
        assert_eq!(found.iter().map(|t| (t.text.as_str(), t.bbox.x2)).collect::<Vec<_>>(), [("Save as", 33.0), ("Edit", 70.0)]);
        assert!(apart(Vec::new()).is_empty());
        let name = apart(vec![word("menu.", 0.0, 50.0), word("png", 52.5, 80.0), word(".", 84.0, 86.0)]);
        assert_eq!(name[0].text, "menu.png.");
        assert_eq!(["25—40", "—", "a—"].map(with_hyphens), ["25-40", "—", "a—"]);
    }

    #[test]
    fn what_is_left_out_of_a_row_is_seen() {
        let mut picture = Picture::new(400, 60, 20);
        let mut draw = |x: std::ops::Range<usize>| (20..30).for_each(|y| x.clone().step_by(2).for_each(|x| picture.pixels[(y * 400 + x) * 3..][..3].fill(200)));
        draw(20..60);
        draw(70..200);
        draw(300..390);
        let line = |x1: f64, x2: f64| Text { bbox: Area { x1, y1: 20.0, x2, y2: 30.0 }, ..Text::default() };
        // The third is too far to be of the same line.
        assert_eq!(unread(&picture, &[line(20.0, 60.0)]), [Area { x1: 8.0, y1: 10.0, x2: 208.0, y2: 40.0 }]);
        assert!(unread(&picture, &[line(20.0, 60.0), line(70.0, 200.0)]).is_empty());
    }

    /// Where Windows has the languages for it.
    #[test]
    fn buttons_are_read_where_they_are() {
        let Some(reader) = Windows::find().filter(|r| r.russian.RecognizerLanguage().and_then(|l| l.LanguageTag()).is_ok_and(|tag| tag == "ru")) else { return };
        let picture = Picture::from_png(include_bytes!("buttons.png")).unwrap();
        let found = reader.read(&picture, &|_| true, &mut |_| ()).unwrap();
        // As the browser that drew them has them.
        for (text, x, y) in [("Cancel", 53.0, 31.0), ("Sign in", 461.5, 31.0), ("Сохранить", 640.0, 31.0)] {
            let area = found.iter().find(|t| t.text == text).unwrap_or_else(|| panic!("no {text} in {found:?}")).bbox;
            let middle = ((area.x1 + area.x2) / 2.0, (area.y1 + area.y2) / 2.0);
            assert!((middle.0 - x).abs() < 4.0 && (middle.1 - y).abs() < 4.0, "{text} at {middle:?}");
        }
        assert!(reader.read(&Picture::default(), &|_| true, &mut |_| ()).unwrap().is_empty());
    }
}
