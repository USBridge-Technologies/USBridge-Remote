//! Windows: Core Audio. Setting the main output is what its own settings
//! do, but not something it tells programs how to do.

use std::io;

use windows::{Win32::{Devices::FunctionDiscovery::PKEY_Device_FriendlyName, Media::Audio::*, System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, STGM_READ}}, core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, PWSTR, interface}};

use super::{Output, Sound};

#[derive(Default)]
pub struct System {}

const POLICY: GUID = GUID::from_u128(0x870a_f99c_171d_4f9e_af0d_e63d_f40c_2bc9);

/// Only the last one is used; the others keep its place.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn mix_format(&self) -> HRESULT;
    fn device_format(&self) -> HRESULT;
    fn reset_format(&self) -> HRESULT;
    fn set_format(&self) -> HRESULT;
    fn period(&self) -> HRESULT;
    fn set_period(&self) -> HRESULT;
    fn share_mode(&self) -> HRESULT;
    fn set_share_mode(&self) -> HRESULT;
    fn property(&self) -> HRESULT;
    fn set_property(&self) -> HRESULT;
    fn set_main(&self, id: PCWSTR, role: ERole) -> HRESULT;
}

/// COM is there for this thread as long as this is.
struct Com(bool);

impl Com {
    fn new() -> Self {
        // SAFETY: undone below, and only if it was done.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }

    fn make<T: Interface>(&self, class: &GUID) -> windows::core::Result<T> {
        // SAFETY: COM is there.
        unsafe { CoCreateInstance(class, None, CLSCTX_ALL) }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: the other half of `new`.
            unsafe { CoUninitialize() };
        }
    }
}

/// Reads a text and frees it.
fn take(text: PWSTR) -> String {
    // SAFETY: Windows gave the text away.
    unsafe {
        let read = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        read
    }
}

fn describe(device: &IMMDevice) -> windows::core::Result<Output> {
    // SAFETY: the device is there.
    let (id, name) = unsafe { (take(device.GetId()?), device.OpenPropertyStore(STGM_READ).and_then(|about| about.GetValue(&PKEY_Device_FriendlyName))) };
    let name = name.map(|n| n.to_string()).ok().filter(|n| !n.is_empty());
    Ok(Output { name: name.unwrap_or_else(|| id.clone()), id })
}

impl Sound for System {
    fn outputs(&self) -> io::Result<Vec<Output>> {
        let com = Com::new();
        let all: IMMDeviceEnumerator = com.make(&MMDeviceEnumerator)?;
        // SAFETY: only what the list has is read.
        let found = unsafe {
            let list = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            // One may go away meanwhile.
            (0..list.GetCount()?).filter_map(|at| list.Item(at).and_then(|d| describe(&d)).ok()).collect()
        };
        Ok(found)
    }

    fn main(&self) -> io::Result<String> {
        let com = Com::new();
        let all: IMMDeviceEnumerator = com.make(&MMDeviceEnumerator)?;
        // SAFETY: the device is there, or an error.
        Ok(unsafe { take(all.GetDefaultAudioEndpoint(eRender, eConsole)?.GetId()?) })
    }

    fn set_main(&self, id: &str) -> io::Result<()> {
        let com = Com::new();
        let policy: IPolicyConfig = com.make(&POLICY)?;
        let id: Vec<u16> = id.encode_utf16().chain([0]).collect();
        for role in [eConsole, eMultimedia, eCommunications] {
            // SAFETY: the text ends with a zero and lives as long as needed.
            unsafe { policy.set_main(PCWSTR(id.as_ptr()), role) }.ok()?;
        }
        Ok(())
    }
}
