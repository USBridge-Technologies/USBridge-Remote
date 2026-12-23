//! An engine with something on every page.
#![allow(dead_code)]

use serde_json::{Value, json};
use usbridge_agent::ui::{Dialog, Page};
use usbridge_agent_admin::fake::Fake;

pub const PAGES: [(Page, &str); 8] = [
    (Page::Overview, "overview"),
    (Page::Access, "access"),
    (Page::Streaming, "streaming"),
    (Page::Apps, "apps"),
    (Page::Network, "network"),
    (Page::System, "permissions"),
    (Page::Account, "account"),
    (Page::Settings, "settings"),
];

/// The dialogs that open without anything filled in.
pub const DIALOGS: [(Dialog, &str); 8] = [
    (Dialog::Pin, "dialog-pin"),
    (Dialog::Moonlight, "dialog-moonlight"),
    (Dialog::Token, "dialog-token"),
    (Dialog::NewPin, "dialog-new-pin"),
    (Dialog::Address, "dialog-address"),
    (Dialog::StreamAddress, "dialog-stream-address"),
    (Dialog::Https, "dialog-https"),
    (Dialog::News, "dialog-news"),
];

pub fn fill(engine: &Fake) {
    let of = |value: Value| json!({ "value": value });
    let policy = |caps: u32, hid: bool| json!({ "caps": caps, "usb": { "allow_hid": hid } });
    let answers = [
        ("/ts/status", json!({ "Running": true, "LoggedIn": true, "Self": { "HostName": "studio-pc", "DNSName": "studio-pc.example-tailnet.ts.net.", "IP4": "100.64.0.7", "UserLogin": "owner@example.com" }, "Peers": [{ "HostName": "macbook", "Active": true, "CurAddr": "192.168.1.52:41641" }] })),
        ("/token/device-hostname", of("d-3f2a.device.example.com".into())),
        ("/token/entitlement-status", json!({ "linked": true, "tier": "pro", "expires_at": "2030-01-01T10:00:00Z", "active_backend": "rustshine", "rustshine_staged": true, "rustshine_version": "v1.9.0", "rustshine_available_version": "v1.9.1", "rustshine_update_offer": true, "sunshine_updatable": true, "sunshine_version": "v2026.12.1", "vibepollo_available": true, "vibepollo_staged": true, "vibepollo_version": "v1.4.2", "rubylight_available": true, "punktfunk_available": true, "webrtc_enabled": true })),
        ("/token/cert-status", json!({ "hostname": "d-3f2a.device.example.com", "letsEncrypt": true, "expiresAt": "2030-01-01T10:00:00Z" })),
        ("/token/access/budget", json!({ "used": 2, "limit": 10, "paid": true })),
        ("/token/access/list", json!([
            { "id": "a1", "label": "Anna", "local": true, "local_secret": "00ff", "policy": policy(0x67, true), "last_seen_at": 1_766_000_000 },
            { "id": "b2", "label": "Render farm support", "local": true, "local_secret": "00aa", "policy": policy(0x3, false), "expires_at": 1_893_500_000 },
            { "id": "c3", "label": "Old contractor", "local": true, "local_secret": "00bb", "policy": policy(0x5, false), "revoked_at": 1_700_000_000 },
        ])),
        ("/token/clients", json!([{ "name": "Living room TV", "uuid": "u1" }, { "name": "Steam Deck", "uuid": "u2" }])),
        ("/token/apps", json!([{ "name": "Desktop" }, { "name": "Steam", "detached": ["steam://open/bigpicture"] }, { "name": "DaVinci Resolve", "cmd": "C:\\Program Files\\Blackmagic Design\\DaVinci Resolve\\Resolve.exe" }])),
        ("/token/gpus", json!([{ "name": "NVIDIA GeForce RTX 4080", "vendor": "nvidia", "monitors": ["DELL U2723QE", "LG OLED"], "streaming": true }, { "name": "AMD Radeon Graphics", "vendor": "amd" }])),
        ("/token/nvidia-power-mode-supported", of(true.into())),
        ("/token/usb-driver-status", json!({ "available": true, "consent_given": true, "broker_alive": true, "vhci_driver": true, "attach_granted": true, "listen_port": 3240, "configured_port": 3240, "sessions": ["1-1"] })),
        ("/token/account-status", json!({ "logged_in": true, "email": "owner@example.com", "licenses": [{ "identifier": "PRO-7F3A-22C1", "status": "licensed", "tier": "pro", "on_this_device": true }, { "identifier": "PRO-91BD-08E4", "status": "licensed", "tier": "pro" }] })),
        ("/token/admin-credentials", json!({ "user": "admin", "pass": "sample" })),
        ("/token/security/status", json!({ "configured": true })),
        ("/perms/accessibility", of(true.into())),
        ("/perms/screen-recording", of(true.into())),
        ("/perms/one-picture", of(false.into())),
        ("/agent-update/news", json!([
            { "version": "4.0.0", "date": "January 2027", "items": [
                { "kind": "free", "points": [{ "title": { "en": "A new window", "uk": "Нове вікно" }, "body": { "en": "It looks and works like the client.", "uk": "Виглядає й працює як клієнт." } }] },
                { "kind": "pro", "points": [{ "title": { "en": "Pen tablets" }, "body": { "en": "Pressure and tilt arrive in the programs of this computer, whichever streamer is chosen." } }] },
            ] },
            { "version": "3.2.19", "date": "November 2026", "items": [{ "kind": "free", "points": [{ "title": { "en": "Your own Headscale" } }] }] },
        ])),
    ];
    for (path, answer) in answers {
        engine.set(path, answer);
    }
}

pub fn waiting(engine: &Fake) {
    engine.set("/token/guest-pending", json!([{ "share_id": "b2", "label": "Render farm support", "local": true, "state": "pending" }]));
}

pub fn guest(engine: &Fake) {
    engine.set("/token/access/active", json!([{ "share_id": "a1", "label": "Anna", "local": true, "state": "active", "started_at": "2026-12-23T09:12:00Z" }]));
}
