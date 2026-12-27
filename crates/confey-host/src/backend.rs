// SPDX-License-Identifier: GPL-3.0-or-later

use confey_proto::PadState;

#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error("virtual gamepad driver error: {0}")]
    Driver(String),
    #[error("no virtual gamepad is plugged in")]
    NotPluggedIn,
}

/// A virtual Xbox 360 gamepad that games can see.
///
/// The pad appears to the system on [`plug_in`](Self::plug_in) and disappears
/// on [`unplug`](Self::unplug), so games notice phones coming and going.
pub trait InputBackend {
    fn plug_in(&mut self) -> Result<(), BackendError>;
    fn unplug(&mut self);
    fn submit(&mut self, state: &PadState) -> Result<(), BackendError>;
}
