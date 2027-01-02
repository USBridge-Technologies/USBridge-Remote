//! What every screen uses.

use std::rc::Rc;

use chrono::{DateTime, Local, Utc};
use slint::{Image, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString, VecModel};

use crate::ui::{Row, Sign};

pub(crate) fn list<T: Clone + 'static>(rows: impl IntoIterator<Item = T>) -> ModelRc<T> {
    Rc::new(VecModel::from_iter(rows)).into()
}

pub(super) fn when(time: i64) -> String {
    DateTime::<Utc>::from_timestamp(time, 0).map(|t| t.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

pub(super) fn row(key: &str, title: impl Into<SharedString>, note: impl Into<SharedString>, sign: Sign) -> Row {
    Row { key: key.into(), title: title.into(), note: note.into(), sign, ..Default::default() }
}

/// The code a camera reads, with the quiet edge around it.
pub fn qr(text: &str) -> Option<Image> {
    use qrcodegen::{QrCode, QrCodeEcc};
    let code = QrCode::encode_text(text, QrCodeEcc::Low).ok()?;
    let edge = 2;
    let side = code.size() + 2 * edge;
    let pixels: Vec<u8> = (0..side * side).flat_map(|i| [if code.get_module(i % side - edge, i / side - edge) { 0 } else { 255 }; 3]).collect();
    Some(Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(&pixels, side as u32, side as u32)))
}

pub(super) fn sentence(text: &str) -> SharedString {
    crate::app::sentence(text).into()
}
