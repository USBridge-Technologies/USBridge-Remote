//! How a client tells the machine to fetch a device: the control connection
//! to the machine's USB broker. The device itself goes through [`crate::tunnel`].

use std::{io, time::Duration};

use futures_util::{SinkExt, StreamExt};
use rand::RngCore;
use tokio::{io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt}, time::timeout};
use tokio_util::bytes::Bytes;

use crate::{Device, descriptors::Descriptors, tunnel::{Frames, Seal, frames, hash, session_key}};

const HELLO: &[u8; 4] = b"UAE2";
const SALT: usize = 16;
const PATIENCE: Duration = Duration::from_secs(10);

const MAGIC: &[u8; 4] = b"USBP";
const VERSION: u8 = 1;
const CLIENT: u8 = 1;
/// The kinds of messages.
const HELLO_FROM_CLIENT: u8 = 1;
const HELLO_ANSWER: u8 = 2;
const ATTACH: u8 = 3;
const DETACH: u8 = 4;
const RESET: u8 = 8;

#[derive(Debug)]
pub enum AttachError {
    Io(io::Error),
    /// It speaks an earlier version of this, or something else.
    TooOld,
    /// The machine has no license for any of this.
    License,
    Refused(String),
}

impl std::fmt::Display for AttachError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "The machine's USB service does not answer: {error}."),
            Self::TooOld => f.write_str("The machine's USB service is too old. Update the agent there."),
            Self::License => f.write_str("The machine needs a license for this."),
            Self::Refused(why) => write!(f, "The machine refuses: {why}."),
        }
    }
}

impl std::error::Error for AttachError {}

impl From<io::Error> for AttachError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// The device the machine is to fetch, and where.
pub struct Offer<'a> {
    pub id: &'a str,
    pub vendor: u16,
    pub product: u16,
    pub known: &'a Descriptors,
    /// Of this computer, as the machine sees it.
    pub port: u16,
    /// From [`crate::tunnel::new_key`].
    pub number: [u8; 32],
}

impl<'a> Offer<'a> {
    pub fn of(device: &'a Device, port: u16, number: [u8; 32]) -> Self {
        let word = |at: usize| device.known.device.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        Self { id: device.id(), vendor: word(8), product: word(10), known: &device.known, port, number }
    }

    fn message(&self) -> Vec<u8> {
        let mut all = Vec::new();
        let text = |all: &mut Vec<u8>, text: &[u8]| {
            all.extend((text.len() as u32).to_be_bytes());
            all.extend(text);
        };
        text(&mut all, self.id.as_bytes());
        all.extend(self.vendor.to_be_bytes());
        all.extend(self.product.to_be_bytes());
        // The speed, which the machine learns with the device.
        all.push(3);
        text(&mut all, &self.known.device);
        text(&mut all, &self.known.configuration);
        // At the address this comes from.
        text(&mut all, b"");
        text(&mut all, self.port.to_string().as_bytes());
        text(&mut all, &self.number);
        message(ATTACH, &all)
    }
}

fn message(kind: u8, body: &[u8]) -> Vec<u8> {
    [MAGIC, [VERSION, kind, 0, 0].as_slice(), &(body.len() as u32).to_be_bytes(), body].concat()
}

/// Its kind and what is in it.
fn read(message: &[u8]) -> io::Result<(u8, &[u8])> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "this is not a message of a USB broker");
    let (head, body) = message.split_at_checked(12).ok_or_else(bad)?;
    let length = u32::from_be_bytes(head[8..].try_into().expect("four bytes")) as usize;
    if &head[..4] != MAGIC || head[4] != VERSION {
        return Err(bad());
    }
    Ok((head[5], body.get(..length).ok_or_else(bad)?))
}

fn direction(key: &[u8; 32], salts: &[u8], label: &str) -> Seal {
    Seal::with(&hash(&[b"usbridge-usb-aead-v2", key, salts, label.as_bytes()]))
}

