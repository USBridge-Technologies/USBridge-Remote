//! A computer's camera, for reading QR codes.

use super::Picture;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

/// Built for this system.
pub const AVAILABLE: bool = cfg!(any(windows, target_os = "linux"));

/// Looks through the camera until it sees a code. Every picture goes to
/// `show`, which answers whether to go on; `None` if it did not.
pub fn scan(show: impl Fn(&Picture) -> bool) -> Result<Option<String>, String> {
    let mut found = None;
    watch(&mut |picture| {
        if !show(&picture) {
            return false;
        }
        found = read_code(&picture);
        found.is_none()
    })?;
    Ok(found)
}

#[cfg(target_os = "linux")]
use linux::watch;
#[cfg(windows)]
use windows::watch;

#[cfg(not(any(windows, target_os = "linux")))]
fn watch(_see: &mut dyn FnMut(Picture) -> bool) -> Result<(), String> {
    Err("The camera cannot be used on this system yet.".into())
}

fn read_code(picture: &Picture) -> Option<String> {
    let (width, pixels) = (picture.width() as usize, picture.as_slice());
    let grey = |x: usize, y: usize| {
        let p = pixels[y * width + x];
        ((u32::from(p.r) * 77 + u32::from(p.g) * 150 + u32::from(p.b) * 29) >> 8) as u8
    };
    let mut image = rqrr::PreparedImage::prepare_from_greyscale(width, picture.height() as usize, grey);
    image.detect_grids().iter().find_map(|grid| grid.decode().ok()).map(|(_, text)| text)
}

#[cfg(test)]
mod tests {
    use qrcodegen::{QrCode, QrCodeEcc};
    use slint::Rgb8Pixel;

    use super::*;

    #[test]
    fn a_code_is_read_from_a_picture() {
        let text = "usbridge://connect?internal_host=192.168.1.101%3A8180&master_key=0123456789abcdef0123456789abcdef";
        let code = QrCode::encode_text(text, QrCodeEcc::Medium).unwrap();
        let mut picture = Picture::new(640, 480);
        for (i, pixel) in picture.make_mut_slice().iter_mut().enumerate() {
            let (x, y) = ((i % 640) as i32 - 120, (i / 640) as i32 - 60);
            let dark = x >= 0 && y >= 0 && code.get_module(x / 7, y / 7);
            *pixel = if dark { Rgb8Pixel::new(40, 30, 35) } else { Rgb8Pixel::new(200, 210, 190) };
        }
        assert_eq!(read_code(&picture).as_deref(), Some(text));
        assert_eq!(read_code(&Picture::new(640, 480)), None);
    }
}
