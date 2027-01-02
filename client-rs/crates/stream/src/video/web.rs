//! Elements of the page over the app's own canvas: the picture, the marks and
//! the note. The mouse goes through them to the app.

use std::{cell::{Cell, RefCell}, fmt::Write};

use send_wrapper::SendWrapper;
use wasm_bindgen::{Clamped, JsCast};
use web_sys::{CanvasRenderingContext2d, Document, HtmlCanvasElement, HtmlElement, ImageData};

use super::{Api, Hole, Input, NOTE_SIZE, Rect, Stats, VideoBackend};
use crate::web::{Line, SHOWN, Sample, Surface, load, with};

const WHOLE: &str = "position:absolute;left:0;top:0;width:100%;height:100%;";

pub(crate) fn document() -> Document {
    web_sys::window().and_then(|w| w.document()).expect("this runs in a page")
}

/// Browsers only decode what their canvas shows without HDR.
pub fn hdr_supported() -> bool {
    false
}

fn element(name: &str, style: &str) -> Option<HtmlElement> {
    let made: HtmlElement = document().create_element(name).ok()?.unchecked_into();
    made.style().set_css_text(style);
    Some(made)
}

fn context(canvas: &HtmlCanvasElement) -> Option<CanvasRenderingContext2d> {
    canvas.get_context("2d").ok()??.dyn_into().ok()
}

/// Shows RGBA pixels on a canvas, or hides it.
fn paint(canvas: &HtmlCanvasElement, picture: Option<(&[u8], u32, u32)>) {
    let drawn = picture.and_then(|(pixels, width, height)| {
        canvas.set_width(width);
        canvas.set_height(height);
        let data = ImageData::new_with_u8_clamped_array_and_sh(Clamped(pixels), width, height).ok()?;
        context(canvas)?.put_image_data(&data, 0.0, 0.0).ok()
    });
    let _ = canvas.style().set_property("display", if drawn.is_some() { "block" } else { "none" });
}

/// What is left of a picture with holes: the whole, and each hole once more,
/// so that it counts as outside.
fn outline(width: f64, height: f64, holes: &[Hole], scale: f64) -> String {
    let mut path = format!("path(evenodd,\"M0 0H{width}V{height}H0Z");
    for hole in holes {
        let at = |v: i32| f64::from(v) / scale;
        let Rect { x, y, width, height } = hole.area;
        let (x, y, w, h) = (at(x), at(y), at(width), at(height));
        let r = at(hole.radius).min(w / 2.0).min(h / 2.0).max(0.0);
        let (across, down) = (w - 2.0 * r, h - 2.0 * r);
        let _ = write!(path, "M{} {y}h{across}a{r} {r} 0 0 1 {r} {r}v{down}a{r} {r} 0 0 1 -{r} {r}h-{across}a{r} {r} 0 0 1 -{r} -{r}v-{down}a{r} {r} 0 0 1 {r} -{r}z", x + r);
    }
    path.push_str("\")");
    path
}

struct Inner {
    frame: HtmlElement,
    surface: Surface,
    marks: HtmlCanvasElement,
    note: HtmlCanvasElement,
    area: Cell<Rect>,
    /// Physical pixels in one of the page's.
    scale: Cell<f32>,
    holes: RefCell<Vec<Hole>>,
    line: RefCell<Option<Line>>,
}

impl Inner {
    fn lay_out(&self) {
        let (area, scale) = (self.area.get(), f64::from(self.scale.get()));
        let at = |v: i32| f64::from(v) / scale;
        let style = self.frame.style();
        for (name, value) in [("left", area.x), ("top", area.y), ("width", area.width), ("height", area.height)] {
            let _ = style.set_property(name, &format!("{}px", at(value)));
        }
        let holes = self.holes.borrow();
        let clip = if holes.is_empty() { "none".into() } else { outline(at(area.width), at(area.height), &holes, scale) };
        let _ = style.set_property("clip-path", &clip);
    }
}

pub struct Overlay(SendWrapper<Inner>);

