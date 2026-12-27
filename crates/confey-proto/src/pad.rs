// SPDX-License-Identifier: GPL-3.0-or-later

//! Xbox 360 gamepad state.
//!
//! Button bits follow the XUSB report layout so the host can pass them to the
//! virtual device without translation.

use serde::{Deserialize, Serialize};

/// Bit set of pressed buttons, using the XUSB bit positions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Buttons(pub u16);

impl Buttons {
    pub const DPAD_UP: Self = Self(0x0001);
    pub const DPAD_DOWN: Self = Self(0x0002);
    pub const DPAD_LEFT: Self = Self(0x0004);
    pub const DPAD_RIGHT: Self = Self(0x0008);
    pub const START: Self = Self(0x0010);
    pub const BACK: Self = Self(0x0020);
    pub const LEFT_THUMB: Self = Self(0x0040);
    pub const RIGHT_THUMB: Self = Self(0x0080);
    pub const LEFT_SHOULDER: Self = Self(0x0100);
    pub const RIGHT_SHOULDER: Self = Self(0x0200);
    pub const GUIDE: Self = Self(0x0400);
    pub const A: Self = Self(0x1000);
    pub const B: Self = Self(0x2000);
    pub const X: Self = Self(0x4000);
    pub const Y: Self = Self(0x8000);

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn set(&mut self, other: Self, pressed: bool) {
        if pressed {
            self.0 |= other.0;
        } else {
            self.0 &= !other.0;
        }
    }
}

impl core::ops::BitOr for Buttons {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// Analog stick position. Y is positive when pushed up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stick {
    pub x: i16,
    pub y: i16,
}

/// Complete state of one gamepad. Sent in full so a lost packet never
/// leaves a button stuck.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadState {
    pub buttons: Buttons,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_stick: Stick,
    pub right_stick: Stick,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_state_is_neutral() {
        let state = PadState::default();
        assert_eq!(state.buttons, Buttons(0));
        assert_eq!(state.left_stick, Stick { x: 0, y: 0 });
    }

    #[test]
    fn set_and_clear_buttons() {
        let mut buttons = Buttons::default();
        buttons.set(Buttons::A, true);
        buttons.set(Buttons::DPAD_UP, true);
        assert!(buttons.contains(Buttons::A | Buttons::DPAD_UP));
        buttons.set(Buttons::A, false);
        assert!(!buttons.contains(Buttons::A));
        assert!(buttons.contains(Buttons::DPAD_UP));
    }
}
