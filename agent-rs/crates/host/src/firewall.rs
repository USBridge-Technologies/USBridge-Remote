//! Linux: a firewall that keeps clients out. Other systems ask their user
//! themselves.

use std::io;

/// Ports by number, for each protocol.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ports {
    pub tcp: Vec<u16>,
    pub udp: Vec<u16>,
}

impl Ports {
    pub fn is_empty(&self) -> bool {
        self.tcp.is_empty() && self.udp.is_empty()
    }
}

#[cfg(any(target_os = "linux", test))]
mod rules {
    use super::Ports;

    /// `8080`, `47998:48000`, `47998-48000`, `80,443` or `any`.
    fn covers(ports: &str, port: u16) -> bool {
        ports == "any" || ports.split(',').any(|part| {
            let (from, to) = part.split_once([':', '-']).unwrap_or((part, part));
            from.parse().is_ok_and(|from: u16| to.parse().is_ok_and(|to: u16| (from..=to).contains(&port)))
        })
    }

    /// What is open: the protocol and the ports.
    pub type Open = Vec<(String, String)>;

    /// The lines ufw keeps for itself in `user.rules`.
    pub fn of_ufw(text: &str) -> Open {
        let rules = text.lines().filter_map(|line| line.trim().strip_prefix("### tuple ###"));
        rules.filter_map(|rule| {
            let fields: Vec<_> = rule.split_whitespace().collect();
            let inwards = fields.get(6).is_none_or(|f| *f == "in" || f.starts_with("comment="));
            // Only what counts for everybody: from any port and address.
            (fields.len() >= 6 && fields[0] == "allow" && fields[3] == "0.0.0.0/0" && fields[4] == "any" && fields[5] == "0.0.0.0/0" && inwards).then(|| (fields[1].to_owned(), fields[2].to_owned()))
        }).collect()
    }

    /// `8080/tcp 47998-48000/udp`
    pub fn of_firewalld(text: &str) -> Open {
        text.split_whitespace().filter_map(|entry| entry.split_once('/')).map(|(ports, protocol)| (protocol.to_owned(), ports.to_owned())).collect()
    }

    pub fn missing(open: &Open, wanted: &Ports) -> Ports {
        let closed = |protocol: &str, ports: &[u16]| ports.iter().copied().filter(|port| !open.iter().any(|(p, of)| (p == protocol || p == "any") && covers(of, *port))).collect();
        Ports { tcp: closed("tcp", &wanted.tcp), udp: closed("udp", &wanted.udp) }
    }

