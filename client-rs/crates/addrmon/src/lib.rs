//! A network monitor for systems that let apps read the device's addresses
//! but not watch them: Android 11 and later refuses netlink sockets, and iOS
//! has no public interface for it.
//!
//! It reports interfaces and addresses, which is all tailscale-rs uses; it
//! has no routes to report.

use std::{collections::{BTreeMap, BTreeSet}, io, time::Duration};

use futures_util::{StreamExt, stream};
use ipnet::IpNet;
use ts_netmon::{BoxStream, Event, Interface, InterfaceId, MonType, Netmon};

const TYPE: MonType = MonType::new_static("getifaddrs");
/// How soon a change from Wi-Fi to mobile data is noticed.
const INTERVAL: Duration = Duration::from_secs(5);

/// Addresses by interface name.
type Snapshot = BTreeMap<String, BTreeSet<IpNet>>;

pub struct AddressMonitor;

impl Netmon for AddressMonitor {
    fn ty(&self) -> MonType {
        TYPE
    }

    fn event_stream(&self) -> io::Result<BoxStream<io::Result<Event>>> {
        let first = snapshot()?;
        let known = Known::default();
        let events = stream::unfold((known, Some(first)), |(mut known, first)| async move {
            let current = match first {
                Some(first) => Ok(first),
                None => {
                    tokio::time::sleep(INTERVAL).await;
                    snapshot()
                }
            };
            let events = match current {
                Ok(current) => known.update(current).into_iter().map(Ok).collect(),
                Err(error) => vec![Err(error)],
            };
            Some((stream::iter(events), (known, None)))
        });
        Ok(events.flatten().boxed())
    }
}

fn snapshot() -> io::Result<Snapshot> {
    let mut found = Snapshot::new();
    for interface in if_addrs::get_if_addrs()?.into_iter().filter(|i| i.is_oper_up()) {
        let prefix = match &interface.addr {
            if_addrs::IfAddr::V4(a) => a.prefixlen,
            if_addrs::IfAddr::V6(a) => a.prefixlen,
        };
        if let Ok(address) = IpNet::new(interface.ip(), prefix) {
            found.entry(interface.name).or_default().insert(address);
        }
    }
    Ok(found)
}

#[derive(Default)]
struct Known {
    /// An interface keeps its number when it goes and comes back.
    numbers: BTreeMap<String, u64>,
    last: Snapshot,
}

impl Known {
    fn id(&mut self, name: &str) -> InterfaceId {
        let next = self.numbers.len() as u64;
        InterfaceId::new(TYPE, *self.numbers.entry(name.to_owned()).or_insert(next))
    }

    /// What changed since the last snapshot.
    fn update(&mut self, current: Snapshot) -> Vec<Event> {
        let last = std::mem::take(&mut self.last);
        let mut events = Vec::new();
        for (name, addresses) in &last {
            let id = self.id(name);
            let kept = current.get(name);
            let gone = addresses.iter().filter(|a| kept.is_none_or(|k| !k.contains(a)));
            events.extend(gone.map(|a| Event::AddrRemoved(id.clone(), *a)));
            if kept.is_none() {
                events.push(Event::InterfaceRemoved(id));
            }
        }
        for (name, addresses) in &current {
            let id = self.id(name);
            let known = last.get(name);
            if known.is_none() {
                events.push(Event::InterfaceUpsert(interface(id.clone(), name)));
            }
            let new = addresses.iter().filter(|a| known.is_none_or(|k| !k.contains(a)));
            events.extend(new.map(|a| Event::AddrUpsert(id.clone(), *a)));
        }
        self.last = current;
        events
    }
}

fn interface(id: InterfaceId, name: &str) -> Interface {
    Interface { id, up: true, name: name.to_owned(), mtu: None, hardware_addr: None, metric_v4: 0, metric_v6: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(text: &str) -> IpNet {
        text.parse().unwrap()
    }

    fn on(name: &str, addresses: &[&str]) -> (String, BTreeSet<IpNet>) {
        (name.to_owned(), addresses.iter().map(|a| net(a)).collect())
    }

    #[test]
    fn moving_from_wifi_to_mobile_data_and_back() {
        let mut known = Known::default();
        let (wifi, mobile) = (InterfaceId::new(TYPE, 0), InterfaceId::new(TYPE, 1));
        let at_home = || Snapshot::from([on("wlan0", &["192.168.1.5/24"])]);

        let home = vec![Event::InterfaceUpsert(interface(wifi.clone(), "wlan0")), Event::AddrUpsert(wifi.clone(), net("192.168.1.5/24"))];
        assert_eq!(known.update(at_home()), home);
        assert_eq!(known.update(at_home()), [], "nothing changed");
        assert_eq!(
            known.update(Snapshot::from([on("rmnet0", &["10.9.0.2/30"])])),
            [
                Event::AddrRemoved(wifi.clone(), net("192.168.1.5/24")),
                Event::InterfaceRemoved(wifi),
                Event::InterfaceUpsert(interface(mobile.clone(), "rmnet0")),
                Event::AddrUpsert(mobile.clone(), net("10.9.0.2/30")),
            ]
        );
        let back = known.update(at_home());
        assert_eq!(back[2..], home, "the same id as before");
    }

    #[test]
    fn a_new_address_leaves_the_others_alone() {
        let mut known = Known::default();
        known.update(Snapshot::from([on("en0", &["10.0.0.2/24", "fe80::1/64"])]));
        let id = InterfaceId::new(TYPE, 0);
        assert_eq!(
            known.update(Snapshot::from([on("en0", &["10.0.0.3/24", "fe80::1/64"])])),
            [Event::AddrRemoved(id.clone(), net("10.0.0.2/24")), Event::AddrUpsert(id, net("10.0.0.3/24"))]
        );
    }

    #[tokio::test]
    async fn this_computer_has_addresses() {
        let mut events = AddressMonitor.event_stream().unwrap();
        assert!(matches!(events.next().await, Some(Ok(Event::InterfaceUpsert(_)))));
        assert!(matches!(events.next().await, Some(Ok(Event::AddrUpsert(..)))));
    }
}
