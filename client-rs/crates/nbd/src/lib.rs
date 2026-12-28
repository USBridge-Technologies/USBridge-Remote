//! The server side of NBD, the network block device of Linux
//! (<https://github.com/NetworkBlockDevice/nbd/blob/master/doc/proto.md>).
//! It has one image, and nobody can write to it.

use std::{fs::File, io, path::Path, sync::Arc};

use tokio::{io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader}, task::spawn_blocking};

const MAGIC: u64 = 0x4e42_444d_4147_4943;
const WANTS: u64 = 0x4948_4156_454f_5054;
const ANSWERS: u64 = 0x0003_e889_0455_65a9;
const REQUEST: u32 = 0x2560_9513;
const REPLY: u32 = 0x6744_6698;

/// Of the handshake, for both sides.
const FIXED_NEW_STYLE: u16 = 1;
const NO_ZEROES: u16 = 2;
/// Read only, and several connections see the same.
const DISK: u16 = 1 | 1 << 1 | 1 << 8;

const MOST_OPTION: u32 = 64 << 10;
/// What Linux asks for at most.
const MOST_READ: u32 = 32 << 20;

const EPERM: u32 = 1;
const EIO: u32 = 5;
const EINVAL: u32 = 22;

/// Clones are the same file.
#[derive(Clone)]
pub struct Image {
    file: Arc<File>,
    size: u64,
}

#[cfg(windows)]
fn read_at(file: &File, buffer: &mut [u8], at: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buffer, at)
}

#[cfg(unix)]
fn read_at(file: &File, buffer: &mut [u8], at: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buffer, at)
}

impl Image {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let about = file.metadata()?;
        if !about.is_file() || about.len() == 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "it is empty"));
        }
        Ok(Self { file: Arc::new(file), size: about.len() })
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// `head`, and the data after it.
    async fn read(&self, head: Vec<u8>, at: u64, length: usize) -> io::Result<Vec<u8>> {
        let file = self.file.clone();
        spawn_blocking(move || {
            let mut all = head;
            let mut done = all.len();
            all.resize(done + length, 0);
            let start = done;
            while done < all.len() {
                match read_at(&file, &mut all[done..], at + (done - start) as u64) {
                    // It has become shorter.
                    Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                    Ok(n) => done += n,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(error),
                }
            }
            Ok(all)
        })
        .await
        .map_err(io::Error::other)?
    }
}

/// Serves one client until it leaves.
pub async fn serve(stream: impl AsyncRead + AsyncWrite, image: &Image) -> io::Result<()> {
    let (from, mut to) = tokio::io::split(stream);
    let mut from = BufReader::new(from);
    if greet(&mut from, &mut to, image).await? { answer(&mut from, &mut to, image).await } else { Ok(()) }
}

