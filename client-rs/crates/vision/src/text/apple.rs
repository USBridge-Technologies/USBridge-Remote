//! Reads with the Vision framework of macOS and iOS.

use objc2::{AnyThread, rc::{Retained, autoreleasepool}};
use objc2_core_foundation::CFData;
use objc2_core_graphics::{CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage};
use objc2_foundation::{NSArray, NSDictionary, NSString};
use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel};

use super::Reader;
use crate::{Area, Error, Picture, Text};

/// macOS 11 and 12 know no Russian, and fail over a language they do not know.
const LANGUAGES: [&[&str]; 2] = [&["en-US", "ru-RU"], &["en-US"]];

pub(crate) struct Vision;

impl Reader for Vision {
    fn is_quick(&self) -> bool {
        true
    }

    fn read(&self, picture: &Picture, wanted: &dyn Fn(&Area) -> bool, _placed: &mut dyn FnMut(Vec<Text>)) -> Result<Vec<Text>, Error> {
        if picture.is_empty() {
            return Ok(Vec::new());
        }
        autoreleasepool(|_| {
            let image = image(picture).ok_or_else(|| Error::Text("no memory for the picture".into()))?;
            let mut found = Err(String::new());
            for languages in LANGUAGES {
                found = look(&image, languages);
                if found.is_ok() {
                    break;
                }
            }
            let (width, height) = (picture.width as f64, picture.height as f64);
            let mut lines = found.map_err(Error::Text)?;
            for line in &mut lines {
                // Parts of the whole, counted from the bottom.
                let Area { x1, y1, x2, y2 } = line.bbox;
                line.bbox = Area { x1: x1 * width, y1: (1.0 - y2) * height, x2: x2 * width, y2: (1.0 - y1) * height };
            }
            let mut lines = joined(lines);
            lines.retain(|line| wanted(&line.bbox));
            Ok(lines)
        })
    }
}

/// Long lines come in pieces, with no more than a space between them. Things
/// that stand beside each other, as in a menu, are further apart.
fn joined(mut pieces: Vec<Text>) -> Vec<Text> {
    /// Of the height of the line.
    const SPACE: f64 = 0.6;
    pieces.sort_by(|a, b| a.bbox.x1.total_cmp(&b.bbox.x1));
    let mut lines: Vec<Text> = Vec::new();
    for piece in pieces {
        let next = piece.bbox;
        let before = lines.iter_mut().find(|line| {
            let line = line.bbox;
            let (low, high) = (line.height().min(next.height()), line.height().max(next.height()));
            let level = line.y2.min(next.y2) - line.y1.max(next.y1) > low * 0.6;
            level && high < low * 1.6 && (next.x1 - line.x2).abs() < low * SPACE
        });
        let Some(line) = before else {
            lines.push(piece);
            continue;
        };
        line.bbox = Area { x1: line.bbox.x1, y1: line.bbox.y1.min(next.y1), x2: line.bbox.x2.max(next.x2), y2: line.bbox.y2.max(next.y2) };
        line.text = format!("{} {}", line.text, piece.text);
        line.confidence = line.confidence.min(piece.confidence);
    }
    lines.sort_by(|a, b| a.bbox.y1.total_cmp(&b.bbox.y1));
    lines
}

fn image(picture: &Picture) -> Option<objc2_core_foundation::CFRetained<CGImage>> {
    let data = CFData::from_bytes(&picture.pixels);
    let provider = CGDataProvider::with_cf_data(Some(&data))?;
    let colors = CGColorSpace::new_device_rgb()?;
    let (width, height) = (picture.width, picture.height);
    // SAFETY: three bytes for each pixel in rows without gaps, which the provider keeps.
    unsafe { CGImage::new(width, height, 8, 24, width * 3, Some(&colors), CGBitmapInfo(0), Some(&provider), std::ptr::null(), false, CGColorRenderingIntent::RenderingIntentDefault) }
}

fn look(image: &CGImage, languages: &[&str]) -> Result<Vec<Text>, String> {
    let request = VNRecognizeTextRequest::new();
    request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    // It takes four times the work, and names and code are no better for it.
    request.setUsesLanguageCorrection(false);
    let languages: Vec<_> = languages.iter().map(|l| NSString::from_str(l)).collect();
    request.setRecognitionLanguages(&NSArray::from_retained_slice(&languages));
    // SAFETY: no options, so none of a wrong type.
    let handler = unsafe { VNImageRequestHandler::initWithCGImage_options(VNImageRequestHandler::alloc(), image, &NSDictionary::new()) };
    let requests: Retained<NSArray<VNRequest>> = NSArray::from_slice(&[&**request]);
    handler.performRequests_error(&requests).map_err(|e| e.localizedDescription().to_string())?;
    let found = request.results().map(|r| r.to_vec()).unwrap_or_default();
    let lines = found.iter().filter_map(|line| {
        let best = line.topCandidates(1).firstObject()?;
        // SAFETY: a plain getter.
        let area = unsafe { line.boundingBox() };
        let bbox = Area { x1: area.origin.x, y1: area.origin.y, x2: area.origin.x + area.size.width, y2: area.origin.y + area.size.height };
        Some(Text { id: String::new(), bbox, text: best.string().to_string(), confidence: f64::from(best.confidence()) })
    });
    Ok(lines.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_of_a_line_are_one_and_a_menu_is_not() {
        let piece = |text: &str, x1: f64, x2: f64, y1: f64| Text { text: text.into(), bbox: Area { x1, y1, x2, y2: y1 + 33.0 }, confidence: 1.0, ..Text::default() };
        let lines = joined(vec![piece("but", 1016.0, 1088.0, 698.0), piece("confirmed,", 792.0, 1010.0, 697.0), piece("the code", 1094.0, 1300.0, 698.0), piece("below", 792.0, 900.0, 737.0), piece("Copy", 1345.0, 1420.0, 698.0)]);
        assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["confirmed, but the code", "Copy", "below"]);
        assert_eq!(lines[0].bbox, Area { x1: 792.0, y1: 697.0, x2: 1300.0, y2: 731.0 });
    }

    #[test]
    fn buttons_are_read_where_they_are() {
        let picture = Picture::from_png(include_bytes!("buttons.png")).unwrap();
        let found = Vision.read(&picture, &|_| true, &mut |_| ()).unwrap();
        // As the browser that drew them has them.
        for (text, x, y) in [("Cancel", 53.0, 31.0), ("Sign in", 461.5, 31.0), ("Сохранить", 640.0, 31.0)] {
            let area = found.iter().find(|t| t.text == text).unwrap_or_else(|| panic!("no {text} in {found:?}")).bbox;
            let middle = ((area.x1 + area.x2) / 2.0, (area.y1 + area.y2) / 2.0);
            assert!((middle.0 - x).abs() < 4.0 && (middle.1 - y).abs() < 4.0, "{text} at {middle:?}");
        }
        let left = Vision.read(&picture, &|line| line.x2 < 100.0, &mut |_| ()).unwrap();
        assert!(!left.is_empty() && left.len() < found.len());
        assert!(Vision.read(&Picture::default(), &|_| true, &mut |_| ()).unwrap().is_empty());
    }
}
