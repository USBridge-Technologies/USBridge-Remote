//! What this device is called, so that its owner knows it in a list.

/// Empty where the system does not tell.
pub fn name() -> String {
    let name = system::name();
    let name = name.trim();
    name.strip_suffix(".local").unwrap_or(name).to_owned()
}

#[cfg(all(unix, not(any(target_os = "android", target_os = "ios"))))]
mod system {
    pub fn name() -> String {
        let mut name = [0u8; 256];
        // SAFETY: the last byte stays zero.
        let known = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) } == 0;
        if known { super::text(&name) } else { String::new() }
    }
}

#[cfg(target_os = "android")]
mod system {
    /// The maker and the model, such as "samsung SM-S931B".
    pub fn name() -> String {
        let property = |key: &std::ffi::CStr| {
            let mut value = [0u8; libc::PROP_VALUE_MAX as usize + 1];
            // SAFETY: the system writes at most `PROP_VALUE_MAX` bytes.
            unsafe { libc::__system_property_get(key.as_ptr(), value.as_mut_ptr().cast()) };
            super::text(&value)
        };
        format!("{} {}", property(c"ro.product.manufacturer"), property(c"ro.product.model"))
    }
}

/// An app may not read the name its user gave; the model is such as "iPhone10,4".
#[cfg(target_os = "ios")]
mod system {
    pub fn name() -> String {
        let mut model = [0u8; 64];
        let mut size = model.len() - 1;
        // SAFETY: the system writes at most `size` bytes.
        let known = unsafe { libc::sysctlbyname(c"hw.machine".as_ptr(), model.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) } == 0;
        if known { super::text(&model) } else { String::new() }
    }
}

#[cfg(windows)]
mod system {
    pub fn name() -> String {
        std::env::var("COMPUTERNAME").unwrap_or_default()
    }
}

#[cfg(target_arch = "wasm32")]
mod system {
    pub fn name() -> String {
        "Browser".into()
    }
}

#[cfg(unix)]
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes.split(|b| *b == 0).next().unwrap_or_default()).into_owned()
}

#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn a_device_has_a_name() {
        assert!(!super::name().is_empty());
        assert_eq!(super::text(b"phone\0\0rest"), "phone");
    }
}
