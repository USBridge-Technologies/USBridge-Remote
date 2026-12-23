//! How a machine's address becomes one this process can connect to.

use futures_util::future::{BoxFuture, FutureExt, ready};

pub trait Router: Send + Sync {
    /// `None` when there is no way to `host` right now.
    fn route<'a>(&'a self, host: &'a str) -> BoxFuture<'a, Option<String>>;
}

/// Uses every address as it is.
pub struct Direct;

impl Router for Direct {
    fn route<'a>(&'a self, host: &'a str) -> BoxFuture<'a, Option<String>> {
        ready(Some(host.to_owned())).boxed()
    }
}