    /// Neighbours together.
    pub fn ranges(ports: &[u16]) -> Vec<(u16, u16)> {
        let mut sorted: Vec<_> = ports.iter().copied().filter(|p| *p != 0).collect();
        sorted.sort_unstable();
        sorted.dedup();
        sorted.chunk_by(|a, b| a + 1 == *b).map(|chunk| (chunk[0], chunk[chunk.len() - 1])).collect()
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::{fs, path::Path, process::Command};

    use super::{*, rules::{Open, missing, of_firewalld, of_ufw, ranges}};
    use crate::{in_path, polkit::as_root};

    #[derive(Clone, Copy)]
    enum Firewall {
        Ufw,
        Firewalld,
    }

    fn setting(file: &str, name: &str) -> Option<String> {
        let text = fs::read_to_string(file).ok()?;
        text.lines().filter_map(|l| l.split_once('=')).find(|(key, _)| key.trim() == name).map(|(_, value)| value.trim().trim_matches(['"', '\'']).to_lowercase())
    }

    /// The one that works, and what it lets in, if that can be read.
    fn now() -> Option<(Firewall, Option<Open>)> {
        let ufw = in_path("ufw") || Path::new("/usr/sbin/ufw").exists();
        if ufw && setting("/etc/ufw/ufw.conf", "ENABLED").as_deref() == Some("yes") {
            if setting("/etc/default/ufw", "DEFAULT_INPUT_POLICY").as_deref() == Some("accept") {
                return None;
            }
            return Some((Firewall::Ufw, fs::read_to_string("/etc/ufw/user.rules").ok().map(|text| of_ufw(&text))));
        }
        if !in_path("firewall-cmd") {
            return None;
        }
        let ask = |what: &str| Command::new("firewall-cmd").arg(what).output().ok().filter(|a| a.status.success()).map(|a| String::from_utf8_lossy(&a.stdout).into_owned());
        (ask("--state")?.trim() == "running").then(|| (Firewall::Firewalld, ask("--list-ports").map(|text| of_firewalld(&text))))
    }

    pub fn state(wanted: &Ports) -> State {
        match now() {
            None => State::None,
            Some((_, None)) => State::Unknown,
            Some((_, Some(open))) => {
                let closed = missing(&open, wanted);
                if closed.is_empty() { State::Open } else { State::Closed(closed) }
            }
        }
    }

    pub fn open(wanted: &Ports) -> io::Result<()> {
        let Some((firewall, open)) = now() else { return Ok(()) };
        let closed = missing(&open.unwrap_or_default(), wanted);
        let mut script = String::from("set -e\n");
        for (protocol, ports) in [("tcp", &closed.tcp), ("udp", &closed.udp)] {
            for (from, to) in ranges(ports) {
                script += &match firewall {
                    Firewall::Ufw if from == to => format!("ufw allow {from}/{protocol} comment usbridge\n"),
                    Firewall::Ufw => format!("ufw allow {from}:{to}/{protocol} comment usbridge\n"),
                    Firewall::Firewalld => format!("firewall-cmd --permanent --add-port={from}-{to}/{protocol}\n"),
                };
            }
        }
        if matches!(firewall, Firewall::Firewalld) {
            script += "firewall-cmd --reload\n";
        }
        as_root(&script, &[], "")
    }
}

/// What a firewall does with the ports clients need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// There is none, or it lets everything in.
    None,
    Open,
    Closed(Ports),
    /// Only the administrator can see its rules.
    Unknown,
}

pub fn state(wanted: &Ports) -> State {
    #[cfg(target_os = "linux")]
    return system::state(wanted);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = wanted;
        State::None
    }
}

/// Asks the user to let clients in.
pub fn open(wanted: &Ports) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    return system::open(wanted);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = wanted;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{*, rules::{missing, of_firewalld, of_ufw, ranges}};

    #[test]
    fn finds_what_is_closed() {
        let wanted = Ports { tcp: vec![8080, 47984, 47989], udp: vec![47998, 47999] };
        let ufw = of_ufw("*filter\n### tuple ### allow tcp 8080 0.0.0.0/0 any 0.0.0.0/0 in comment=7573\n### tuple ### allow any 47998:47999 0.0.0.0/0 any 0.0.0.0/0 in\n### tuple ### deny tcp 47984 0.0.0.0/0 any 0.0.0.0/0 in\n### tuple ### allow tcp 47989 0.0.0.0/0 any 10.0.0.0/8 in\n### tuple ### allow tcp 47984 0.0.0.0/0 any 0.0.0.0/0 out\n");
        assert_eq!(missing(&ufw, &wanted), Ports { tcp: vec![47984, 47989], udp: vec![] });
        let firewalld = of_firewalld("47984-47989/tcp 47998/udp\n");
        assert_eq!(missing(&firewalld, &wanted), Ports { tcp: vec![8080], udp: vec![47999] });
        assert!(missing(&of_firewalld("1-65535/tcp 1-65535/udp"), &wanted).is_empty());
    }

    #[test]
    fn neighbours_are_opened_together() {
        assert_eq!(ranges(&[8444, 48000, 47999, 0, 47998, 47999]), [(8444, 8444), (47998, 48000)]);
        assert_eq!(ranges(&[]), []);
    }
}
