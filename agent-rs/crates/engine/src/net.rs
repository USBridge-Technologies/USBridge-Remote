//! Which address of this computer to give to others.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

/// The address in the local network. The system is asked which one it would
/// use for the internet; nothing is sent.
pub fn lan_address() -> Option<Ipv4Addr> {
    let by_route = || {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        socket.connect((Ipv4Addr::new(8, 8, 8, 8), 80)).ok()?;
        match socket.local_addr().ok()?.ip() {
            IpAddr::V4(ip) if usable(ip) => Some(ip),
            _ => None,
        }
    };
    by_route().or_else(|| {
        let mut found: Vec<_> = if_addrs::get_if_addrs().ok()?.into_iter().filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if usable(ip) => Some((is_virtual(&i.name), i.name, ip)),
            _ => None,
        }).collect();
        found.sort();
        found.first().map(|(_, _, ip)| *ip)
    })
}

fn usable(ip: Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local()
}

/// Adapters of tunnels and virtual machines, which no neighbour reaches.
fn is_virtual(name: &str) -> bool {
    let name = name.to_lowercase();
    ["docker", "veth", "br-", "virbr", "vmnet", "vethernet", "virtualbox", "vmware", "hyper-v", "wsl", "tun", "tap", "utun", "tailscale", "wg", "zt"].iter().any(|v| name.contains(v))
}

/// Somebody listens on this port of this computer. Windows tries a closed one
/// for two seconds, but whoever is there answers at once.
pub async fn is_open(port: u16) -> bool {
    let connect = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port));
    matches!(tokio::time::timeout(std::time::Duration::from_millis(250), connect).await, Ok(Ok(_)))
}

/// What this computer calls itself.
#[cfg(windows)]
pub fn host_name() -> String {
    use windows_sys::Win32::System::SystemInformation::{ComputerNamePhysicalDnsHostname, GetComputerNameExW};
    let mut name = [0u16; 256];
    let mut length = name.len() as u32;
    // SAFETY: `length` is how much the buffer holds.
    let known = unsafe { GetComputerNameExW(ComputerNamePhysicalDnsHostname, name.as_mut_ptr(), &raw mut length) };
    if known == 0 { "USBridge".into() } else { String::from_utf16_lossy(&name[..length as usize]) }
}

#[cfg(unix)]
pub fn host_name() -> String {
    let mut name = [0u8; 256];
    // SAFETY: the last byte is left out, so the name ends with zero.
    let known = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) };
    let length = name.iter().position(|b| *b == 0).unwrap_or(0);
    if known != 0 || length == 0 { "USBridge".into() } else { String::from_utf8_lossy(&name[..length]).into_owned() }
}

/// The port is said only when it is not the usual one.
pub fn with_port(host: &str, port: u16) -> String {
    if host.is_empty() || port == 8080 { host.to_owned() } else { format!("{host}:{port}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_reach_only_real_adapters() {
        assert!(is_virtual("vEthernet (WSL)") && is_virtual("docker0") && !is_virtual("Ethernet") && !is_virtual("en0"));
        assert!(!usable(Ipv4Addr::new(169, 254, 1, 1)) && usable(Ipv4Addr::new(192, 168, 1, 4)));
    }

    #[test]
    fn the_usual_port_is_left_out() {
        assert_eq!(with_port("10.0.0.2", 8080), "10.0.0.2");
        assert_eq!(with_port("10.0.0.2", 9000), "10.0.0.2:9000");
        assert_eq!(with_port("", 9000), "");
    }
}
