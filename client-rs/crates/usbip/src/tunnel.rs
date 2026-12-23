//! The way of a device between two computers is encrypted, with a key for
//! this device and this time only. Both sides make the key by themselves, of
//! the secret they share and a number one tells the other.

use std::{io, sync::Mutex, time::{Duration, Instant}};

use aes_gcm::{Aes256Gcm, KeyInit, aead::{Aead, Payload}};
use futures_util::{SinkExt, StreamExt};
use rand::RngCore;
use sha2::{Digest, Sha256};
use tokio::{io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex, split}, net::TcpStream, time::timeout};
use tokio_util::{bytes::{Bytes, BytesMut}, codec::{Framed, LengthDelimitedCodec}};

use crate::lock;

/// From the host, which connects, and from the device.
const FROM_HOST: &str = "i2r";
const FROM_DEVICE: &str = "r2i";
const HANDSHAKE: Duration = Duration::from_secs(10);
const VALID: Duration = Duration::from_secs(60);
const LARGEST: usize = 16 << 20;
const PIECE: usize = 64 << 10;
const NONCE: usize = 12;

pub type Key = [u8; 32];

fn hash(parts: &[&[u8]]) -> Key {
    Sha256::digest(parts.concat()).into()
}

/// The key for one device this time, and the number for the other side.
pub fn new_key(secret: &[u8], device: &str) -> (Key, [u8; 32]) {
    let mut number = [0; 32];
    rand::thread_rng().fill_bytes(&mut number);
    (key(secret, device, &number), number)
}

fn key(secret: &[u8], device: &str, number: &[u8]) -> Key {
    let session = hash(&[b"usbridge-usb-passthrough-v1", secret]);
    device_key(&session, device, number)
}

fn device_key(session: &Key, device: &str, number: &[u8]) -> Key {
    hash(&[b"usbridge-usb-tunnel-v1", session, device.as_bytes(), number])
}

fn lost(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, why)
}

/// One direction. Packets are numbered, so none can be left out, repeated or
/// exchanged.
struct Seal {
    cipher: Aes256Gcm,
    count: u64,
}

impl Seal {
    fn new(key: &Key, direction: &str) -> Self {
        let key = hash(&[b"usbridge-usb-aead-dir-v2", key, direction.as_bytes()]);
        Self { cipher: Aes256Gcm::new(&key.into()), count: 0 }
    }

    fn next(&self) -> ([u8; NONCE], [u8; 8]) {
        let count = (self.count + 1).to_le_bytes();
        let mut nonce = [0; NONCE];
        nonce[..8].copy_from_slice(&count);
        (nonce, count)
    }

    fn close(&mut self, plain: &[u8]) -> Bytes {
        let (nonce, count) = self.next();
        self.count += 1;
        let sealed = self.cipher.encrypt(&nonce.into(), Payload { msg: plain, aad: &count }).expect("it is far shorter than 64 GiB");
        [nonce.as_slice(), &sealed].concat().into()
    }

    fn open(&mut self, packet: &[u8]) -> io::Result<Vec<u8>> {
        let (nonce, count) = self.next();
        let sealed = packet.get(NONCE..).unwrap_or_default();
        let plain = self.cipher.decrypt(&nonce.into(), Payload { msg: sealed, aad: &count }).map_err(|_| lost("a packet is not genuine"))?;
        self.count += 1;
        Ok(plain)
    }
}

/// Keys that let somebody in, each once and not for long.
#[derive(Default)]
pub struct Keys(Mutex<Vec<(Key, Instant)>>);

impl Keys {
    pub fn add(&self, key: Key) {
        let mut keys = lock(&self.0);
        keys.retain(|(_, since)| since.elapsed() < VALID);
        keys.push((key, Instant::now()));
    }

    /// The key the first packet was made with, and what is in it.
    fn take(&self, packet: &[u8]) -> Option<(Key, Seal, Vec<u8>)> {
        let mut keys = lock(&self.0);
        keys.retain(|(_, since)| since.elapsed() < VALID);
        let (at, seal, plain) = keys.iter().enumerate().find_map(|(at, (key, _))| {
            let mut seal = Seal::new(key, FROM_HOST);
            let plain = seal.open(packet).ok()?;
            Some((at, seal, plain))
        })?;
        Some((keys.swap_remove(at).0, seal, plain))
    }
}

