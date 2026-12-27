// SPDX-License-Identifier: GPL-3.0-or-later

//! Wire protocol types for confey.

pub mod packet;
pub mod pad;

pub use packet::{DecodeError, InputPacket, PROTOCOL_VERSION, is_newer};
pub use pad::{Buttons, PadState, Stick};