impl Overlay {
    pub fn new(_parent: usize, area: Rect, _vsync: bool) -> Option<Self> {
        load();
        let frame = element("div", "position:fixed;overflow:hidden;pointer-events:none;z-index:1;visibility:hidden;background:#000")?;
        let video = element("video", WHOLE)?;
        let _ = video.set_attribute("muted", "");
        frame.append_child(&video).ok()?;
        document().body()?.append_child(&frame).ok()?;
        let surface = with(|player| player.surface(&video))?;
        let marks: HtmlCanvasElement = element("canvas", &format!("{WHOLE}display:none"))?.unchecked_into();
        let note: HtmlCanvasElement = element("canvas", "position:absolute;right:0;bottom:0;display:none")?.unchecked_into();
        frame.append_child(&marks).ok()?;
        frame.append_child(&note).ok()?;
        SHOWN.set(Some(surface.clone()));
        let inner = Inner { frame, surface, marks, note, area: Cell::new(area), scale: Cell::new(1.0), holes: RefCell::default(), line: RefCell::default() };
        inner.lay_out();
        Some(Self(SendWrapper::new(inner)))
    }

    pub(crate) fn surface(&self) -> &Surface {
        &self.0.surface
    }

    /// The stream that is drawn here.
    pub(crate) fn follow(&self, line: Line) {
        self.0.line.replace(Some(line));
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.frame.remove();
        SHOWN.with_borrow_mut(|shown| shown.take_if(|s| **s == *self.surface));
    }
}

impl VideoBackend for Overlay {
    fn api(&self) -> Option<Api> {
        Some(Api::Browser)
    }

    fn gpu(&self) -> String {
        String::new()
    }

    fn place(&self, area: Rect) {
        self.0.area.set(area);
        self.0.lay_out();
    }

    fn set_scale(&self, scale: f32) {
        if self.0.scale.replace(scale) != scale {
            self.0.lay_out();
        }
    }

    fn set_visible(&self, visible: bool) {
        let _ = self.0.frame.style().set_property("visibility", if visible { "visible" } else { "hidden" });
    }

    /// The pointer is the app's.
    fn set_cursor_visible(&self, _visible: bool) {}

    fn set_holes(&self, holes: &[Hole]) {
        if *self.0.holes.borrow() != holes {
            self.0.holes.replace(holes.to_vec());
            self.0.lay_out();
        }
    }

    fn raise(&self) {}

    /// The browser shows frames as they come.
    fn set_smoothing(&self, _on: bool) {}

    fn stats(&self) -> Stats {
        let surface = &self.0.surface;
        let rendered = surface.quality().frames() as u64;
        let line = self.0.line.borrow();
        let figures = line.as_ref().map(Line::stats);
        let decode_ms = figures.as_ref().filter(|f| f.decoded() > 0.0).map(|f| (f.decode_ms() / f.decoded()) as f32);
        Stats { rendered, submitted: figures.map_or(0, |f| f.decoded() as u64), size: (surface.video_width(), surface.video_height()), max_gap_ms: 0.0, decode_ms }
    }

    fn takes_pointer(&self) -> bool {
        false
    }

    fn next_input(&self) -> Option<Input> {
        None
    }

    fn set_note(&self, note: Option<&[u8]>, scale: f32) {
        let (width, height) = NOTE_SIZE;
        paint(&self.0.note, note.map(|pixels| (pixels, width, height)));
        let _ = self.0.note.style().set_property("width", &format!("{}px", width as f32 * scale / self.0.scale.get()));
    }

    fn set_marks(&self, marks: Option<(&[u8], u32, u32)>) {
        paint(&self.0.marks, marks);
    }

    fn show(&self, _rgba: &mut [u8], _width: u32, _height: u32) -> bool {
        false
    }
}

/// A copy of the picture that is shown.
pub(crate) fn picture() -> Option<Sample> {
    let surface = SHOWN.with_borrow(Clone::clone)?;
    let (width, height) = (surface.video_width(), surface.video_height());
    if width == 0 || height == 0 {
        return None;
    }
    let canvas: HtmlCanvasElement = document().create_element("canvas").ok()?.unchecked_into();
    canvas.set_width(width);
    canvas.set_height(height);
    let context = context(&canvas)?;
    // A canvas or a video, whichever the player made.
    context.draw_image_with_html_canvas_element(surface.unchecked_ref(), 0.0, 0.0).ok()?;
    let pixels = context.get_image_data(0.0, 0.0, width.into(), height.into()).ok()?.data().0;
    Some(Sample { pixels, width: width as usize, height: height as usize })
}
