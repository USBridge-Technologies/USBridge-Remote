//! What the agent does to the computer it runs on, and what it sees there.
//! Nothing here knows of clients, guests or the network.

pub mod about;
#[cfg(windows)]
pub mod administrator;
pub mod allowed;
pub mod autostart;
pub mod awake;
pub mod firewall;
pub mod input;
pub mod kwin;
pub mod launcher;
pub mod load;
#[cfg(windows)]
mod pixels;
#[cfg(target_os = "linux")]
pub mod polkit;
pub mod screens;
pub mod service;
pub mod sound;
pub mod stats;
pub mod usbip;
pub mod wifi;
pub mod window_lock;
#[cfg(target_os = "linux")]
pub mod x11;

#[cfg(target_os = "linux")]
fn in_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|folder| folder.join(program).is_file()))
}

/// What a program prints, or nothing if it cannot be run.
#[cfg(target_os = "macos")]
fn printed(program: &str, args: &[&str]) -> String {
    std::process::Command::new(program).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}