/// Whether the client wants the image now.
async fn greet(from: &mut (impl AsyncRead + Unpin), to: &mut (impl AsyncWrite + Unpin), image: &Image) -> io::Result<bool> {
    const EXPORT_NAME: u32 = 1;
    const ABORT: u32 = 2;
    const LIST: u32 = 3;
    const INFO: u32 = 6;
    const GO: u32 = 7;

    const ACK: u32 = 1;
    const SERVER: u32 = 2;
    const INFORMATION: u32 = 3;
    const UNSUPPORTED: u32 = 1 << 31 | 1;
    const INVALID: u32 = 1 << 31 | 3;

    fn reply(option: u32, kind: u32, data: &[u8]) -> Vec<u8> {
        [ANSWERS.to_be_bytes().as_slice(), &option.to_be_bytes(), &kind.to_be_bytes(), &(data.len() as u32).to_be_bytes(), data].concat()
    }

    to.write_all(&[MAGIC.to_be_bytes().as_slice(), &WANTS.to_be_bytes(), &(FIXED_NEW_STYLE | NO_ZEROES).to_be_bytes()].concat()).await?;
    to.flush().await?;
    let flags = from.read_u32().await?;
    let about = [image.size.to_be_bytes().as_slice(), &DISK.to_be_bytes()].concat();
    loop {
        if from.read_u64().await? != WANTS {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "this is not an NBD client"));
        }
        let (option, length) = (from.read_u32().await?, from.read_u32().await?);
        if length > MOST_OPTION {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut data = vec![0; length as usize];
        from.read_exact(&mut data).await?;
        // There is one image here, whatever name it is asked by.
        let answer = match option {
            EXPORT_NAME => {
                let zeroes = if flags & u32::from(NO_ZEROES) == 0 { 124 } else { 0 };
                to.write_all(&[about.as_slice(), &vec![0; zeroes]].concat()).await?;
                to.flush().await?;
                return Ok(true);
            }
            ABORT => {
                // It may be gone already.
                let _ = to.write_all(&reply(option, ACK, &[])).await;
                return Ok(false);
            }
            LIST if data.is_empty() => [reply(option, SERVER, &0u32.to_be_bytes()), reply(option, ACK, &[])].concat(),
            LIST => reply(option, INVALID, &[]),
            INFO | GO => {
                let export = [[0, 0].as_slice(), &about].concat();
                // The least, the best and the most to ask for at once.
                let blocks = [[0, 3].as_slice(), &[512u32, 4096, MOST_READ].map(u32::to_be_bytes).concat()].concat();
                [reply(option, INFORMATION, &export), reply(option, INFORMATION, &blocks), reply(option, ACK, &[])].concat()
            }
            _ => reply(option, UNSUPPORTED, &[]),
        };
        to.write_all(&answer).await?;
        to.flush().await?;
        if option == GO {
            return Ok(true);
        }
    }
}