fn frames(stream: TcpStream) -> Framed<TcpStream, LengthDelimitedCodec> {
    LengthDelimitedCodec::builder().max_frame_length(LARGEST).new_framed(stream)
}

/// Lets a host in that has one of the keys. Gives back what carries the
/// data, which has to run, and the connection without the encryption.
pub async fn accept(stream: TcpStream, keys: &Keys) -> io::Result<(impl Future<Output = io::Result<()>>, DuplexStream)> {
    let mut frames = frames(stream);
    let first = timeout(HANDSHAKE, frames.next()).await?.ok_or(io::ErrorKind::UnexpectedEof)??;
    let (key, open, first) = keys.take(&first).ok_or_else(|| lost("it has no key for a device here"))?;
    let (near, far) = duplex(PIECE);
    Ok((carry(frames, near, Seal::new(&key, FROM_DEVICE), open, first), far))
}

/// Until one side is through.
async fn carry(frames: Framed<TcpStream, LengthDelimitedCodec>, plain: DuplexStream, mut close: Seal, mut open: Seal, first: Vec<u8>) -> io::Result<()> {
    let (mut sink, mut source) = frames.split();
    let (mut from, mut to) = split(plain);
    let out = async {
        let mut piece = BytesMut::with_capacity(PIECE);
        while from.read_buf(&mut piece).await? > 0 {
            sink.send(close.close(&piece)).await?;
            piece.clear();
        }
        sink.close().await
    };
    let back = async {
        if to.write_all(&first).await.is_err() {
            return Ok(());
        }
        while let Some(packet) = source.next().await {
            // The side here is through: the other direction tells the end.
            if to.write_all(&open.open(&packet?)?).await.is_err() {
                return Ok(());
            }
        }
        Ok(())
    };
    let mut out = std::pin::pin!(out);
    tokio::select! {
        done = &mut out => done,
        done = back => done,
    }
}

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;

    use super::*;
    use crate::{Export, gamepad::Gamepad};
    use std::{net::Ipv4Addr, sync::Arc};

    #[test]
    fn the_broker_makes_the_same_key() {
        // From the tests of the streamer and the client in Go.
        assert_eq!(hex::encode(device_key(&[0; 32], "1-92", &[0xaa, 0xbb])), "e3dc93cb3009e5d6b64803b9574e2a6ed45c9c81162c16c0c8bc1de57044002f");
    }

    #[test]
    fn packets_cannot_be_repeated() {
        let (mut close, mut open) = (Seal::new(&[1; 32], FROM_HOST), Seal::new(&[1; 32], FROM_HOST));
        let (one, two) = (close.close(b"one"), close.close(b"two"));
        assert_eq!(open.open(&one).unwrap(), b"one");
        assert!(open.open(&one).is_err() && open.open(b"").is_err());
        assert_eq!(open.open(&two).unwrap(), b"two");
    }

    #[test]
    fn a_key_opens_once_and_only_for_the_host() {
        let keys = Keys::default();
        keys.add([1; 32]);
        keys.add([2; 32]);
        assert!(keys.take(&Seal::new(&[2; 32], FROM_DEVICE).close(b"x")).is_none());
        let packet = Seal::new(&[2; 32], FROM_HOST).close(b"x");
        assert_eq!(keys.take(&packet).unwrap().2, b"x");
        assert!(keys.take(&packet).is_none());
    }

    #[tokio::test]
    async fn a_host_with_the_key_gets_the_device() {
        let keys = Arc::new(Keys::default());
        let export = Export::open((Ipv4Addr::LOCALHOST, 0).into(), vec![Gamepad::new("1").device("pad")], keys.clone()).await.unwrap();
        let (key, _) = new_key(b"secret", "pad");
        keys.add(key);
        let ask = [1, 0x11, 0x80, 5, 0, 0, 0, 0];
        for (secret, welcome) in [([9; 32], false), (key, true), (key, false)] {
            let mut host = frames(TcpStream::connect(export.address()).await.unwrap());
            host.send(Seal::new(&secret, FROM_HOST).close(&ask)).await.unwrap();
            let mut open = Seal::new(&secret, FROM_DEVICE);
            let mut told = Vec::new();
            while let Some(Ok(packet)) = host.next().await {
                told.extend(open.open(&packet).unwrap());
            }
            assert_eq!(told.starts_with(&[1, 0x11, 0, 5]), welcome);
        }
        let address = export.address();
        drop(export);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(TcpListener::bind(address).await.is_ok());
    }
}
