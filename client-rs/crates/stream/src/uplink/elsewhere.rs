//! Systems without a capture yet.

use super::{Capture, CaptureError, Inputs, Sink, Source};

pub fn inputs() -> Inputs {
    Inputs::default()
}

pub fn start(_: &Source, _: Sink) -> Result<Capture, CaptureError> {
    Err(CaptureError::Failed("this system is not supported yet".into()))
}
