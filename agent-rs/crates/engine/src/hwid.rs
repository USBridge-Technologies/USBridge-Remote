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
    use windows_sys::Win32::{Foundation::ERROR_SUCCESS, System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY, RegGetValueW}};
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, name) = (wide(r"SOFTWARE\Microsoft\Cryptography"), wide("MachineGuid"));
    let mut value = [0u16; 128];
    let mut size = size_of_val(&value) as u32;
    // SAFETY: both names end with zero, and `size` is the size of `value`.
    let result = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY, std::ptr::null_mut(), value.as_mut_ptr().cast(), &raw mut size) };
    let length = value.iter().position(|c| *c == 0)?;
    (result == ERROR_SUCCESS).then(|| ("windows-machine-guid", String::from_utf16_lossy(&value[..length])))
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
