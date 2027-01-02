//! Copies an image to the card of a KVM.

use std::sync::{Arc, atomic::{AtomicU64, Ordering}};

use futures_util::StreamExt;
use reqwest::{Body, Method};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::{AgentClient, ApiError, form::{Form, PIECE, UPLOAD_TIMEOUT, unreadable}};

impl AgentClient {
    /// Copies an image to the KVM's card. `sent` counts what has gone out.
    /// It is read twice: its hash is signed, so that nobody on the way can put
    /// another image in its place.
    pub async fn upload_image(&self, name: &str, mut file: tokio::fs::File, size: u64, sent: Arc<AtomicU64>) -> Result<(), ApiError> {
        let Form { boundary, head, tail } = Form::of(name);
        let mut hash = Sha256::new_with_prefix(&head);
        let mut piece = vec![0; PIECE];
        loop {
            match file.read(&mut piece).await.map_err(unreadable)? {
                0 => break,
                read => hash.update(&piece[..read]),
            }
        }
        let uri = Form::uri(hash.chain_update(&tail));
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
