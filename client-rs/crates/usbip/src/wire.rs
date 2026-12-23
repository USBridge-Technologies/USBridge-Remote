//! What goes over the wire: USB/IP 1.1.1, big endian.

use std::io;

use tokio::io::{AsyncRead, AsyncReadExt};

use crate::Reply;

const VERSION: u16 = 0x0111;
const ASK_LIST: u16 = 0x8005;
const TELL_LIST: u16 = 0x0005;
const ASK_IMPORT: u16 = 0x8003;
const TELL_IMPORT: u16 = 0x0003;
const SUBMIT: u32 = 1;
const UNLINK: u32 = 2;
const SUBMITTED: u32 = 3;
const UNLINKED: u32 = 4;
/// The request was taken back.
const RESET: i32 = -104;
/// An isochronous packet that was not transferred.
const NOT_MOVED: i32 = -18;
/// No host asks for more; it would only fill the memory.
const LARGEST: u32 = 16 << 20;
const MOST_PACKETS: u32 = 1024;

/// One packet of an isochronous request: where it is in the data and how
/// long it may be, then what became of it.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Packet {
    pub offset: u32,
    pub length: u32,
    pub actual: u32,
    pub status: i32,
}

/// A request to a device.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Urb {
    pub(crate) seq: u32,
    /// Without the direction; 0 is for control.
    pub endpoint: u8,
    pub to_host: bool,
    /// How much may come back, or how much goes out.
    pub length: usize,
    pub setup: [u8; 8],
    pub data: Vec<u8>,
    pub packets: Vec<Packet>,
    /// As the host wrote it: it wants it back.
    pub(crate) packet_count: i32,
}

#[derive(Debug, PartialEq)]
pub enum Command {
    Submit(Urb),
    /// Take back the request with this number.
    Unlink { seq: u32, of: u32 },
}

pub enum Question {
    List,
    Import(String),
}

/// What the other side is told of a device.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub id: String,
    pub speed: u32,
    pub vendor: u16,
    pub product: u16,
    pub release: u16,
    /// Class, subclass and protocol.
    pub class: [u8; 3],
    pub configuration: u8,
    pub configurations: u8,
    pub interfaces: Vec<[u8; 3]>,
    /// Usage page and usage, if known.
    pub hid_usage: [u16; 2],
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

pub async fn question(from: &mut (impl AsyncRead + Unpin)) -> io::Result<Question> {
    let _version = from.read_u16().await?;
    let code = from.read_u16().await?;
    let _status = from.read_u32().await?;
    match code {
        ASK_LIST => Ok(Question::List),
        ASK_IMPORT => {
            let mut id = [0; 32];
            from.read_exact(&mut id).await?;
            let end = id.iter().position(|b| *b == 0).unwrap_or(id.len());
            Ok(Question::Import(String::from_utf8_lossy(&id[..end]).into_owned()))
        }
        _ => Err(invalid("this is not USB/IP")),
    }
}

/// None when the host left.
pub async fn command(from: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<Command>> {
    let mut head = [0; 48];
    match from.read_exact(&mut head).await {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        done => done?,
    };
    let word = |at: usize| u32::from_be_bytes(head[at * 4..][..4].try_into().expect("four bytes"));
    let seq = word(1);
    match word(0) {
        UNLINK => Ok(Some(Command::Unlink { seq, of: word(5) })),
        SUBMIT => {
            let (to_host, length, packet_count) = (word(3) != 0, word(6), word(8).cast_signed());
            // Some hosts write -1 if it is not isochronous.
            let packets = packet_count.max(0).cast_unsigned();
            if length > LARGEST || packets > MOST_PACKETS {
                return Err(invalid("the request is too large"));
            }
            let setup: [u8; 8] = head[40..].try_into().expect("eight bytes");
            let mut data = vec![0; if to_host { 0 } else { length as usize }];
            from.read_exact(&mut data).await?;
            let mut list = Vec::with_capacity(packets as usize);
            for _ in 0..packets {
                let (offset, length) = (from.read_u32().await?, from.read_u32().await?);
                from.read_u64().await?;
                list.push(Packet { offset, length, ..Packet::default() });
            }
            let endpoint = (word(4) & 0x7f) as u8;
            let mut length = length as usize;
            if endpoint == 0 {
                let asked = usize::from(u16::from_le_bytes([setup[6], setup[7]]));
                length = if length == 0 { asked } else { length.min(asked) };
            }
            Ok(Some(Command::Submit(Urb { seq, endpoint, to_host, length, setup, data, packets: list, packet_count })))
        }
        _ => Err(invalid("this is not a USB/IP request")),
    }
}

struct Out(Vec<u8>);

impl Out {
    fn u16(&mut self, value: u16) -> &mut Self {
        self.0.extend(value.to_be_bytes());
        self
    }

    fn u32(&mut self, value: u32) -> &mut Self {
        self.0.extend(value.to_be_bytes());
        self
    }

    fn text(&mut self, text: &str, size: usize) -> &mut Self {
        let end = self.0.len() + size;
        self.0.extend(text.bytes().take(size - 1));
        self.0.resize(end, 0);
        self
    }

    fn card(&mut self, card: &Card) -> &mut Self {
        self.text(&format!("/sys/devices/usbridge/{}", card.id), 256).text(&card.id, 32);
        // Bus and device number: nothing is told by them here.
        self.u32(8).u32(1).u32(card.speed).u16(card.vendor).u16(card.product).u16(card.release);
        self.0.extend(card.class);
        self.0.extend([card.configuration, card.configurations, card.interfaces.len() as u8]);
        self
    }
}

pub fn list<'a>(cards: impl Iterator<Item = &'a Card> + Clone) -> Vec<u8> {
    let mut out = Out(Vec::new());
    out.u16(VERSION).u16(TELL_LIST).u32(0).u32(cards.clone().count() as u32);
    for card in cards.clone() {
        out.card(card);
        out.0.extend(card.interfaces.iter().flat_map(|[a, b, c]| [*a, *b, *c, 0]));
    }
    // More than USB/IP knows, for our broker; others stop reading before it.
    for [page, usage] in cards.map(|c| c.hid_usage) {
        out.u16(page).u16(usage);
    }
    out.0
}