/// The machine has the device for as long as this is there.
pub struct Link<S> {
    frames: Frames<S>,
    close: Seal,
    open: Seal,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Link<S> {
    pub async fn open(mut stream: S, secret: &[u8]) -> Result<Self, AttachError> {
        let mut salts = [0; 2 * SALT];
        rand::thread_rng().fill_bytes(&mut salts[..SALT]);
        let greeted = timeout(PATIENCE, async {
            stream.write_all(&[HELLO.as_slice(), &salts[..SALT]].concat()).await?;
            stream.read_exact(&mut salts[SALT..]).await
        });
        match greeted.await.map_err(io::Error::from)? {
            // An earlier one takes the greeting for nonsense and hangs up.
            Err(error) if matches!(error.kind(), io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted) => return Err(AttachError::TooOld),
            done => done?,
        };
        // It says so to anybody, in plain text.
        if salts[SALT..].starts_with(b"HTTP") {
            return Err(AttachError::License);
        }
        let key = session_key(secret);
        let mut link = Self { frames: frames(stream), close: direction(&key, &salts, "i2r"), open: direction(&key, &salts, "r2i") };
        link.send(&message(HELLO_FROM_CLIENT, &[CLIENT, VERSION])).await?;
        let answer = timeout(PATIENCE, link.next()).await.map_err(io::Error::from)??;
        match read(&answer)? {
            (HELLO_ANSWER, [0, _, _, _, _, why @ ..]) => Err(AttachError::Refused(String::from_utf8_lossy(why).into_owned())),
            (HELLO_ANSWER, [_, ..]) => Ok(link),
            _ => Err(AttachError::TooOld),
        }
    }

    async fn send(&mut self, message: &[u8]) -> io::Result<()> {
        self.frames.send(self.close.close(message)).await
    }

    async fn next(&mut self) -> io::Result<Vec<u8>> {
        let packet = self.frames.next().await.ok_or(io::ErrorKind::UnexpectedEof)??;
        self.open.open(&packet)
    }

    /// The key for the device has to be known to the tunnel by now.
    pub async fn attach(&mut self, offer: &Offer<'_>) -> io::Result<()> {
        self.send(&offer.message()).await
    }

    /// Until the machine lets go of the device.
    pub async fn ended(&mut self) {
        while let Ok(message) = self.next().await {
            if matches!(read(&message), Ok((DETACH | RESET, _))) {
                return;
            }
        }
    }

    /// Tells the machine to let go.
    pub async fn leave(mut self) {
        let _ = timeout(PATIENCE, async {
            self.send(&message(DETACH, &1u32.to_be_bytes())).await?;
            SinkExt::<Bytes>::close(&mut self.frames).await
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{DuplexStream, duplex};

    use super::*;

    /// The machine's side.
    async fn broker(mut stream: DuplexStream, secret: &[u8]) -> Link<DuplexStream> {
        let mut greeting = [0; 4 + SALT];
        stream.read_exact(&mut greeting).await.unwrap();
        assert_eq!(&greeting[..4], HELLO);
        let salts = [&greeting[4..], &[7; SALT]].concat();
        stream.write_all(&salts[SALT..]).await.unwrap();
        let key = session_key(secret);
        Link { frames: frames(stream), close: direction(&key, &salts, "r2i"), open: direction(&key, &salts, "i2r") }
    }

    #[tokio::test]
    async fn offers_a_device_and_takes_it_back() {
        let (near, far) = duplex(4096);
        let machine = tokio::spawn(async move {
            let mut link = broker(far, b"secret").await;
            assert_eq!(read(&link.next().await.unwrap()).unwrap(), (HELLO_FROM_CLIENT, [CLIENT, VERSION].as_slice()));
            link.send(&message(HELLO_ANSWER, &[1, 0, 0, 0, 5, b'a', b'g', b'e', b'n', b't'])).await.unwrap();
            let offer = link.next().await.unwrap();
            let left = link.next().await.unwrap();
            (offer, left)
        });
        let known = Descriptors { device: vec![18, 1], configuration: vec![9], strings: Vec::new() };
        let mut link = Link::open(near, b"secret").await.unwrap();
        link.attach(&Offer { id: "1-92", vendor: 0x056a, product: 0x0374, known: &known, port: 3240, number: [5; 32] }).await.unwrap();
        link.leave().await;
        let (offer, left) = machine.await.unwrap();
        let (kind, body) = read(&offer).unwrap();
        let expected = [b"\0\0\0\x041-92\x05\x6a\x03\x74\x03\0\0\0\x02\x12\x01\0\0\0\x01\x09\0\0\0\0\0\0\0\x043240\0\0\0\x20".as_slice(), &[5; 32]].concat();
        assert_eq!((kind, body), (ATTACH, expected.as_slice()));
        assert_eq!(read(&left).unwrap(), (DETACH, [0, 0, 0, 1].as_slice()));
    }

    #[tokio::test]
    async fn says_why_it_cannot() {
        let (near, mut far) = duplex(4096);
        far.write_all(b"HTTP/1.1 402 Payment Required\r\n\r\n").await.unwrap();
        assert!(matches!(Link::open(near, b"").await, Err(AttachError::License)));
        let (near, far) = duplex(4096);
        drop(far);
        assert!(Link::open(near, b"").await.is_err());
        let (near, far) = duplex(4096);
        tokio::spawn(async move {
            let mut link = broker(far, b"").await;
            link.next().await.unwrap();
            link.send(&message(HELLO_ANSWER, &[0, 0, 0, 0, 2, b'n', b'o'])).await.unwrap();
        });
        assert!(matches!(Link::open(near, b"").await, Err(AttachError::Refused(why)) if why == "no"));
    }

    #[test]
    fn broken_messages_are_refused() {
        assert!(read(b"USBP").is_err() && read(&message(1, b"x")[..12]).is_err());
        assert!(read(b"USBQ\x01\x01\0\0\0\0\0\0").is_err());
    }
}
