//! Text on a picture. How it is read depends on the system: the readers of
//! Apple and of Windows are faster and surer than the models, and there is
//! nothing to download.

#[cfg(target_vendor = "apple")]
mod apple;
// Its tests run everywhere.
#[cfg(any(not(target_vendor = "apple"), test))]
#[cfg_attr(target_vendor = "apple", allow(dead_code))]
mod paddle;
#[cfg(windows)]
mod windows;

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
    #[cfg(windows)]
    if let Some(reader) = windows::Windows::find() {
        return Ok(Box::new(reader));
    }
    Ok(Box::new(paddle::Paddle::load(files)?))
}

/// Whether the system reads, so that the models for it are not needed. Some
/// editions of Windows come without.
pub(crate) fn has_own() -> bool {
    #[cfg(windows)]
    {
        /// Asked for each time the note is shown.
        static HAS: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| windows::Windows::find().is_some());
        *HAS
    }
    #[cfg(not(windows))]
    {
        cfg!(target_vendor = "apple")
    }
}
