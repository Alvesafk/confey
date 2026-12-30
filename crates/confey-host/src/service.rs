// SPDX-License-Identifier: GPL-3.0-or-later

//! Runs the host: network server, pairing, and the virtual gamepad.

use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use confey_net::discovery::Advertiser;
use confey_net::{Command, DEFAULT_TIMEOUT, Event, Listener, PublicKey, Server};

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
}

/// What the running host reports to whoever started it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    /// The server accepts connections. Always the first event.
    Ready {
        addr: SocketAddr,
        key: PublicKey,
    },
    /// A new device presented the pairing token and was saved.
    Paired(PublicKey),
    Connected(PublicKey),
    Disconnected,
    /// An unpaired device tried to connect.
    Rejected(PublicKey),
    /// Something went wrong that did not stop the host, such as a gamepad driver error.
    Warning(String),
    /// The host stopped on its own because of this error.
    Failed(String),
}

/// Runs until `stop` is set, applying `commands` as they arrive.
pub fn serve<B: InputBackend>(
    store: &Store,
    backend: B,
    options: Options,
    commands: &Receiver<Command>,
    mut on_event: impl FnMut(HostEvent),
    stop: &AtomicBool,
) -> Result<(), ServiceError> {
    let identity = store.load_or_create_identity()?;
    let listener = Listener::new(identity.clone(), store.paired()?, DEFAULT_TIMEOUT);
    let mut server = Server::bind(options.bind, listener)?;
    let addr = server.local_addr()?;

    let _advertiser = match Advertiser::start(&options.name, addr.port(), &identity.public()) {
        Ok(advertiser) => Some(advertiser),
        Err(err) => {
            on_event(HostEvent::Warning(format!(
                "mDNS advertising failed, phones must use the pairing QR code: {err}"
            )));
            None
        }
    };
    on_event(HostEvent::Ready {
        addr,
        key: identity.public(),
    });

    let mut bridge = Bridge::new(backend);
    let result = server.run(stop, commands, |event| {
        handle(&mut bridge, store, event, &mut on_event);
    });
    // Leaving with a phone connected must still release the pad.
    if let Err(err) = bridge.handle(Event::Disconnected) {
        on_event(HostEvent::Warning(format!(
            "releasing the gamepad on shutdown failed: {err}"
        )));
    }
    Ok(result?)
}

fn handle<B: InputBackend>(
    bridge: &mut Bridge<B>,
    store: &Store,
    event: Event,
    on_event: &mut impl FnMut(HostEvent),
) {
    match &event {
        Event::Paired(key) => match store.add_paired(key) {
            Ok(()) => on_event(HostEvent::Paired(*key)),
            Err(err) => on_event(HostEvent::Warning(format!(
                "could not save paired device {}: {err}",
                key.fingerprint()
            ))),
        },
        Event::Connected(key) => on_event(HostEvent::Connected(*key)),
        Event::Disconnected => on_event(HostEvent::Disconnected),
        Event::Rejected(key) => on_event(HostEvent::Rejected(*key)),
        Event::Data(_) => {}
    }
    if let Err(err) = bridge.handle(event) {
        on_event(HostEvent::Warning(format!("gamepad update failed: {err}")));
    }
}
