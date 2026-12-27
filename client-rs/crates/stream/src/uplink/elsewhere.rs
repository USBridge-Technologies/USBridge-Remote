//! Systems with no more than a camera to capture yet.

use super::{Capture, CaptureError, Inputs, Sink, Source};

pub fn inputs() -> Inputs {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    return Inputs { cameras: super::camera::inputs(), ..Inputs::default() };
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    Inputs::default()
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), expect(unused_variables, reason = "nothing to capture with yet"))]
pub fn start(source: &Source, send: Sink) -> Result<Capture, CaptureError> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    if let Source::Camera(id) = source {
        return super::camera::start(id.clone(), send);
    }
    Err(CaptureError::Failed("this system is not supported yet".into()))
}
