//! A page goes where its browser goes: through the computer's own Tailscale,
//! if that is on.

use std::{path::PathBuf, sync::Arc};

use futures_util::future::{BoxFuture, FutureExt, ready};
use url::Url;
use usbridge_core::route::Router;
use usbridge_rt::Handle;

use super::{Login, Status};

/// Nothing has to be passed on here.
pub enum Forward {}

pub struct Tailnet;

impl Tailnet {
    pub fn new(_: PathBuf, _: Handle) -> Self {
        Self
    }

    pub fn status(&self) -> Status {
        Status::System
    }

    pub fn login(&self, _: Option<&Url>) -> Option<Login> {
        Some(Login { name: String::new(), system: true })
    }

    pub fn ask_system(self: &Arc<Self>, _: impl FnOnce() + Send + 'static) {}

    pub fn log_out(&self, _: Option<&Url>) {}

    pub fn can_start_quietly(&self, _: Option<&Url>) -> bool {
        false
    }

    pub fn turn_on(self: &Arc<Self>, _: Option<Url>, changed: impl Fn(Status) + Send + Sync + 'static) {
        changed(Status::System);
    }

    pub fn turn_off(&self) {}
}

impl Router for Tailnet {
    fn route<'a>(&'a self, host: &'a str) -> BoxFuture<'a, Option<String>> {
        ready(Some(host.to_owned())).boxed()
    }
}
