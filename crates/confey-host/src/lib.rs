// SPDX-License-Identifier: GPL-3.0-or-later

//! Host side of confey: applies phone input to a virtual gamepad.

pub mod backend;
pub mod bridge;
pub mod handle;
pub mod logging;
pub mod network;
pub mod service;
pub mod store;
#[cfg(windows)]
pub mod vigem;

pub use backend::{BackendError, InputBackend};
pub use bridge::Bridge;
pub use handle::{HostHandle, PairingOffer, StartError};
pub use store::{Device, Store, StoreError};
