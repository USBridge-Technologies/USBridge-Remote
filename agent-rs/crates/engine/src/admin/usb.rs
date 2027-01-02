//! USB devices of guests.

use std::io;

use axum::{Json, Router, extract::State, routing::{get, post}};
use usbridge_agent_host::usbip;

use super::{Engined, Routes, answers::{Done, done, told}};

/// The user has to answer the system for some of it; the window asks how it
/// goes.
pub(super) fn usb() -> Routes {
    fn later(what: &'static str, work: impl Future<Output = io::Result<()>> + Send + 'static) -> Json<Done> {
        tokio::spawn(async move {
            if let Err(error) = work.await {
                tracing::warn!(target: "usb", %error, "{what}");
            }
        });
        Json(Done {})
    }
    Router::new()
        .route("/token/usb-driver-status", get(async |State(e): Engined| Json(e.usb_state().await)))
        .route("/token/enable-usb-broker", post(async |State(e): Engined| told(done(e.enable_usb()))))
        .route("/token/install-usb-driver", post(async |State(e): Engined| later("the USB driver is not installed", async move { e.install_usb_driver().await })))
        .route("/token/grant-usb-attach", post(async || {
            later("USB devices still need a password", async { tokio::task::spawn_blocking(usbip::allow_attach).await.map_err(io::Error::other)? })
        }))
}
