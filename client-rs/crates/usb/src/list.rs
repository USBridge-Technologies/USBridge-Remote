use nusb::{DeviceInfo, MaybeFuture};

use crate::{Found, Kind};

const WACOM: u16 = usbridge_usbip::wacom::VENDOR;
const AUDIO: u8 = 1;
const HID: u8 = 3;
const HUB: u8 = 9;
const VIDEO: u8 = 14;

pub(crate) fn id(device: &DeviceInfo) -> String {
    #[cfg(windows)]
    return device.instance_id().to_string_lossy().into_owned();
    #[cfg(not(windows))]
    format!("{}/{:?}/{:04x}:{:04x}", device.bus_id(), device.port_chain(), device.vendor_id(), device.product_id())
}

/// `interfaces` by class, subclass and protocol.
fn kind(vendor: u16, product: u16, interfaces: &[[u8; 3]], driver: &str) -> Kind {
    let xbox = ["xusb22", "xusb21", "xboxgip", "dc1-controller"].iter().any(|name| driver.eq_ignore_ascii_case(name));
    if xbox {
        return Kind::Gamepad;
    }
    if cfg!(windows) && usbridge_usbip::wacom::is_known(vendor, product) {
        return Kind::Tablet;
    }
    // Some tablets say they are mice, too. With this driver nothing here uses it.
    let free = vendor == WACOM || driver.eq_ignore_ascii_case("winusb");
    if !free && interfaces.iter().any(|i| matches!(i, [HID, 1, 1 | 2])) {
        return Kind::Protected;
    }
    if !interfaces.is_empty() && interfaces.iter().all(|i| matches!(i[0], AUDIO | VIDEO)) {
        return Kind::Paced;
    }
    Kind::Any
}

/// What is plugged in, without hubs. Takes a moment.
pub fn list() -> Vec<Found> {
    let all = nusb::list_devices().wait().inspect_err(|error| tracing::warn!(target: "usb", %error, "the USB devices cannot be listed"));
    let mut found: Vec<_> = all.into_iter().flatten().filter(|d| d.class() != HUB).map(|device| {
        let id = id(&device);
        let interfaces: Vec<_> = device.interfaces().map(|i| [i.class(), i.subclass(), i.protocol()]).collect();
        #[cfg(windows)]
        let (driver, known) = (device.driver().unwrap_or_default().to_owned(), crate::windows::nodes::about(&id));
        #[cfg(not(windows))]
        let (driver, known) = (String::new(), (String::new(), false));
        let (vendor, product) = (device.vendor_id(), device.product_id());
        let own = device.product_string().unwrap_or_default().trim();
        let name = [own, known.0.trim()].into_iter().find(|n| !n.is_empty()).map_or_else(|| format!("{vendor:04x}:{product:04x}"), str::to_owned);
        Found { name, vendor, product, kind: kind(vendor, product, &interfaces, &driver), built_in: known.1, id }
    }).collect();
    found.sort_by(|a, b| (a.kind == Kind::Protected, a.name.to_lowercase(), &a.id).cmp(&(b.kind == Kind::Protected, b.name.to_lowercase(), &b.id)));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_user_works_with_stays_here() {
        assert_eq!(kind(0x1532, 0x00c0, &[[3, 1, 2], [3, 0, 1]], "usbccgp"), Kind::Protected);
        assert_eq!(kind(0x1532, 0x00c0, &[[3, 1, 2]], "WinUSB"), Kind::Any);
        assert_eq!(kind(0x1532, 0x0a29, &[[0xff, 0x47, 0xd0]], "xboxgip"), Kind::Gamepad);
        assert_eq!(kind(0x056a, 0x0374, &[[3, 1, 2]], "HidUsb"), if cfg!(windows) { Kind::Tablet } else { Kind::Any });
        assert_eq!(kind(0x058e, 0x3864, &[[14, 1, 0], [14, 2, 0]], "usbccgp"), Kind::Paced);
        assert_eq!(kind(0x1050, 0x0407, &[[3, 0, 0], [11, 0, 0]], "usbccgp"), Kind::Any);
    }

    /// What is plugged in here; run by hand.
    #[test]
    #[ignore = "depends on the computer"]
    fn shows_this_computer() {
        for found in list() {
            println!("{found:?} as {}", crate::bus_id(&found.id));
        }
    }
}