pub fn import(card: Option<&Card>) -> Vec<u8> {
    let mut out = Out(Vec::new());
    out.u16(VERSION).u16(TELL_IMPORT);
    match card {
        Some(card) => out.u32(0).card(card),
        None => out.u32(1),
    };
    out.0
}

/// What an answer needs of the request.
#[derive(Clone, Copy)]
pub struct Asked {
    pub seq: u32,
    to_host: bool,
    length: u32,
    packet_count: i32,
}

impl From<&Urb> for Asked {
    fn from(urb: &Urb) -> Self {
        Self { seq: urb.seq, to_host: urb.to_host, length: urb.data.len() as u32, packet_count: urb.packet_count }
    }
}

pub fn submitted(asked: Asked, reply: &Reply) -> Vec<u8> {
    // Stray data after an answer to "out" would be taken for the next one.
    let data = if asked.to_host { reply.data.as_slice() } else { &[] };
    let actual = if asked.packet_count > 0 {
        reply.packets.iter().map(|p| p.actual).sum()
    } else if asked.to_host {
        data.len() as u32
    } else if reply.status == 0 {
        asked.length
    } else {
        0
    };
    let mut out = Out(Vec::with_capacity(48 + data.len() + reply.packets.len() * 16));
    out.u32(SUBMITTED).u32(asked.seq).u32(0).u32(0).u32(0).u32(reply.status.cast_unsigned()).u32(actual).u32(0);
    out.u32(asked.packet_count.max(-1).cast_unsigned()).u32(reply.packets.iter().filter(|p| p.status != 0).count() as u32).u32(0).u32(0);
    out.0.extend(data);
    for packet in &reply.packets {
        out.u32(packet.offset).u32(packet.length).u32(packet.actual).u32(packet.status.cast_unsigned());
    }
    out.0
}

/// The host waits for as many packets as it sent.
pub fn none_moved(mut packets: Vec<Packet>) -> Vec<Packet> {
    for packet in &mut packets {
        (packet.actual, packet.status) = (0, NOT_MOVED);
    }
    packets
}

pub fn unlinked(seq: u32) -> Vec<u8> {
    let mut out = Out(Vec::with_capacity(48));
    out.u32(UNLINKED).u32(seq).u32(0).u32(0).u32(0).u32(RESET.cast_unsigned());
    out.0.resize(48, 0);
    out.0
}

/// The other side, for tests.
#[cfg(test)]
pub mod host {
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    pub struct Host(pub DuplexStream);

    impl Host {
        pub async fn ask(&mut self, code: u16, id: Option<&str>) {
            let mut out = super::Out(Vec::new());
            out.u16(super::VERSION).u16(code).u32(0);
            if let Some(id) = id {
                out.text(id, 32);
            }
            self.0.write_all(&out.0).await.unwrap();
        }

        /// The card without the head, or None if it is refused.
        pub async fn import(&mut self, id: &str) -> Option<Vec<u8>> {
            self.ask(super::ASK_IMPORT, Some(id)).await;
            let mut head = [0; 8];
            self.0.read_exact(&mut head).await.unwrap();
            if head[7] != 0 {
                return None;
            }
            let mut card = vec![0; 312];
            self.0.read_exact(&mut card).await.unwrap();
            Some(card)
        }

        pub async fn list(&mut self) -> Vec<u8> {
            self.ask(super::ASK_LIST, None).await;
            let mut all = Vec::new();
            self.0.read_to_end(&mut all).await.unwrap();
            all
        }

