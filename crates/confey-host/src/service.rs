// SPDX-License-Identifier: GPL-3.0-or-later

//! Runs the host: network server, pairing, and the virtual gamepad.

use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use confey_net::discovery::Advertiser;
use confey_net::{DEFAULT_TIMEOUT, Event, Listener, PairingToken, PublicKey, Server};

use crate::backend::InputBackend;
use crate::bridge::Bridge;
use crate::store::{Store, StoreError};

/// How long a pairing QR code stays valid.
pub const PAIRING_TTL: Duration = Duration::from_secs(300);

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Net(#[from] confey_net::Error),
}

pub struct Options {
    pub bind: SocketAddr,
    /// Instance name shown to phones that browse the network.
    pub name: String,
    /// When set, one new phone may pair with this token for [`PAIRING_TTL`].
    pub pairing: Option<PairingToken>,
}

/// Runs until `stop` is set. `on_ready` receives the bound address and the
/// host key as soon as the server accepts connections.
pub fn serve<B: InputBackend>(
    store: &Store,
    backend: B,
    options: Options,
    on_ready: impl FnOnce(SocketAddr, &PublicKey),
    stop: &AtomicBool,
) -> Result<(), ServiceError> {
    let identity = store.load_or_create_identity()?;
    let mut listener = Listener::new(identity.clone(), store.paired()?, DEFAULT_TIMEOUT);
    if let Some(token) = options.pairing {
        listener.start_pairing(token, Instant::now(), PAIRING_TTL);
    }
    let mut server = Server::bind(options.bind, listener)?;
    let addr = server.local_addr()?;

    let _advertiser = match Advertiser::start(&options.name, addr.port(), &identity.public()) {
        Ok(advertiser) => Some(advertiser),
        Err(err) => {
            tracing::warn!("mDNS advertising failed, phones must use the pairing QR code: {err}");
            None
        }
    };
    on_ready(addr, &identity.public());

    let mut bridge = Bridge::new(backend);
    let (_commands, commands) = std::sync::mpsc::channel();
    let result = server.run(stop, &commands, |event| handle(&mut bridge, store, event));
    // Leaving with a phone connected must still release the pad.
    if let Err(err) = bridge.handle(Event::Disconnected) {
        tracing::warn!("releasing the gamepad on shutdown failed: {err}");
    }
    Ok(result?)
}

fn handle<B: InputBackend>(bridge: &mut Bridge<B>, store: &Store, event: Event) {
    match &event {
        Event::Paired(key) => {
            tracing::info!("paired new device {}", key.fingerprint());
            if let Err(err) = store.add_paired(key) {
                tracing::error!("could not save paired device {}: {err}", key.fingerprint());
            }
        }
        Event::Connected(key) => tracing::info!("device {} connected", key.fingerprint()),
        Event::Disconnected => tracing::info!("device disconnected"),
        Event::Rejected(key) => {
            tracing::warn!("refused unpaired device {}", key.fingerprint());
        }
        Event::Data(_) => {}
    }
    if let Err(err) = bridge.handle(event) {
        tracing::warn!("gamepad update failed: {err}");
    }
}
