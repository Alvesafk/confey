// SPDX-License-Identifier: GPL-3.0-or-later

//! Encrypted transport and sessions for confey.

pub mod client;
pub mod discovery;
pub mod identity;
pub mod keyfile;
pub mod listener;
pub mod pairing;
pub mod server;
pub mod session;
pub mod wire;

pub use client::Client;
pub use identity::{Identity, PublicKey};
pub use listener::{DEFAULT_TIMEOUT, Event, Handled, Listener};
pub use pairing::{PairingInvite, PairingToken};
pub use server::{Command, Server};
pub use session::{PendingInitiator, Session, accept, initiate};

/// Noise handshake used between phone and host. The phone already knows the
/// host key (from the pairing QR code), so the `IK` pattern fits.
pub(crate) const NOISE_PARAMS: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid key")]
    InvalidKey,
    #[error("invalid pairing token")]
    InvalidToken,
    #[error("invalid pairing invite")]
    InvalidInvite,
    #[error("no randomness available")]
    Random,
    #[error("malformed datagram")]
    Malformed,
    #[error("no reply from host")]
    Timeout,
    #[error("discovery error: {0}")]
    Discovery(#[from] mdns_sd::Error),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("replayed or reordered datagram")]
    Replay,
    #[error("noise error: {0}")]
    Noise(#[from] snow::Error),
}

/// Receive buffer size; confey datagrams are far smaller than this.
pub(crate) const MAX_DATAGRAM: usize = 2048;
