//! UI-independent logic of the USBridge client.
//!
//! Wire and file formats match the Go client (`client/internal`), so both can
//! talk to the same agents and share one encrypted connections vault.

pub mod account;
pub mod activity;
pub mod api;
pub mod benchmark;
pub mod connection;
pub mod crypto;
pub mod deeplink;
pub mod device;
pub mod enroll;
pub mod fleet;
pub mod format;
pub mod game;
pub mod gamestream;
pub mod guests;
mod http;
pub mod invitation;
pub mod logs;
#[cfg(not(target_arch = "wasm32"))]
pub mod mcp;
#[cfg(any(target_arch = "wasm32", test))]
pub mod mcp_bridge;
pub mod redact;
pub mod route;
pub mod settings;
pub mod storage;
pub mod sync;
pub mod updates;
pub mod usb_setup;

#[cfg(test)]
mod testing;

/// Installs the process-wide TLS provider. Call once before any networking;
/// later calls are no-ops.
pub fn init_tls() {
    #[cfg(not(target_arch = "wasm32"))]
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

/// What an error comes down to, without the addresses its outer layers name.
pub(crate) fn root_cause(error: &dyn std::error::Error) -> String {
    let mut cause = error;
    while let Some(next) = cause.source() {
        cause = next;
    }
    cause.to_string()
}
