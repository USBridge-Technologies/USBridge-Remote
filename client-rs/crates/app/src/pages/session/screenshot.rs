//! A picture of the machine, saved as a file.

use std::{sync::Arc, time::Duration};

use slint::ComponentHandle;
use usbridge_core::settings::Nudge;
use usbridge_rt::spawn_blocking;
use usbridge_stream::next_frame;

use crate::{app::App, pages::{export, on}, ui::{AppWindow, Session}};

/// A still screen sends no frames.
const FRAME: Duration = Duration::from_millis(1500);

fn png(frame: &usbridge_stream::Sample) -> Result<Vec<u8>, png::EncodingError> {
    // What is behind the picture is of no interest.
    let pixels: Vec<u8> = frame.pixels.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, frame.width as u32, frame.height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header()?.write_image_data(&pixels)?;
    Ok(file)
}

fn take_screenshot(app: &Arc<App>) {
    let Some(media) = app.remote.media() else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let next = || async { spawn_blocking(|| next_frame(FRAME)).await.ok().flatten() };
        let mut frame = next().await;
        if frame.is_none() {
            // Something has to move there.
            media.nudge(Nudge::Mouse).await;
            frame = next().await;
        }
        drop(media);
        match frame.map(|f| png(&f)) {
            Some(Ok(file)) => export(&app, "usbridge-screenshot", "png", file),
            Some(Err(error)) => app.notify(format!("Could not save: {error}")),
            None => app.notify("The machine sent no picture."),
        }
    });
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_take_screenshot, |app, _w| take_screenshot(app));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screenshot_has_the_colours_of_the_frame() {
        let frame = usbridge_stream::Sample { pixels: vec![1, 2, 3, 0, 4, 5, 6, 0], width: 2, height: 1 };
        let file = png(&frame).unwrap();
        let mut reader = png::Decoder::new(file.as_slice()).read_info().unwrap();
        let mut pixels = vec![0; 6];
        reader.next_frame(&mut pixels).unwrap();
        assert_eq!(pixels, [1, 2, 3, 4, 5, 6]);
    }
}
