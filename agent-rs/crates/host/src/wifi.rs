//! macOS: AirDrop and Handoff have a Wi-Fi network of their own. The adapter
//! visits it many times a second, and a stream stutters.

use std::io;

pub const IS_THERE: bool = cfg!(target_os = "macos");

#[cfg(target_os = "macos")]
mod system {
    use std::process::Command;

    use super::*;

    const RULE_FILE: &str = "/etc/sudoers.d/usbridge-awdl";
    const IFCONFIG: &str = "/sbin/ifconfig";
    /// `$1` is the rule. A mistake in such a file would lock everybody out.
    const ALLOW: &str = r#"set -e; f=$(mktemp); printf '%s\n' "$1" >"$f"; visudo -cf "$f"; install -m 0440 -o root -g wheel "$f" "$2"; rm -f "$f""#;
    const ASK: &str = "on run {what, rule, target}\ndo shell script \"/bin/sh -c \" & quoted form of what & \" sh \" & quoted form of rule & \" \" & quoted form of target with administrator privileges with prompt \"USBridge wants to switch the network of AirDrop off during a stream. It asks only this once.\"\nend run";

    fn sudo(args: &[&str]) -> io::Result<()> {
        let done = Command::new("sudo").arg("-n").args(args).output()?;
        if done.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&done.stderr).trim().to_owned())) }
    }

    fn is_allowed() -> bool {
        ["down", "up"].iter().all(|to| sudo(&["-l", IFCONFIG, "awdl0", to]).is_ok())
    }

    pub fn allow() -> io::Result<()> {
        if is_allowed() {
            return Ok(());
        }
        let user = Command::new("id").arg("-un").output()?;
        let user = String::from_utf8_lossy(&user.stdout).trim().to_owned();
        let rule = format!("{user} ALL=(root) NOPASSWD: {IFCONFIG} awdl0 down, {IFCONFIG} awdl0 up");
        let done = Command::new("osascript").args(["-e", ASK, ALLOW, &rule, RULE_FILE]).output()?;
        if done.status.success() && is_allowed() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&done.stderr).trim().to_owned())) }
    }

    pub fn switch(off: bool) -> io::Result<()> {
        sudo(&[IFCONFIG, "awdl0", if off { "down" } else { "up" }])
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::*;

    pub fn allow() -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn switch(_: bool) -> io::Result<()> {
        Ok(())
    }
}

/// Asks for the administrator's password, once.
pub fn allow() -> io::Result<()> {
    system::allow()
}

/// macOS itself switches it on again from time to time.
pub fn switch(off: bool) -> io::Result<()> {
    system::switch(off)
}
