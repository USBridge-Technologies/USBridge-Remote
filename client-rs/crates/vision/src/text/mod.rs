//! Text on a picture. How it is read depends on the system: Apple's own reader
//! is faster and surer than the models, and there is nothing to download.

#[cfg(target_vendor = "apple")]
mod apple;
// Its tests run everywhere.
#[cfg(any(not(target_vendor = "apple"), test))]
#[cfg_attr(target_vendor = "apple", allow(dead_code))]
mod paddle;

use crate::{Area, Error, Files, Picture, Text};

pub(crate) trait Reader: Send + Sync {
    /// Whether a whole screen takes less than a second.
    fn is_quick(&self) -> bool;

    /// The lines that are `wanted`, by where they are. `placed` may get them
    /// before they are read, if that takes long.
    fn read(&self, picture: &Picture, wanted: &dyn Fn(&Area) -> bool, placed: &mut dyn FnMut(Vec<Text>)) -> Result<Vec<Text>, Error>;
}

#[cfg(target_vendor = "apple")]
pub(crate) fn reader(_files: &Files) -> Result<Box<dyn Reader>, Error> {
    Ok(Box::new(apple::Vision))
}

#[cfg(not(target_vendor = "apple"))]
pub(crate) fn reader(files: &Files) -> Result<Box<dyn Reader>, Error> {
    Ok(Box::new(paddle::Paddle::load(files)?))
}
