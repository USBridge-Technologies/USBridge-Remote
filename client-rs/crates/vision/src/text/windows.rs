//! Reads with the text recognition that comes with Windows.

use std::{fmt::Display, thread};

use windows::{Globalization::Language, Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap}, Media::Ocr::{OcrEngine, OcrWord}, Storage::Streams::DataWriter, core::HSTRING};

use super::Reader;
use crate::{Area, Error, Picture, Text, picture::by_rows};

/// It does not say how sure it is.
const SURE: f64 = 0.9;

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
        let (latin, russian) = thread::scope(|scope| {
            let russian = scope.spawn(|| look(&self.russian, &bitmap(picture, |p| [p[2], p[1], p[0]])?));
            let latin = bitmap(picture, |p| [p[0]; 3]).and_then(|bitmap| look(&self.latin, &bitmap));
            (latin, russian.join().unwrap_or_else(|_| Ok(Vec::new())))
        });
        let lines = chosen(latin.map_err(failed)?, russian.map_err(failed)?);
        let mut lines: Vec<_> = lines.into_iter().flat_map(apart).collect();
        lines.retain(|line| wanted(&line.bbox));
        Ok(lines)
    }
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
        Ok(Word { text, bbox: Area { x1, y1, x2: x1 + f64::from(area.Width), y2: y1 + f64::from(area.Height) } })
    };
    let found = engine.RecognizeAsync(bitmap)?.join()?.Lines()?;
    found.into_iter().map(|line| line.Words()?.into_iter().map(word).collect()).collect()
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

/// Which of the two readings of a word is right, if they tell.
fn russian_is_right(latin: &str, russian: &str) -> Option<bool> {
    /// No Latin letter looks like them.
    const OWN: &str = "бвгджзийклмнптфцчшщъыьэюяБГДЖЗИЙЛПФЦЧШЩЪЫЬЭЮЯ";
    /// Small ones that Latin letters were taken for.
    const MISTAKEN: &str = "гдкмптш";
    if !russian.chars().any(is_russian) {
        return Some(false);
    }
    let (pure, whole) = (russian.chars().filter(|c| c.is_alphabetic()).all(is_russian), is_clean(russian));
    if is_clean(latin) && !(pure && whole) {
        return Some(false);
    }
    if russian.contains(|c| OWN.contains(c) && !MISTAKEN.contains(c)) {
        return Some(true);
    }
    // A capital after a small letter: `TecT`.
    let odd = latin.chars().zip(latin.chars().skip(1)).any(|(a, b)| a.is_lowercase() && b.is_uppercase());
    (odd && pure && whole).then_some(true)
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
        let mostly = count(true) > count(false);
        for (word, (other, right)) in line.iter_mut().zip(pairs) {
            if let (Some(other), true) = (other, right.unwrap_or(mostly)) {
                *word = other;
            }
        }
    }
    let unseen = |line: Line| line.into_iter().filter(|word| !seen.iter().any(|area| area.touches(&word.bbox))).collect();
    lines.extend(russian.into_iter().map(unseen).filter(|line: &Line| !line.is_empty()));
    lines
}

fn is_same(a: &Area, b: &Area) -> bool {
    let middle = ((a.x1 + a.x2) / 2.0, (a.y1 + a.y2) / 2.0);
    (b.x1..=b.x2).contains(&middle.0) && (b.y1..=b.y2).contains(&middle.1)
}

/// Things beside each other, as in a menu, come as one line.
fn apart(line: Line) -> Vec<Text> {
    /// Of the height of the line. A space is a third of it.
    const GAP: f64 = 1.0;
    let height = line.iter().map(|word| word.bbox.height()).fold(0.0, f64::max);
    let mut found: Vec<Text> = Vec::new();
    for word in line {
        match found.last_mut().filter(|before| word.bbox.x1 - before.bbox.x2 < height * GAP) {
            Some(before) => {
                before.text = format!("{} {}", before.text, word.text);
                before.bbox = before.bbox.around(&word.bbox);
            }
            None => found.push(Text { id: String::new(), bbox: word.bbox, text: word.text, confidence: SURE }),
        }
    }
    found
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
            ("naponb", "Пароль", Some(true)),
            ("OKHO", "Окно", Some(true)),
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
    }

    #[test]
    fn a_menu_is_not_one_line() {
        let found = apart(vec![word("Save", 0.0, 20.0), word("as", 23.0, 33.0), word("Edit", 50.0, 70.0)]);
        assert_eq!(found.iter().map(|t| (t.text.as_str(), t.bbox.x2)).collect::<Vec<_>>(), [("Save as", 33.0), ("Edit", 70.0)]);
        assert!(apart(Vec::new()).is_empty());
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
