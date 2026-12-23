//! Tells this computer from others, for licenses and invitations. The same
//! as the Go agent's: a license follows the computer from one to the other.

use std::sync::LazyLock;

use sha2::{Digest, Sha256};

/// 64 hex digits, or nothing where the system has no identity.
pub fn get() -> &'static str {
    static ID: LazyLock<String> = LazyLock::new(|| match raw() {
        Some((source, id)) if !id.trim().is_empty() => hash(source, id.trim()),
        _ => {
            tracing::warn!(target: "engine", "this computer has no identity: no license or invitation can be tied to it");
            String::new()
        }
    });
    &ID
}

/// Other programs know the system's own identity, so it is not given away.
fn hash(source: &str, id: &str) -> String {
    hex::encode(Sha256::digest(format!("usbhw1:{source}:{id}")))
}

#[cfg(windows)]
fn raw() -> Option<(&'static str, String)> {
    Some(("windows-machine-guid", usbridge_agent_host::about::system::registry(r"SOFTWARE\Microsoft\Cryptography", "MachineGuid")?))
}

#[cfg(target_os = "macos")]
fn raw() -> Option<(&'static str, String)> {
    let output = std::process::Command::new("ioreg").args(["-rd1", "-c", "IOPlatformExpertDevice"]).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().find(|l| l.trim().starts_with("\"IOPlatformUUID\""))?;
    Some(("macos-platform-uuid", line.split_once('=')?.1.trim().trim_matches('"').to_owned()))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn raw() -> Option<(&'static str, String)> {
    let files = ["/etc/machine-id", "/var/lib/dbus/machine-id"];
    files.iter().find_map(|f| std::fs::read_to_string(f).ok().filter(|id| !id.trim().is_empty())).map(|id| ("linux-machine-id", id))
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_is_a_hash_that_stays() {
        // Computed with sha256sum.
        assert_eq!(super::hash("linux-machine-id", "abc"), "82288cc4f1a3d37699cfaae48c5802268e9df90c325937937c228bc6eafbd5e6");
        assert!(super::get().is_empty() || super::get().len() == 64);
    }
}
