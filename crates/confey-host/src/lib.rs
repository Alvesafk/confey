// SPDX-License-Identifier: GPL-3.0-or-later

//! Host side of confey: applies phone input to a virtual gamepad.

pub mod backend;
pub mod bridge;
pub mod logging;
pub mod service;
pub mod store;
#[cfg(windows)]
pub mod vigem;

pub use backend::{BackendError, InputBackend};
pub use bridge::Bridge;
pub use store::{Store, StoreError};
