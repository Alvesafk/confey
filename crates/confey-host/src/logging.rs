// SPDX-License-Identifier: GPL-3.0-or-later

use confey_proto::PadState;

use crate::backend::{BackendError, InputBackend};

/// Logs what a real pad would receive. For development without the driver.
#[derive(Default)]
pub struct LogBackend;

impl InputBackend for LogBackend {
    fn plug_in(&mut self) -> Result<(), BackendError> {
        tracing::info!("virtual pad plugged in (log backend)");
        Ok(())
    }

    fn unplug(&mut self) {
        tracing::info!("virtual pad unplugged (log backend)");
    }

    fn submit(&mut self, state: &PadState) -> Result<(), BackendError> {
        tracing::debug!(?state, "pad state");
        Ok(())
    }
}
