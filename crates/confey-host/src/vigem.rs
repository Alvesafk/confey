// SPDX-License-Identifier: GPL-3.0-or-later

//! Virtual Xbox 360 gamepad through the ViGEmBus driver.

use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use confey_proto::PadState;
use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};

use crate::backend::{BackendError, InputBackend};

/// The first `wait_ready` right after plugging in sometimes fails, so retry briefly.
const READY_ATTEMPTS: u32 = 100;
const READY_RETRY_DELAY: Duration = Duration::from_millis(10);

/// Even once ready, the driver refuses updates (error 259) while Windows
/// enumerates the new pad. Measured: 19 of 20 first updates failed with no
/// wait and none failed from 5 ms on, so wait 20 ms.
const SETTLE_DELAY: Duration = Duration::from_millis(20);

pub struct ViGEmBackend {
    client: Arc<Client>,
    pad: Option<Xbox360Wired<Arc<Client>>>,
}

impl ViGEmBackend {
    /// Fails if the ViGEmBus driver is not installed.
    pub fn connect() -> Result<Self, BackendError> {
        let client = Client::connect().map_err(driver_error)?;
        Ok(Self {
            client: Arc::new(client),
            pad: None,
        })
    }
}

impl InputBackend for ViGEmBackend {
    fn plug_in(&mut self) -> Result<(), BackendError> {
        if self.pad.is_some() {
            return Ok(());
        }
        let mut pad = Xbox360Wired::new(self.client.clone(), TargetId::XBOX360_WIRED);
        pad.plugin().map_err(driver_error)?;
        let mut last = None;
        for _ in 0..READY_ATTEMPTS {
            match pad.wait_ready() {
                Ok(()) => {
                    sleep(SETTLE_DELAY);
                    self.pad = Some(pad);
                    return Ok(());
                }
                Err(err) => last = Some(err),
            }
            sleep(READY_RETRY_DELAY);
        }
        Err(driver_error(last.expect("at least one attempt was made")))
    }

    fn unplug(&mut self) {
        if let Some(mut pad) = self.pad.take() {
            let _ = pad.unplug();
        }
    }

    fn submit(&mut self, state: &PadState) -> Result<(), BackendError> {
        let pad = self.pad.as_mut().ok_or(BackendError::NotPluggedIn)?;
        pad.update(&to_xgamepad(state)).map_err(driver_error)
    }
}

fn driver_error(err: vigem_client::Error) -> BackendError {
    BackendError::Driver(format!("{err:?}"))
}

/// Button bits already follow the XUSB layout, so they pass through unchanged.
fn to_xgamepad(state: &PadState) -> XGamepad {
    XGamepad {
        buttons: XButtons {
            raw: state.buttons.0,
        },
        left_trigger: state.left_trigger,
        right_trigger: state.right_trigger,
        thumb_lx: state.left_stick.x,
        thumb_ly: state.left_stick.y,
        thumb_rx: state.right_stick.x,
        thumb_ry: state.right_stick.y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use confey_proto::{Buttons, Stick};

    #[test]
    fn maps_every_field() {
        let state = PadState {
            buttons: Buttons::A | Buttons::DPAD_UP | Buttons::RIGHT_SHOULDER,
            left_trigger: 1,
            right_trigger: 2,
            left_stick: Stick { x: -3, y: 4 },
            right_stick: Stick { x: 5, y: -6 },
        };
        let pad = to_xgamepad(&state);
        assert_eq!(pad.buttons.raw, 0x1201);
        assert_eq!((pad.left_trigger, pad.right_trigger), (1, 2));
        assert_eq!((pad.thumb_lx, pad.thumb_ly), (-3, 4));
        assert_eq!((pad.thumb_rx, pad.thumb_ry), (5, -6));
    }

    #[test]
    #[ignore = "needs the ViGEmBus driver"]
    fn plugs_in_submits_and_unplugs() {
        let mut backend = ViGEmBackend::connect().unwrap();
        assert!(matches!(
            backend.submit(&PadState::default()),
            Err(BackendError::NotPluggedIn)
        ));
        backend.plug_in().unwrap();
        backend.plug_in().unwrap();
        backend
            .submit(&PadState {
                buttons: Buttons::A,
                ..PadState::default()
            })
            .unwrap();
        backend.unplug();
        assert!(matches!(
            backend.submit(&PadState::default()),
            Err(BackendError::NotPluggedIn)
        ));
    }
}
