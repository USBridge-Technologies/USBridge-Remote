//! Reads QR codes: from the camera, which browsers give only to pages with
//! https, or else from a photo, which a phone takes at once.

use std::time::Duration;

use js_sys::{Object, Reflect};
use slint::Rgb8Pixel;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlVideoElement, ImageBitmap, MediaStream, MediaStreamConstraints, MediaStreamTrack};

use super::{super::{Picture, qr::read_code}, files};

/// A code does not move, and reading one takes a while.
const EACH: Duration = Duration::from_millis(150);
/// Enough for a code that fills a good part of the picture.
const CAMERA_SIDE: f64 = 640.0;
const PHOTO_SIDE: f64 = 1600.0;

/// Where pictures are drawn to read them.
struct Sheet {
    canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
}

impl Sheet {
    fn new() -> Result<Self, JsValue> {
        let page = web_sys::window().and_then(|w| w.document()).ok_or(JsValue::NULL)?;
        let canvas: HtmlCanvasElement = page.create_element("canvas")?.unchecked_into();
        let options = Object::new();
        Reflect::set(&options, &"willReadFrequently".into(), &true.into())?;
        let context = canvas.get_context_with_context_options("2d", &options)?.ok_or(JsValue::NULL)?.unchecked_into();
        Ok(Self { canvas, context })
    }

    /// `draw` gets the size it is to have here.
    fn picture(&self, (width, height): (f64, f64), largest: f64, draw: impl FnOnce(&CanvasRenderingContext2d, f64, f64) -> Result<(), JsValue>) -> Result<Picture, JsValue> {
        let scale = (largest / width.max(height)).min(1.0);
        let (width, height) = ((width * scale).round().max(1.0), (height * scale).round().max(1.0));
        if (self.canvas.width(), self.canvas.height()) != (width as u32, height as u32) {
            self.canvas.set_width(width as u32);
            self.canvas.set_height(height as u32);
        }
        draw(&self.context, width, height)?;
        let data = self.context.get_image_data(0.0, 0.0, width, height)?.data();
        let mut picture = Picture::new(width as u32, height as u32);
        for (pixel, rgba) in picture.make_mut_slice().iter_mut().zip(data.chunks_exact(4)) {
            *pixel = Rgb8Pixel::new(rgba[0], rgba[1], rgba[2]);
        }
        Ok(picture)
    }
}

/// The camera goes off with it.
struct Running(MediaStream);

impl Drop for Running {
    fn drop(&mut self) {
        for track in self.0.get_tracks() {
            track.unchecked_into::<MediaStreamTrack>().stop();
        }
    }
}

fn why(error: &JsValue) -> String {
    let name = Reflect::get(error, &"name".into()).ok().and_then(|n| n.as_string()).unwrap_or_default();
    match name.as_str() {
        "NotAllowedError" | "SecurityError" => "This page may not use the camera. Allow it in the browser, then try again.".into(),
        "NotFoundError" | "OverconstrainedError" => "No camera was found.".into(),
        "NotReadableError" => "The camera could not be used. Another app may be using it.".into(),
        _ => format!("The camera does not start: {}", super::text_of(error)),
    }
}

/// Looks until it sees a code. Every picture goes to `show`, which answers
/// whether to go on; `None` if it did not.
pub fn scan_qr(show: impl Fn(&Picture) -> bool + 'static) -> impl Future<Output = Result<Option<String>, String>> + Send {
    // The camera of a page without https; asked for now, as long as the click
    // that leads here counts.
    let camera = web_sys::window().filter(|w| w.is_secure_context()).and_then(|w| w.navigator().media_devices().ok());
    let photo = camera.is_none().then(|| files::pick("image/*", false));
    usbridge_rt::local(async move {
        match (camera, photo) {
            (Some(camera), _) => watch(&camera, show).await.map_err(|e| why(&e)),
            (None, Some(photo)) => {
                let photo = photo.await.into_iter().next().ok_or("Without https the browser gives no camera to a page. Choose a photo of the code instead.")?;
                let picture = read(&photo).await.map_err(|e| format!("The picture cannot be read: {}", super::text_of(&e)))?;
                show(&picture);
                read_code(&picture).map(Some).ok_or_else(|| "No QR code was found in the picture. Take it closer and straight.".into())
            }
            (None, None) => Ok(None),
        }
    })
}

async fn read(photo: &web_sys::File) -> Result<Picture, JsValue> {
    let window = web_sys::window().ok_or(JsValue::NULL)?;
    let image: ImageBitmap = JsFuture::from(window.create_image_bitmap_with_blob(photo)?).await?.unchecked_into();
    Sheet::new()?.picture((image.width().into(), image.height().into()), PHOTO_SIDE, |context, width, height| context.draw_image_with_image_bitmap_and_dw_and_dh(&image, 0.0, 0.0, width, height))
}

async fn watch(camera: &web_sys::MediaDevices, show: impl Fn(&Picture) -> bool) -> Result<Option<String>, JsValue> {
    let wanted = Object::new();
    // The one at the back of a phone.
    Reflect::set(&wanted, &"facingMode".into(), &"environment".into())?;
    let constraints = MediaStreamConstraints::new();
    constraints.set_video(&wanted);
    let stream = Running(JsFuture::from(camera.get_user_media_with_constraints(&constraints)?).await?.unchecked_into());
    let page = web_sys::window().and_then(|w| w.document()).ok_or(JsValue::NULL)?;
    let video: HtmlVideoElement = page.create_element("video")?.unchecked_into();
    video.set_muted(true);
    // Or an iPhone opens it over the whole page.
    video.set_attribute("playsinline", "")?;
    video.set_src_object(Some(&stream.0));
    JsFuture::from(video.play()?).await?;
    let sheet = Sheet::new()?;
    loop {
        let size = (f64::from(video.video_width()), f64::from(video.video_height()));
        if size.0 > 0.0 {
            let picture = sheet.picture(size, CAMERA_SIDE, |context, width, height| context.draw_image_with_html_video_element_and_dw_and_dh(&video, 0.0, 0.0, width, height))?;
            if !show(&picture) {
                return Ok(None);
            }
            if let Some(code) = read_code(&picture) {
                return Ok(Some(code));
            }
        }
        usbridge_rt::sleep(EACH).await;
    }
}
