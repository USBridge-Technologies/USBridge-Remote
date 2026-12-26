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
            lines.retain(|line| wanted(&line.bbox));
            Ok(lines)
        })
    }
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
