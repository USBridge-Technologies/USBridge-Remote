//! Nobody touches the computer while it is measured.

/// Ends when it is dropped.
#[cfg(target_os = "linux")]
pub fn keep_awake() -> Option<zbus::blocking::Connection> {
    let ask = || {
        let bus = zbus::blocking::Connection::session()?;
        let answer: u32 = bus
            .call_method(Some("org.freedesktop.ScreenSaver"), "/org/freedesktop/ScreenSaver", Some("org.freedesktop.ScreenSaver"), "Inhibit", &(crate::TITLE, "measures streamers"))?
            .body()
            .deserialize()?;
        tracing::debug!(target: "bench", answer, "the desktop stays awake");
        Ok::<_, zbus::Error>(bus)
    };
    ask().inspect_err(|error| tracing::warn!(target: "bench", %error, "the desktop may dim the screen")).ok()
}

/// The streamers do it themselves on the other systems.
#[cfg(not(target_os = "linux"))]
pub fn keep_awake() -> Option<()> {
    None
}
