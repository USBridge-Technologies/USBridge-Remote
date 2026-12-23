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
