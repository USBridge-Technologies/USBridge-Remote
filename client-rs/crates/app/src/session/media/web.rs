//! Starts and ends the stream in a browser. The mouse over it is the app's.

use std::sync::{Arc, Mutex};

use usbridge_stream::{Channel, Event, Session, video::{VideoBackend, hdr_supported}};

use super::{Media, MediaError, Request, formats, shaking, window};
use crate::session::pads::Numbers;

/// Nothing runs beside it.
#[derive(Default)]
pub(super) struct Ends;

impl Media {
    pub async fn start(mut request: Request, listener: impl Fn(Event) + Send + Sync + 'static) -> Result<Arc<Self>, MediaError> {
        let overlay = window(&request)?;
        request.config.formats = formats(&request.video, hdr_supported());
        let pads = Arc::new(Mutex::new(Numbers::default()));
        let session = Session::open(&request.config, &overlay, shaking(pads.clone(), listener)).await?;
        Ok(Arc::new(Self::new(session, overlay, pads, request)))
    }

    pub fn channel(&self, label: &str) -> impl Future<Output = Option<Channel>> + Send + use<> {
        self.session.channel(label)
    }

    /// Whoever still holds it lets go by themselves.
    pub fn stop(self: Arc<Self>) {
        self.release_keys();
        self.overlay.set_visible(false);
        self.session.close();
    }
}
