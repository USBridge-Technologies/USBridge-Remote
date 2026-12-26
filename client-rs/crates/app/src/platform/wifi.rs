//! Windows looks for other Wi-Fi networks while it is connected, and so do
//! some drivers. The adapter leaves the channel for that, and a stream
//! stutters every time.

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Wifi {
    /// This computer has an adapter.
    pub present: bool,
    /// Whether its driver is kept from looking for networks, if it can be.
    pub driver_quiet: Option<bool>,
    /// macOS: an administrator has yet to let AirDrop's network be switched off.
    pub needs_grant: bool,
}

#[cfg(windows)]
mod system {
    use std::{collections::HashMap, io, os::windows::process::CommandExt, process::Command, ptr::null_mut};

    use base64::{Engine, prelude::BASE64_STANDARD};
    use windows::{Win32::{Foundation::{ERROR_SERVICE_NOT_ACTIVE, HANDLE}, NetworkManagement::WiFi::{
        WLAN_INTERFACE_INFO_LIST, WLAN_INTF_OPCODE, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanSetInterface, wlan_interface_state_connected,
        wlan_intf_opcode_background_scan_enabled, wlan_intf_opcode_media_streaming_mode,
    }, System::{Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyW, RegGetValueW, RegOpenKeyExW}, Threading::CREATE_NO_WINDOW}}, core::{GUID, HSTRING}};

    use super::Wifi;

    /// All network adapters.
    const ADAPTERS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
    /// Of Intel's drivers: 0 never blocks scans, 1 always does.
    const BLOCKING: &str = "BgScanGlobalBlocking";

    struct Handle(HANDLE);

    // SAFETY: a number the service knows this program by.
    unsafe impl Send for Handle {}

    impl Handle {
        /// `None` without the service: then there is no Wi-Fi in use.
        fn open() -> io::Result<Option<Self>> {
            let (mut version, mut handle) = (0, HANDLE::default());
            // SAFETY: both are written to.
            match unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) } {
                0 => Ok(Some(Self(handle))),
                error if error == ERROR_SERVICE_NOT_ACTIVE.0 => Ok(None),
                error => Err(io::Error::from_raw_os_error(error.cast_signed())),
            }
        }

        /// The adapters, and whether they are connected.
        fn adapters(&self) -> io::Result<HashMap<GUID, bool>> {
            let mut list: *mut WLAN_INTERFACE_INFO_LIST = null_mut();
            // SAFETY: the list is written to, read as long as it says it is, and freed once.
            unsafe {
                let error = WlanEnumInterfaces(self.0, None, &mut list);
                if error != 0 {
                    return Err(io::Error::from_raw_os_error(error.cast_signed()));
                }
                let all = std::slice::from_raw_parts((&raw const (*list).InterfaceInfo).cast::<windows::Win32::NetworkManagement::WiFi::WLAN_INTERFACE_INFO>(), (*list).dwNumberOfItems as usize);
                let all = all.iter().map(|i| (i.InterfaceGuid, i.isState == wlan_interface_state_connected)).collect();
                WlanFreeMemory(list.cast());
                Ok(all)
            }
        }

        fn set(&self, adapter: &GUID, what: WLAN_INTF_OPCODE, on: bool) {
            let on = i32::from(on);
            // SAFETY: a BOOL is what both settings take.
            let error = unsafe { WlanSetInterface(self.0, adapter, what, size_of::<i32>() as u32, (&raw const on).cast(), None) };
            if error != 0 {
                tracing::info!(target: "wifi", error = %io::Error::from_raw_os_error(error.cast_signed()), setting = what.0, "not changed");
            }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: opened, and closed once.
            unsafe { WlanCloseHandle(self.0, None) };
        }
    }

    /// Windows undoes the settings of a handle as it is closed.
    pub struct Quiet {
        handle: Handle,
        done: Vec<GUID>,
    }

    impl Quiet {
        pub fn start() -> Option<Self> {
            let handle = Handle::open().inspect_err(|error| tracing::info!(target: "wifi", %error, "not reachable")).ok()??;
            let mut quiet = Self { handle, done: Vec::new() };
            quiet.refresh();
            Some(quiet)
        }

        /// For an adapter that has connected since.
        pub fn refresh(&mut self) {
            let Ok(adapters) = self.handle.adapters() else { return };
            self.done.retain(|guid| adapters.get(guid) == Some(&true));
            for (guid, _) in adapters.into_iter().filter(|(_, connected)| *connected) {
                if !self.done.contains(&guid) {
                    self.handle.set(&guid, wlan_intf_opcode_media_streaming_mode, true);
                    self.handle.set(&guid, wlan_intf_opcode_background_scan_enabled, false);
                    self.done.push(guid);
                }
            }
        }
    }

    struct Key(HKEY);

    impl Key {
        fn open(path: &str) -> Option<Self> {
            let mut key = HKEY::default();
            // SAFETY: the path outlives the call.
            unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), None, KEY_READ, &mut key) }.is_ok().then_some(Self(key))
        }

        fn children(&self) -> Vec<String> {
            let mut name = [0; 256];
            // SAFETY: the buffer is as long as it says.
            let names = (0..).map_while(|n| unsafe { RegEnumKeyW(self.0, n, Some(&mut name)) }.is_ok().then(|| text(&name)));
            names.collect()
        }

        fn text(&self, child: &str, value: &str) -> Option<String> {
            let mut data = [0u16; 256];
            let mut size = size_of_val(&data) as u32;
            // SAFETY: the buffer is as long as it says, in bytes.
            unsafe { RegGetValueW(self.0, &HSTRING::from(child), &HSTRING::from(value), RRF_RT_REG_SZ, None, Some(data.as_mut_ptr().cast()), Some(&mut size)) }.is_ok().then(|| text(&data))
        }
    }

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: opened, and closed once.
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }

    fn text(wide: &[u16]) -> String {
        String::from_utf16_lossy(wide.split(|c| *c == 0).next().unwrap_or_default())
    }

    struct Driver {
        /// Below `ADAPTERS`.
        place: String,
        adapter: String,
        quiet: bool,
    }

    /// Of the adapters there are now, those whose driver has the setting.
    fn drivers(present: &HashMap<GUID, bool>) -> Vec<Driver> {
        let present: Vec<_> = present.keys().map(|guid| format!("{{{guid:?}}}").to_uppercase()).collect();
        let Some(all) = Key::open(ADAPTERS) else { return Vec::new() };
        let drivers = all.children().into_iter().filter_map(|place| {
            let adapter = all.text(&place, "NetCfgInstanceId").filter(|guid| present.contains(&guid.to_uppercase()))?;
            let quiet = all.text(&place, BLOCKING)?.trim() == "1";
            Some(Driver { place, adapter, quiet })
        });
        drivers.collect()
    }

    pub fn look() -> Wifi {
        let present = Handle::open().ok().flatten().and_then(|h| h.adapters().ok()).unwrap_or_default();
        let drivers = drivers(&present);
        Wifi { present: !present.is_empty(), driver_quiet: (!drivers.is_empty()).then(|| drivers.iter().all(|d| d.quiet)), needs_grant: false }
    }

    /// What the administrator runs. A driver reads the setting as it starts.
    fn script(drivers: &[Driver], quiet: bool) -> String {
        let value = u8::from(quiet);
        let each = drivers.iter().map(|Driver { place, adapter, .. }| {
            format!("Set-ItemProperty -Path 'HKLM:\\{ADAPTERS}\\{place}' -Name '{BLOCKING}' -Value '{value}' -Type String\nGet-NetAdapter | Where-Object {{ $_.InterfaceGuid -eq '{adapter}' }} | Restart-NetAdapter -Confirm:$false\n")
        });
        "$ErrorActionPreference = 'Stop'\n".to_owned() + &each.collect::<String>()
    }

    /// Asks for an administrator, and takes a few seconds.
    pub fn quiet_driver(quiet: bool) -> Result<(), String> {
        const ASK: &str = "$ErrorActionPreference='Stop'; exit (Start-Process powershell.exe -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-NonInteractive','-EncodedCommand',$env:USBRIDGE_RUN).ExitCode";
        let present = Handle::open().ok().flatten().and_then(|h| h.adapters().ok()).unwrap_or_default();
        let code: Vec<u8> = script(&drivers(&present), quiet).encode_utf16().flat_map(u16::to_le_bytes).collect();
        let done = Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", ASK])
            .env("USBRIDGE_RUN", BASE64_STANDARD.encode(code)).creation_flags(CREATE_NO_WINDOW.0).output().map_err(|e| e.to_string())?;
        if done.status.success() { Ok(()) } else { Err("The Wi-Fi driver was not changed: no administrator allowed it, or it failed.".into()) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_the_drivers_setting_is_changed() {
            let driver = Driver { place: "0003".into(), adapter: "{AB-1}".into(), quiet: false };
            let text = script(&[driver], true);
            assert!(text.contains(r"318}\0003' -Name 'BgScanGlobalBlocking' -Value '1'") && text.contains("-eq '{AB-1}' }"));
            // Reads only; what there is differs from computer to computer.
            assert!(look().present || look().driver_quiet.is_none());
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    //! AirDrop and Handoff have a Wi-Fi network of their own, `awdl0`. The
    //! adapter visits its channel many times a second, and a stream stutters.
    //! The rule is the agent's and the Go client's: one password, for both.

    use std::{io, process::Command, sync::mpsc, thread, time::Duration};

    use super::Wifi;

    const RULE_FILE: &str = "/etc/sudoers.d/usbridge-awdl";
    const IFCONFIG: &str = "/sbin/ifconfig";
    /// `$1` is the rule. A mistake in such a file would lock everybody out.
    const ALLOW: &str = r#"set -e; f=$(mktemp); printf '%s\n' "$1" >"$f"; visudo -cf "$f"; install -m 0440 -o root -g wheel "$f" "$2"; rm -f "$f""#;
    const ASK: &str = "on run {what, rule, target}\ndo shell script \"/bin/sh -c \" & quoted form of what & \" sh \" & quoted form of rule & \" \" & quoted form of target with administrator privileges with prompt \"USBridge wants to switch the network of AirDrop off during a stream. It asks only this once.\"\nend run";
    /// macOS switches it on again by itself after a while.
    const AGAIN: Duration = Duration::from_secs(1);

    fn sudo(args: &[&str]) -> io::Result<()> {
        let done = Command::new("sudo").arg("-n").args(args).output()?;
        if done.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&done.stderr).trim().to_owned())) }
    }

    fn allowed() -> bool {
        ["down", "up"].iter().all(|to| sudo(&["-l", IFCONFIG, "awdl0", to]).is_ok())
    }

    fn switch(off: bool) {
        if let Err(error) = sudo(&[IFCONFIG, "awdl0", if off { "down" } else { "up" }]) {
            tracing::info!(target: "wifi", %error, off, "AirDrop's network not switched");
        }
    }

    /// Asks for the administrator's password, once.
    pub fn allow() -> Result<(), String> {
        if allowed() {
            return Ok(());
        }
        let user = Command::new("id").arg("-un").output().map_err(|e| e.to_string())?;
        let user = String::from_utf8_lossy(&user.stdout).trim().to_owned();
        let rule = format!("{user} ALL=(root) NOPASSWD: {IFCONFIG} awdl0 down, {IFCONFIG} awdl0 up");
        let done = Command::new("osascript").args(["-e", ASK, ALLOW, &rule, RULE_FILE]).output().map_err(|e| e.to_string())?;
        if done.status.success() && allowed() { Ok(()) } else { Err("AirDrop's network stays on: no administrator allowed it.".into()) }
    }

    /// Keeps `awdl0` down until dropped, then brings it up.
    pub struct Quiet {
        stop: Option<mpsc::Sender<()>>,
        keeper: Option<thread::JoinHandle<()>>,
    }

    impl Quiet {
        pub fn start() -> Option<Self> {
            if !allowed() {
                tracing::info!(target: "wifi", "AirDrop's network is on: not allowed to switch it off");
                return None;
            }
            let (stop, stopped) = mpsc::channel::<()>();
            let keeper = thread::Builder::new().name("awdl".into()).spawn(move || {
                tracing::info!(target: "wifi", "AirDrop's network off for the stream");
                while let Err(mpsc::RecvTimeoutError::Timeout) = { switch(true); stopped.recv_timeout(AGAIN) } {}
            }).ok()?;
            Some(Self { stop: Some(stop), keeper: Some(keeper) })
        }

        pub fn refresh(&mut self) {}
    }

    impl Drop for Quiet {
        fn drop(&mut self) {
            drop(self.stop.take());
            if let Some(keeper) = self.keeper.take() {
                let _ = keeper.join();
            }
            switch(false);
            tracing::info!(target: "wifi", "AirDrop's network on again");
        }
    }

    pub fn look() -> Wifi {
        let present = Command::new(IFCONFIG).arg("awdl0").output().is_ok_and(|o| o.status.success());
        Wifi { present, driver_quiet: None, needs_grant: present && !allowed() }
    }

    pub fn quiet_driver(_quiet: bool) -> Result<(), String> {
        Err("Not on this system.".into())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    use super::Wifi;

    pub struct Quiet;

    impl Quiet {
        pub fn start() -> Option<Self> {
            None
        }
        pub fn refresh(&mut self) {}
    }

    pub fn look() -> Wifi {
        Wifi::default()
    }

    pub fn quiet_driver(_quiet: bool) -> Result<(), String> {
        Err("Not on this system.".into())
    }
}

/// Only macOS asks for anything first.
#[cfg(not(target_os = "macos"))]
pub fn allow() -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "macos")]
pub use system::allow;
pub use system::{Quiet, look, quiet_driver};
