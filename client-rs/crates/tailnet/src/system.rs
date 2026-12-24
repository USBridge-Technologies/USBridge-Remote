//! The Tailscale app of the system itself.

use std::{ffi::OsStr, net::{Ipv4Addr, SocketAddr, UdpSocket}, process::{Command, Stdio}};

/// Where its command is when it is not on the path.
const PROGRAMS: &[&str] = if cfg!(windows) {
    &["tailscale.exe", r"C:\Program Files\Tailscale\tailscale.exe"]
} else if cfg!(target_os = "macos") {
    &["tailscale", "/Applications/Tailscale.app/Contents/MacOS/Tailscale", "/usr/local/bin/tailscale", "/opt/homebrew/bin/tailscale"]
} else if cfg!(target_os = "linux") {
    &["tailscale", "/usr/bin/tailscale"]
} else {
    // Phones do not run other apps' programs.
    &[]
};

/// Whether the system itself is on a tailnet. Tailnet addresses then work
/// like any other, and the app's node is not needed.
pub fn system_is_on_tailnet() -> bool {
    // Connecting a UDP socket sends nothing; it asks the system for a route.
    let source = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).and_then(|s| {
        s.connect((Ipv4Addr::new(100, 100, 100, 100), 53))?;
        s.local_addr()
    });
    matches!(source, Ok(SocketAddr::V4(a)) if is_tailnet(*a.ip()))
}

/// Who the system is signed in as. Runs a program, so not for the UI's thread.
pub fn system_login() -> Option<String> {
    PROGRAMS.iter().find_map(|program| {
        let output = quiet(program).args(["status", "--json", "--peers=false"]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        login(&output.stdout)
    })
}

fn quiet(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    command
}

fn login(status: &[u8]) -> Option<String> {
    let status: serde_json::Value = serde_json::from_slice(status).ok()?;
    let user = status["Self"]["UserID"].as_i64()?.to_string();
    status["User"][user]["LoginName"].as_str().filter(|l| !l.is_empty()).map(Into::into)
}

/// 100.64.0.0/10.
fn is_tailnet(ip: Ipv4Addr) -> bool {
    ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailnet_range() {
        let on = |a, b| is_tailnet(Ipv4Addr::new(a, b, 0, 1));
        assert!(on(100, 64) && on(100, 127));
        assert!(!on(100, 63) && !on(100, 128) && !on(10, 64));
    }

    #[test]
    fn the_login_of_this_machine() {
        let status = br#"{"Self":{"UserID":7},"User":{"3":{"LoginName":"b@c.d"},"7":{"LoginName":"a@b.c"}}}"#;
        assert_eq!(login(status).as_deref(), Some("a@b.c"));
        assert_eq!(login(br#"{"BackendState":"NoState","Self":{"UserID":0},"User":null}"#), None);
    }
}
