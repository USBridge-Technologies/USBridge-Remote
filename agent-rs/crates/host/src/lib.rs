//! What the agent does to the computer it runs on, and what it sees there.
//! Nothing here knows of clients, guests or the network.

pub mod about;
#[cfg(windows)]
pub mod administrator;
pub mod allowed;
pub mod awake;
pub mod firewall;
pub mod input;
pub mod launcher;
pub mod load;
#[cfg(windows)]
mod pixels;
#[cfg(target_os = "linux")]
pub mod polkit;
pub mod screens;
pub mod sound;
pub mod stats;
pub mod usbip;
pub mod wifi;

#[cfg(target_os = "linux")]
fn in_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|folder| folder.join(program).is_file()))
}
