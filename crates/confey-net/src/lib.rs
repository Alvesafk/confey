// SPDX-License-Identifier: GPL-3.0-or-later

//! Encrypted transport and sessions for confey.

pub mod identity;

pub use identity::{Identity, PublicKey};

/// Noise handshake used between phone and host. The phone already knows the
/// host key (from the pairing QR code), so the `IK` pattern fits.
pub(crate) const NOISE_PARAMS: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid key")]
    InvalidKey,
    #[error("noise error: {0}")]
    Noise(#[from] snow::Error),
}
