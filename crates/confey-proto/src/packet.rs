// SPDX-License-Identifier: GPL-3.0-or-later

//! Input packets and their wire encoding.

use serde::{Deserialize, Serialize};

use crate::pad::PadState;

/// First byte of every encoded packet. Bump on any incompatible change.
pub const PROTOCOL_VERSION: u8 = 1;

/// One snapshot of a gamepad, sent from the phone to the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputPacket {
    /// Increases with every packet; the host drops anything not newer than the last one seen.
    pub seq: u32,
    /// Sender clock in microseconds, used for latency measurements.
    pub timestamp_us: u64,
    pub pad_id: u8,
    pub state: PadState,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecodeError {
    Empty,
    VersionMismatch { expected: u8, found: u8 },
    Malformed(postcard::Error),
}

impl core::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Empty => write!(f, "empty packet"),
            Self::VersionMismatch { expected, found } => {
                write!(f, "protocol version {found}, expected {expected}")
            }
            Self::Malformed(err) => write!(f, "malformed packet: {err}"),
        }
    }
}

impl std::error::Error for DecodeError {}

impl InputPacket {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = vec![PROTOCOL_VERSION];
        postcard::to_io(self, &mut out).expect("writing to a Vec cannot fail");
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let (&version, body) = bytes.split_first().ok_or(DecodeError::Empty)?;
        if version != PROTOCOL_VERSION {
            return Err(DecodeError::VersionMismatch {
                expected: PROTOCOL_VERSION,
                found: version,
            });
        }
        postcard::from_bytes(body).map_err(DecodeError::Malformed)
    }
}

/// Whether `incoming` should be applied given the newest `seq` already applied.
/// Uses wrapping comparison so the counter can roll over.
pub fn is_newer(incoming: u32, last: u32) -> bool {
    incoming != last && incoming.wrapping_sub(last) < u32::MAX / 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::{Buttons, Stick};

    fn sample() -> InputPacket {
        InputPacket {
            seq: 42,
            timestamp_us: 1_700_000_000_000_000,
            pad_id: 0,
            state: PadState {
                buttons: Buttons::A | Buttons::DPAD_LEFT,
                left_trigger: 255,
                right_trigger: 10,
                left_stick: Stick {
                    x: -32768,
                    y: 32767,
                },
                right_stick: Stick { x: 1, y: -1 },
            },
        }
    }

    #[test]
    fn round_trips() {
        let packet = sample();
        assert_eq!(InputPacket::decode(&packet.encode()), Ok(packet));
    }

    #[test]
    fn encoded_size_stays_small() {
        assert!(sample().encode().len() <= 32);
    }

    #[test]
    fn rejects_empty_input() {
        assert_eq!(InputPacket::decode(&[]), Err(DecodeError::Empty));
    }

    #[test]
    fn rejects_other_versions() {
        let mut bytes = sample().encode();
        bytes[0] = PROTOCOL_VERSION + 1;
        assert_eq!(
            InputPacket::decode(&bytes),
            Err(DecodeError::VersionMismatch {
                expected: PROTOCOL_VERSION,
                found: PROTOCOL_VERSION + 1
            })
        );
    }

    #[test]
    fn rejects_truncated_input() {
        let bytes = sample().encode();
        assert!(matches!(
            InputPacket::decode(&bytes[..5]),
            Err(DecodeError::Malformed(_))
        ));
    }

    #[test]
    fn newer_handles_wraparound() {
        assert!(is_newer(5, 4));
        assert!(!is_newer(4, 5));
        assert!(!is_newer(5, 5));
        assert!(is_newer(0, u32::MAX));
    }
}
