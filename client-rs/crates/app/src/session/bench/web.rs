//! Nothing tells a page when a frame came and when it was shown.

use std::sync::Arc;

use usbridge_core::{api::ApiError, benchmark::Figures};
use usbridge_stream::Window;

use super::{Audience, Plan, Stop};
use crate::{app::App, session::Target};

pub async fn run(_: &Arc<App>, _: &Arc<Target>, _: &Plan, _: Window, _: &Stop, _: &impl Audience) -> Result<Vec<Figures>, ApiError> {
    Err(ApiError::Unsupported)
}
