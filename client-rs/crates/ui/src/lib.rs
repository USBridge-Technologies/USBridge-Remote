//! The window, from `ui/app.slint`. That becomes more than 50 MB of Rust, which
//! takes minutes and gigabytes to compile: it has a crate of its own, so that
//! only a change of the window does it again.

slint::include_modules!();
