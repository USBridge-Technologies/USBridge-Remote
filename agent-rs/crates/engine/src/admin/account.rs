//! The license, the account, and updates of the streamers.

use axum::{Json, Router, body::Bytes, extract::State, routing::{get, post}};
use serde::Deserialize;
use serde_json::json;

use super::{Engined, Routes, answers::{Done, done, parse, told}};
use crate::streamer::kind::Kind;

/// What takes long goes on after the answer: the window asks how it goes.
pub(super) fn account() -> Routes {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct What {
        value: String,
        old_identifier: String,
    }
    let updates = Kind::ALL.into_iter().fold(Router::new(), |routes: Routes, kind| {
        routes.route(&format!("/token/check-{}-update", kind.id()), post(async move |State(e): Engined| {
            e.update_streamer(kind);
            Json(Done {})
        }))
    });
    updates
        .route("/token/download-rustshine", post(async |State(e): Engined| {
            e.download_streamer(Kind::Usbridge);
            Json(Done {})
        }))
        .route("/token/snooze-streamer-update", post(async |State(e): Engined, body: Bytes| {
            let version: What = parse(&body)?;
            told(done(e.snooze_update(&version.value)))
        }))
        .route("/token/start-purchase", post(async |State(e): Engined, body: Bytes| {
            let tier: What = parse(&body)?;
            told(e.buy(&tier.value).await.map(|page| json!({ "value": page })))
        }))
        .route("/token/cancel-purchase", post(async |State(e): Engined| {
            e.stop_buying();
            Json(Done {})
        }))
        .route("/token/clear-license", post(async |State(e): Engined| told(done(e.forget_license()))))
        .route("/token/account-status", get(async |State(e): Engined| Json(e.account())))
        .route("/token/start-account-login", post(async |State(e): Engined| told(e.sign_in().await.map(|page| json!({ "value": page })))))
        .route("/token/cancel-account-login", post(async |State(e): Engined| {
            e.stop_signing_in();
            Json(Done {})
        }))
        .route("/token/logout-account", post(async |State(e): Engined| told(done(e.sign_out()))))
        .route("/token/refresh-account-licenses", post(async |State(e): Engined| {
            e.load_licenses().await;
            Json(Done {})
        }))
        .route("/token/rebind-license", post(async |State(e): Engined, body: Bytes| {
            let from: What = parse(&body)?;
            told(done(e.move_license_here(&from.old_identifier).await))
        }))
}
