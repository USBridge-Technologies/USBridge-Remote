//! What a system wants its user to allow before a program may watch the
//! screen and press keys. Windows asks for none of it.

use std::io;

#[cfg(target_os = "linux")]
mod system {
    use std::fs::{self, OpenOptions};

    use super::*;
    use crate::polkit::as_root;

    const RULE_FILE: &str = "/etc/udev/rules.d/99-usbridge-input.rules";
    const MODULE_FILE: &str = "/etc/modules-load.d/usbridge-uinput.conf";
    /// For a group only: whoever may use it can type as anybody.
    const RULE: &str = "KERNEL==\"uinput\", SUBSYSTEM==\"misc\", GROUP=\"usbridge-input\", MODE=\"0660\", TAG+=\"uaccess\"\n";
    const MODULE: &str = "uinput\n";
    /// `$1` is the user, `$2` the file for the rule and `$3` for the module.
    /// It works at once, and after the next start, too.
    const ALLOW: &str = r#"set -e
getent group usbridge-input >/dev/null || groupadd usbridge-input
usermod -aG usbridge-input "$1"
cat >"$2"
chmod 0644 "$2"
echo uinput >"$3"
chmod 0644 "$3"
modprobe uinput
chgrp usbridge-input /dev/uinput
chmod 0660 /dev/uinput
udevadm control --reload-rules
udevadm trigger --subsystem-match=misc
if command -v setfacl >/dev/null 2>&1; then setfacl -m "u:$1:rw-" /dev/uinput; fi"#;

    pub fn input() -> bool {
        let is = |file: &str, text: &str| fs::read_to_string(file).is_ok_and(|t| t == text);
        OpenOptions::new().write(true).open("/dev/uinput").is_ok() && is(RULE_FILE, RULE) && is(MODULE_FILE, MODULE)
    }

    pub fn ask_for_input() -> io::Result<()> {
        as_root(ALLOW, &[&crate::polkit::user()?, RULE_FILE, MODULE_FILE], RULE)?;
        // The rule may need a moment.
        for _ in 0..10 {
            if input() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        Err(io::Error::other("it is allowed now, but counts only after you log out and in again"))
    }

    /// The streamer asks for it itself, in the words of the desktop.
    pub fn screen() -> bool {
        true
    }

    pub fn ask_for_screen() -> io::Result<()> {
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::process::Command;

    use objc2_foundation::{NSDictionary, NSNumber, NSString};

    use super::*;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrusted() -> u8;
        fn AXIsProcessTrustedWithOptions(options: &NSDictionary<NSString, NSNumber>) -> u8;
        fn CGPreflightScreenCaptureAccess() -> bool;
        fn CGRequestScreenCaptureAccess() -> bool;
    }

    /// macOS asks only once. After that the user has to find the switch.
    fn show(page: &str) -> io::Result<()> {
        Command::new("open").arg(format!("x-apple.systempreferences:com.apple.preference.security?{page}")).status().map(drop)
    }

    pub fn input() -> bool {
        // SAFETY: only asks.
        unsafe { AXIsProcessTrusted() != 0 }
    }

    pub fn ask_for_input() -> io::Result<()> {
        // The value of kAXTrustedCheckOptionPrompt.
        let options = NSDictionary::from_slices(&[&*NSString::from_str("AXTrustedCheckOptionPrompt")], &[&*NSNumber::new_bool(true)]);
        // SAFETY: the dictionary is what the system expects, and lives on.
        if unsafe { AXIsProcessTrustedWithOptions(&options) } == 0 { show("Privacy_Accessibility") } else { Ok(()) }
    }

    pub fn screen() -> bool {
        // SAFETY: only asks.
        unsafe { CGPreflightScreenCaptureAccess() }
    }

    pub fn ask_for_screen() -> io::Result<()> {
        // SAFETY: takes nothing.
        if unsafe { CGRequestScreenCaptureAccess() } { Ok(()) } else { show("Privacy_ScreenCapture") }
    }
}

#[cfg(windows)]
mod system {
    use super::*;

    pub fn input() -> bool {
        true
    }

    pub fn ask_for_input() -> io::Result<()> {
        Ok(())
    }

    pub fn screen() -> bool {
        true
    }

    pub fn ask_for_screen() -> io::Result<()> {
        Ok(())
    }
}

/// The mouse and the keyboard.
pub fn input() -> bool {
    system::input()
}

/// Asks the user. Takes as long as they do.
pub fn ask_for_input() -> io::Result<()> {
    if input() { Ok(()) } else { system::ask_for_input() }
}

pub fn screen() -> bool {
    system::screen()
}

pub fn ask_for_screen() -> io::Result<()> {
    if screen() { Ok(()) } else { system::ask_for_screen() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looking_asks_for_nothing() {
        assert_eq!((input(), screen()), (input(), screen()));
        assert!(screen() || cfg!(target_os = "macos"));
    }
}
