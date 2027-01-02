//! The form in which an image goes to a KVM.

use std::{fmt::Display, time::Duration};

use sha2::{Digest, Sha256};

use super::ApiError;

/// A large image over a slow network.
pub(super) const UPLOAD_TIMEOUT: Duration = Duration::from_secs(12 * 3600);
/// Read at a time.
pub(super) const PIECE: usize = 256 << 10;

/// What goes before and after the image.
pub(super) struct Form {
    pub boundary: String,
    pub head: String,
    pub tail: String,
}

impl Form {
    pub fn of(name: &str) -> Self {
        let boundary = hex::encode(rand::random::<[u8; 16]>());
        let quoted = name.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A");
        let head = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{quoted}\"\r\nContent-Type: application/octet-stream\r\n\r\n");
        let tail = format!("\r\n--{boundary}--\r\n");
        Self { boundary, head, tail }
    }

    /// The address to send it to, with the hash of all of it.
    pub fn uri(hash: Sha256) -> String {
        format!("/api/iso/upload?_sha256={}", hex::encode(hash.finalize()))
    }
}

pub(super) fn unreadable(error: impl Display) -> ApiError {
    ApiError::Refused { status: 0, message: format!("The image cannot be read: {error}") }
}