async fn answer(from: &mut (impl AsyncRead + Unpin), to: &mut (impl AsyncWrite + Unpin), image: &Image) -> io::Result<()> {
    const READ: u16 = 0;
    const WRITE: u16 = 1;
    const LEAVE: u16 = 2;
    const FLUSH: u16 = 3;
    const TRIM: u16 = 4;
    const WRITE_ZEROES: u16 = 6;

    loop {
        match from.read_u32().await {
            Ok(REQUEST) => {}
            // Gone without a word.
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error),
            Ok(_) => return Err(io::ErrorKind::InvalidData.into()),
        }
        let (_flags, kind) = (from.read_u16().await?, from.read_u16().await?);
        let (cookie, at, length) = (from.read_u64().await?, from.read_u64().await?, from.read_u32().await?);
        let head = |error: u32| [REPLY.to_be_bytes().as_slice(), &error.to_be_bytes(), &cookie.to_be_bytes()].concat();
        let reply = match kind {
            READ if length > MOST_READ || at.checked_add(length.into()).is_none_or(|end| end > image.size) => head(EINVAL),
            READ => image.read(head(0), at, length as usize).await.unwrap_or_else(|_| head(EIO)),
            WRITE => {
                // It comes along whether it is wanted or not.
                tokio::io::copy(&mut (&mut *from).take(length.into()), &mut tokio::io::sink()).await?;
                head(EPERM)
            }
            LEAVE => return Ok(()),
            FLUSH => head(0),
            TRIM | WRITE_ZEROES => head(EPERM),
            _ => head(EINVAL),
        };
        to.write_all(&reply).await?;
        to.flush().await?;
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tokio::io::{DuplexStream, duplex};

    use super::*;

    fn data() -> Vec<u8> {
        (0..10_000u32).flat_map(u32::to_le_bytes).collect()
    }

    async fn connect(flags: u32) -> DuplexStream {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(&data()).unwrap();
        let image = Image::open(file.path()).unwrap();
        let (mut near, far) = duplex(1 << 20);
        tokio::spawn(async move {
            let _file = file;
            serve(far, &image).await
        });
        let mut hello = [0; 18];
        near.read_exact(&mut hello).await.unwrap();
        assert_eq!(&hello, b"NBDMAGICIHAVEOPT\0\x03");
        near.write_u32(flags).await.unwrap();
        near
    }

    async fn option(stream: &mut DuplexStream, option: u32, data: &[u8]) {
        stream.write_all(&[WANTS.to_be_bytes().as_slice(), &option.to_be_bytes(), &(data.len() as u32).to_be_bytes(), data].concat()).await.unwrap();
    }

    async fn reply(stream: &mut DuplexStream) -> (u32, u32, Vec<u8>) {
        assert_eq!(stream.read_u64().await.unwrap(), ANSWERS);
        let (option, kind, length) = (stream.read_u32().await.unwrap(), stream.read_u32().await.unwrap(), stream.read_u32().await.unwrap());
        let mut data = vec![0; length as usize];
        stream.read_exact(&mut data).await.unwrap();
        (option, kind, data)
    }

    async fn request(stream: &mut DuplexStream, kind: u16, at: u64, length: u32, data: &[u8]) {
        stream.write_all(&[REQUEST.to_be_bytes().as_slice(), &[0, 0], &kind.to_be_bytes(), &7u64.to_be_bytes(), &at.to_be_bytes(), &length.to_be_bytes(), data].concat()).await.unwrap();
    }

    async fn result(stream: &mut DuplexStream) -> u32 {
        assert_eq!(stream.read_u32().await.unwrap(), REPLY);
        let error = stream.read_u32().await.unwrap();
        assert_eq!(stream.read_u64().await.unwrap(), 7);
        error
    }

    #[tokio::test]
    async fn a_client_of_today_reads_the_image() {
        let mut stream = connect(3).await;
        // Structured replies are not known here; the client goes on without.
        option(&mut stream, 8, &[]).await;
        assert_eq!(reply(&mut stream).await, (8, 1 << 31 | 1, Vec::new()));
        option(&mut stream, 7, b"\0\0\0\x05a.iso\0\0").await;
        let (_, kind, about) = reply(&mut stream).await;
        assert_eq!((kind, about), (3, [[0, 0].as_slice(), &40_000u64.to_be_bytes(), &[1, 3]].concat()));
        assert_eq!(reply(&mut stream).await.2.len(), 14);
        assert_eq!(reply(&mut stream).await, (7, 1, Vec::new()));

        request(&mut stream, 0, 4001, 9000, &[]).await;
        assert_eq!(result(&mut stream).await, 0);
        let mut read = vec![0; 9000];
        stream.read_exact(&mut read).await.unwrap();
        assert_eq!(read, data()[4001..13_001]);
        // Beyond the end, and at a place that is none.
        for (at, length) in [(39_999, 2), (u64::MAX, 2), (0, u32::MAX)] {
            request(&mut stream, 0, at, length, &[]).await;
            assert_eq!(result(&mut stream).await, EINVAL);
        }
        // What was to be written does not get in the way of what follows.
        request(&mut stream, 1, 0, 5, b"virus").await;
        assert_eq!(result(&mut stream).await, EPERM);
        request(&mut stream, 3, 0, 0, &[]).await;
        assert_eq!(result(&mut stream).await, 0);
        request(&mut stream, 2, 0, 0, &[]).await;
        assert_eq!(stream.read(&mut [0; 1]).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn an_old_client_reads_it_too() {
        for (flags, length) in [(1, 134), (3, 10)] {
            let mut stream = connect(flags).await;
            option(&mut stream, 1, b"").await;
            let mut about = vec![0; length];
            stream.read_exact(&mut about).await.unwrap();
            assert_eq!(about[..10], *[40_000u64.to_be_bytes().as_slice(), &[1, 3]].concat());
            request(&mut stream, 0, 4, 4, &[]).await;
            assert_eq!((result(&mut stream).await, stream.read_u32_le().await.unwrap()), (0, 1));
        }
    }

    #[tokio::test]
    async fn others_are_sent_away() {
        let mut stream = connect(1).await;
        stream.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
        assert_eq!(stream.read(&mut [0; 1]).await.unwrap(), 0);
        let mut stream = connect(1).await;
        option(&mut stream, 2, &[]).await;
        assert_eq!(reply(&mut stream).await, (2, 1, Vec::new()));
        assert_eq!(stream.read(&mut [0; 1]).await.unwrap(), 0);
    }
}
