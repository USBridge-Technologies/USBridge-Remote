//! AirDrop and Handoff have a Wi-Fi network of their own on macOS, `awdl0`.
//! The adapter visits its channel many times a second, and a stream stutters.
//! The client and the agent share one rule, so the user is asked only once.
#![cfg(target_os = "macos")]

use std::{io, process::Command};

const RULE_FILE: &str = "/etc/sudoers.d/usbridge-awdl";
const IFCONFIG: &str = "/sbin/ifconfig";
/// `$1` is the rule. A mistake in such a file would lock everybody out.
const ALLOW: &str = r#"set -e; f=$(mktemp); printf '%s\n' "$1" >"$f"; visudo -cf "$f"; install -m 0440 -o root -g wheel "$f" "$2"; rm -f "$f""#;
const ASK: &str = "on run {what, rule, target}\ndo shell script \"/bin/sh -c \" & quoted form of what & \" sh \" & quoted form of rule & \" \" & quoted form of target with administrator privileges with prompt \"USBridge wants to switch the network of AirDrop off during a stream. It asks only this once.\"\nend run";

fn run(command: &mut Command) -> io::Result<String> {
    let done = command.output()?;
    if done.status.success() { Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned()) } else { Err(io::Error::other(String::from_utf8_lossy(&done.stderr).trim().to_owned())) }
}

fn sudo(args: &[&str]) -> io::Result<()> {
    run(Command::new("sudo").arg("-n").args(args)).map(drop)
}

/// This Mac has such a network.
pub fn is_there() -> bool {
    run(Command::new(IFCONFIG).arg("awdl0")).is_ok()
}

/// An administrator has let it be switched.
pub fn is_allowed() -> bool {
    ["down", "up"].iter().all(|to| sudo(&["-l", IFCONFIG, "awdl0", to]).is_ok())
}

/// Asks for the administrator's password, once.
pub fn allow() -> io::Result<()> {
    if is_allowed() {
        return Ok(());
    }
    let user = run(Command::new("id").arg("-un"))?;
    let rule = format!("{user} ALL=(root) NOPASSWD: {IFCONFIG} awdl0 down, {IFCONFIG} awdl0 up");
    run(Command::new("osascript").args(["-e", ASK, ALLOW, &rule, RULE_FILE]))?;
    if is_allowed() { Ok(()) } else { Err(io::Error::other("the rule does not work")) }
}

/// macOS itself switches it on again from time to time.
pub fn switch(off: bool) -> io::Result<()> {
    sudo(&[IFCONFIG, "awdl0", if off { "down" } else { "up" }])
}
