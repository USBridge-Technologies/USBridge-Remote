//! The network of AirDrop, which only macOS has.

pub const IS_THERE: bool = cfg!(target_os = "macos");

#[cfg(target_os = "macos")]
pub use usbridge_awdl::{allow, switch};

#[cfg(not(target_os = "macos"))]
pub fn allow() -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(not(target_os = "macos"))]
pub fn switch(_: bool) -> std::io::Result<()> {
    Ok(())
}
