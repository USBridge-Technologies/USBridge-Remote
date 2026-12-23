//! What the system needs to take USB devices that are plugged in elsewhere.

use std::{io, path::PathBuf};

/// macOS has no such driver: there it takes a USBridge dongle.
pub const IS_POSSIBLE: bool = cfg!(any(windows, target_os = "linux"));

#[cfg(windows)]
mod system {
    use std::{os::windows::process::CommandExt, process::Command, ptr};

    use windows_sys::Win32::{Foundation::ERROR_SUCCESS, System::{Registry::{HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, RegCloseKey, RegOpenKeyExW}, Threading::CREATE_NO_WINDOW}};

    use super::*;

    fn has_service(name: &str) -> bool {
        let key: Vec<u16> = format!(r"SYSTEM\CurrentControlSet\Services\{name}").encode_utf16().chain([0]).collect();
        let mut handle = ptr::null_mut();
        // SAFETY: the name ends with zero, and what was opened is closed.
        unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, key.as_ptr(), 0, KEY_QUERY_VALUE, &raw mut handle) == ERROR_SUCCESS && RegCloseKey(handle) == ERROR_SUCCESS }
    }

    pub fn has_driver() -> bool {
        has_service("usbip2_ude") && has_service("usbip2_filter")
    }

    pub fn may_attach() -> bool {
        true
    }

    pub fn allow_attach() -> io::Result<()> {
        Ok(())
    }

    pub fn install_driver(folders: &[PathBuf]) -> io::Result<()> {
        let is_setup = |path: &PathBuf| {
            let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            name.starts_with("usbip") && name.ends_with(".exe")
        };
        let setup = folders.iter().filter_map(|f| f.read_dir().ok()).flatten().flatten().map(|e| e.path()).find(is_setup);
        let setup = setup.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the setup of the USB driver did not come with this agent"))?;
        // Windows asks the user; the setup asks the rest.
        let script = "$ErrorActionPreference='Stop'; exit (Start-Process -FilePath $env:USBRIDGE_SETUP -Verb RunAs -Wait -PassThru).ExitCode";
        let done = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", script]).env("USBRIDGE_SETUP", setup).creation_flags(CREATE_NO_WINDOW).output()?;
        if done.status.success() || has_driver() { Ok(()) } else { Err(io::Error::other("the setup of the USB driver was cancelled or failed")) }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::path::Path;

    use super::*;
    use crate::{in_path, polkit::{Rule, as_root}};

    /// The same one the Go agent installs, so that nobody is asked twice.
    const RULE: Rule = Rule { group: "usbridge-usbip", file: "/etc/polkit-1/rules.d/49-usbridge-usbip.rules", text: include_str!("usbip.rules") };

    const PACKAGES: [(&str, &str); 6] = [
        ("apt-get", "export DEBIAN_FRONTEND=noninteractive; apt-get install -y usbip || { apt-get update -qq; apt-get install -y usbip; }"),
        ("dnf", "dnf install -y usbip"),
        ("yum", "yum install -y usbip"),
        ("pacman", "pacman -S --needed --noconfirm usbip || pacman -Sy --needed --noconfirm usbip"),
        ("zypper", "zypper --non-interactive install usbip"),
        ("apk", "apk add --no-cache usbip-utils"),
    ];

    pub fn has_driver() -> bool {
        in_path("usbip") && Path::new("/sys/bus/platform/drivers/vhci_hcd").exists()
    }

    pub fn may_attach() -> bool {
        RULE.holds()
    }

    pub fn allow_attach() -> io::Result<()> {
        RULE.install()
    }

    pub fn install_driver(_: &[PathBuf]) -> io::Result<()> {
        let install = PACKAGES.iter().find(|(program, _)| in_path(program)).map(|(_, script)| *script);
        let install = install.ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "install the package usbip yourself: this system's package manager is not known"))?;
        as_root(&format!("({install}) && modprobe vhci-hcd && echo vhci-hcd > /etc/modules-load.d/usbridge-vhci-hcd.conf"), &[], "")
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;

    pub fn has_driver() -> bool {
        false
    }

    pub fn may_attach() -> bool {
        true
    }

    pub fn allow_attach() -> io::Result<()> {
        Ok(())
    }

    pub fn install_driver(_: &[PathBuf]) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "macOS takes devices only through the USBridge dongle"))
    }
}

pub fn has_driver() -> bool {
    system::has_driver()
}

/// Whether plugging in works without a password.
pub fn may_attach() -> bool {
    system::may_attach()
}

/// Asks the user for it. Takes as long as they do.
pub fn allow_attach() -> io::Result<()> {
    system::allow_attach()
}

/// The same. On Windows the setup is in one of these folders.
pub fn install_driver(folders: &[PathBuf]) -> io::Result<()> {
    system::install_driver(folders)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looking_changes_nothing() {
        assert_eq!(has_driver(), has_driver());
        assert!(may_attach() || cfg!(target_os = "linux"));
    }

    #[cfg(windows)]
    #[test]
    fn a_missing_setup_is_said() {
        let folder = std::env::temp_dir().join("usbridge-no-such-folder");
        assert_eq!(install_driver(&[folder]).unwrap_err().kind(), io::ErrorKind::NotFound);
    }
}
