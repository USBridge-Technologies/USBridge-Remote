use usbridge_usbip::Device;

use crate::{Found, Problem};

pub fn list() -> Vec<Found> {
    Vec::new()
}

pub async fn claim(_: &str) -> Result<Device, Problem> {
    Err(Problem::NotAllowed)
}
