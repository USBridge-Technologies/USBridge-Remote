//! Copies an image to the card of a KVM.

use std::{sync::{Arc, atomic::{AtomicU64, Ordering}}, time::Duration};

use futures_util::StreamExt;
use reqwest::{Body, Method};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::{AgentClient, ApiError};

/// A large image over a slow network.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(12 * 3600);

impl AgentClient {
    /// Copies an image to the KVM's card. `sent` counts what has gone out.
    /// It is read twice: its hash is signed, so that nobody on the way can put
    /// another image in its place.
    pub async fn upload_image(&self, name: &str, mut file: tokio::fs::File, size: u64, sent: Arc<AtomicU64>) -> Result<(), ApiError> {
        const PATH: &str = "/api/iso/upload";
        const PIECE: usize = 256 << 10;
        let boundary = hex::encode(rand::random::<[u8; 16]>());
        let quoted = name.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A");
        let head = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{quoted}\"\r\nContent-Type: application/octet-stream\r\n\r\n");
        let tail = format!("\r\n--{boundary}--\r\n");
        let unreadable = |error: std::io::Error| ApiError::Refused { status: 0, message: format!("The image cannot be read: {error}") };
        let mut hash = Sha256::new_with_prefix(&head);
        let mut piece = vec![0; PIECE];
        loop {
            match file.read(&mut piece).await.map_err(unreadable)? {
                0 => break,
                read => hash.update(&piece[..read]),
            }
        }
        let uri = format!("{PATH}?_sha256={}", hex::encode(hash.chain_update(&tail).finalize()));
        file.rewind().await.map_err(unreadable)?;
        let length = (head.len() + tail.len()) as u64 + size;
        let pieces = futures_util::stream::try_unfold((file, sent), |(mut file, sent)| async move {
            let mut piece = vec![0; PIECE];
            let read = file.read(&mut piece).await?;
            piece.truncate(read);
            sent.fetch_add(read as u64, Ordering::Relaxed);
            Ok::<_, std::io::Error>((read > 0).then_some((piece, (file, sent))))
        });
        let whole = futures_util::stream::iter([Ok(head.into_bytes())]).chain(pieces).chain(futures_util::stream::iter([Ok(tail.into_bytes())]));
        let request = self.signed(Method::POST, &uri, &[]).header("X-File-Size", size).timeout(UPLOAD_TIMEOUT);
        let request = request.header("Content-Type", format!("multipart/form-data; boundary={boundary}")).header("Content-Length", length).body(Body::wrap_stream(whole));
        self.send::<Value>(request).await.map(drop)
    }
}
