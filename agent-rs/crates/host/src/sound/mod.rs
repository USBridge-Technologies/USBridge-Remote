//! Where the sound of this computer goes. The streamer takes it from there.

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod platform;

use std::{io, sync::{Arc, Mutex, PoisonError}};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Output {
    pub id: String,
    pub name: String,
}

pub trait Sound: Send {
    fn outputs(&self) -> io::Result<Vec<Output>>;
    /// The one programs play on unless told otherwise.
    fn main(&self) -> io::Result<String>;
    fn set_main(&self, id: &str) -> io::Result<()>;
}

pub fn real() -> Box<dyn Sound> {
    Box::new(platform::System::default())
}

/// Speakers that are not there, for tests. The first is the main one.
#[derive(Clone, Default)]
pub struct Silence(pub Arc<Mutex<Vec<Output>>>);

impl Silence {
    pub fn with(names: &[&str]) -> Self {
        Self(Arc::new(Mutex::new(names.iter().map(|n| Output { id: format!("id-{n}"), name: (*n).into() }).collect())))
    }
}

impl Sound for Silence {
    fn outputs(&self) -> io::Result<Vec<Output>> {
        Ok(self.0.lock().unwrap_or_else(PoisonError::into_inner).clone())
    }

    fn main(&self) -> io::Result<String> {
        self.outputs()?.first().map(|o| o.id.clone()).ok_or(io::ErrorKind::NotFound.into())
    }

    fn set_main(&self, id: &str) -> io::Result<()> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = all.iter().position(|o| o.id == id).ok_or(io::ErrorKind::NotFound)?;
        all.swap(0, at);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks only.
    #[test]
    fn the_main_output_is_one_of_them() {
        let sound = real();
        if let (Ok(outputs), Ok(main)) = (sound.outputs(), sound.main()) {
            assert!(outputs.iter().any(|o| o.id == main), "{main} is not in {outputs:?}");
        }
    }
}