        pub async fn submit(&mut self, seq: u32, endpoint: u32, to_host: bool, length: u32, setup: [u8; 8], data: &[u8]) {
            let mut out = super::Out(Vec::new());
            out.u32(super::SUBMIT).u32(seq).u32(0).u32(to_host.into()).u32(endpoint).u32(0).u32(length).u32(0).u32(u32::MAX).u32(0);
            out.0.extend(setup);
            out.0.extend(data);
            self.0.write_all(&out.0).await.unwrap();
        }

        pub async fn unlink(&mut self, seq: u32, of: u32) {
            let mut out = super::Out(Vec::new());
            out.u32(super::UNLINK).u32(seq).u32(0).u32(0).u32(0).u32(of);
            out.0.resize(48, 0);
            self.0.write_all(&out.0).await.unwrap();
        }

        /// Kind, number, status and data.
        pub async fn answer(&mut self) -> (u32, u32, i32, Vec<u8>) {
            let (kind, seq, status, length) = self.answer_out().await;
            let mut data = vec![0; if kind == super::SUBMITTED { length } else { 0 }];
            self.0.read_exact(&mut data).await.unwrap();
            (kind, seq, status, data)
        }

        /// Of a request that sent data: how much of it was taken.
        pub async fn answer_out(&mut self) -> (u32, u32, i32, usize) {
            let mut head = [0; 48];
            self.0.read_exact(&mut head).await.unwrap();
            let word = |at: usize| u32::from_be_bytes(head[at * 4..][..4].try_into().unwrap());
            (word(0), word(1), word(5).cast_signed(), word(6) as usize)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(words: [u32; 10], setup: [u8; 8]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_be_bytes()).chain(setup).collect()
    }

    #[tokio::test]
    async fn reads_requests() {
        let mut wire = head([1, 7, 0, 1, 0x81, 0, 32, 0, u32::MAX, 4], [0; 8]);
        wire.extend(head([1, 8, 0, 0, 2, 0, 3, 0, 0, 0], [0; 8]));
        wire.extend([1, 2, 3]);
        // Control: what the setup asks for counts too.
        wire.extend(head([1, 9, 0, 1, 0, 0, 255, 0, 0, 0], [0x80, 6, 0, 1, 0, 0, 18, 0]));
        wire.extend(head([1, 10, 0, 1, 3, 0, 8, 0, 1, 1], [0; 8]));
        wire.extend([0, 0, 0, 4, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0]);
        wire.extend(head([2, 11, 0, 0, 0, 7, 0, 0, 0, 0], [0; 8]));
        let mut from = wire.as_slice();
        let mut submitted = Vec::new();
        for _ in 0..4 {
            let Some(Command::Submit(urb)) = command(&mut from).await.unwrap() else { panic!("not a request") };
            submitted.push(urb);
        }
        assert_eq!((submitted[0].endpoint, submitted[0].to_host, submitted[0].length), (1, true, 32));
        assert_eq!((submitted[1].endpoint, submitted[1].to_host, submitted[1].data.as_slice()), (2, false, [1, 2, 3].as_slice()));
        assert_eq!((submitted[2].endpoint, submitted[2].length), (0, 18));
        assert_eq!(submitted[3].packets, [Packet { offset: 4, length: 5, ..Packet::default() }]);
        assert_eq!(command(&mut from).await.unwrap(), Some(Command::Unlink { seq: 11, of: 7 }));
        assert_eq!(command(&mut from).await.unwrap(), None);
    }

    #[tokio::test]
    async fn refuses_what_would_fill_the_memory() {
        for wrong in [[1, 1, 0, 0, 1, 0, u32::MAX, 0, 0, 0], [1, 1, 0, 1, 1, 0, 8, 0, 100_000, 0], [5, 1, 0, 0, 0, 0, 0, 0, 0, 0]] {
            assert!(command(&mut head(wrong, [0; 8]).as_slice()).await.is_err());
        }
    }

    #[test]
    fn answers_as_the_host_expects() {
        let word = |wire: &[u8], at: usize| u32::from_be_bytes(wire[at * 4..][..4].try_into().unwrap());
        // What was sent out does not come back.
        let out = Urb { seq: 3, data: vec![1; 5], ..Urb::default() };
        let wire = submitted((&out).into(), &Reply { data: vec![9], ..Reply::default() });
        assert_eq!((wire.len(), word(&wire, 1), word(&wire, 6)), (48, 3, 5));
        let packets = vec![Packet { length: 4, actual: 2, ..Packet::default() }, Packet { offset: 4, length: 4, ..Packet::default() }];
        let iso = Urb { to_host: true, packet_count: 2, packets: packets.clone(), ..Urb::default() };
        let wire = submitted((&iso).into(), &Reply { data: vec![7, 8], packets: packets.clone(), ..Reply::default() });
        assert_eq!((wire.len(), word(&wire, 6), word(&wire, 8), word(&wire, 9)), (48 + 2 + 32, 2, 2, 0));
        assert!(none_moved(packets).iter().all(|p| p.actual == 0 && p.status == NOT_MOVED));
        assert_eq!(unlinked(4).len(), 48);
    }
}
