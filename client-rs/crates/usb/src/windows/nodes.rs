//! Windows' tree of devices.

use windows_sys::Win32::{
    Devices::{DeviceAndDriverInstallation::{CM_Get_Child, CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, CM_Get_Sibling, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS}, Properties::{DEVPKEY_Device_ContainerId, DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_FriendlyName}},
    Foundation::DEVPROPKEY,
};

use super::{text, wide};

/// The container of all that is part of the computer:
/// {00000000-0000-0000-FFFF-FFFFFFFFFFFF}.
const THIS_COMPUTER: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];

fn locate(id: &str) -> Option<u32> {
    let (mut node, id) = (0, wide(id));
    // SAFETY: `id` ends with a zero.
    (unsafe { CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } == CR_SUCCESS).then_some(node)
}

fn property(node: u32, key: &DEVPROPKEY) -> Vec<u8> {
    let (mut kind, mut data) = (0, vec![0_u8; 1024]);
    let mut size = data.len() as u32;
    // SAFETY: `size` is that of `data`.
    let done = unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, data.as_mut_ptr(), &mut size, 0) };
    data.truncate(if done == CR_SUCCESS { size as usize } else { 0 });
    data
}

/// What Windows calls a device, and whether it is part of this computer.
pub(crate) fn about(id: &str) -> (String, bool) {
    let Some(node) = locate(id) else { return Default::default() };
    let name = |key| {
        let data = property(node, key);
        text(&data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
    };
    let name = Some(name(&DEVPKEY_Device_FriendlyName)).filter(|n| !n.is_empty()).unwrap_or_else(|| name(&DEVPKEY_Device_DeviceDesc));
    (name, property(node, &DEVPKEY_Device_ContainerId) == THIS_COMPUTER)
}

fn id(node: u32) -> String {
    let mut buffer = [0; 512];
    // SAFETY: the length is that of `buffer`.
    let done = unsafe { CM_Get_Device_IDW(node, buffer.as_mut_ptr(), buffer.len() as u32, 0) };
    if done == CR_SUCCESS { text(&buffer) } else { String::new() }
}

/// What the HID driver made of the USB device `usb`: one node for each of its
/// collections.
pub(crate) fn collections(usb: &str) -> Vec<String> {
    fn below(node: u32, depth: u32, found: &mut Vec<String>) {
        let mut child = 0;
        // SAFETY: `child` takes the result.
        let mut done = unsafe { CM_Get_Child(&mut child, node, 0) };
        while done == CR_SUCCESS {
            let id = id(child);
            if id.to_ascii_uppercase().starts_with("HID\\") {
                found.push(id);
            } else if depth > 0 {
                below(child, depth - 1, found);
            }
            // SAFETY: as above.
            done = unsafe { CM_Get_Sibling(&mut child, child, 0) };
        }
    }
    let mut found = Vec::new();
    if let Some(node) = locate(usb) {
        // The interfaces of a device with several are in between.
        below(node, 1, &mut found);
    }
    found
}

/// By which a program opens it.
pub(crate) fn path(collection: &str) -> String {
    format!(r"\\?\{}#{{4d1e55b2-f16f-11cf-88cb-001111000030}}", collection.replace('\\', "#"))
}
