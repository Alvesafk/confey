// SPDX-License-Identifier: GPL-3.0-or-later

//! A running host that front ends control: the command line and the window share it.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use confey_net::{Command, PairingInvite, PairingToken, PublicKey};

use crate::backend::{BackendError, InputBackend};
use crate::network::lan_addr;
use crate::service::{HostEvent, Options, PAIRING_TTL, ServiceError, serve};
use crate::store::{Device, Store, StoreError};

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(transparent)]
    Backend(#[from] BackendError),
    #[error(transparent)]
    Service(#[from] ServiceError),
    #[error("the host stopped before it was ready")]
    Stopped,
}

/// A pairing QR code that is valid until `expires_at`.
#[derive(Debug, Clone)]
pub struct PairingOffer {
    pub uri: String,
    pub expires_at: Instant,
}

pub struct HostHandle {
    addr: SocketAddr,
    key: PublicKey,
    store: Arc<Store>,
    commands: Sender<Command>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl HostHandle {
    /// Starts the host on its own thread and returns once it accepts connections.
    ///
    /// The backend is built on that thread, so drivers that cannot cross threads work.
    /// A missing driver shows up here as [`StartError::Backend`].
    pub fn start<B: InputBackend>(
        store: Arc<Store>,
        options: Options,
        make_backend: impl FnOnce() -> Result<B, BackendError> + Send + 'static,
        mut on_event: impl FnMut(HostEvent) + Send + 'static,
    ) -> Result<Self, StartError> {
        let (commands, command_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (store, stop) = (store.clone(), stop.clone());
            thread::spawn(move || {
                let backend = match make_backend() {
                    Ok(backend) => backend,
                    Err(err) => {
                        let _ = ready_tx.send(Err(StartError::Backend(err)));
                        return;
                    }
                };
                let mut ready = Some(ready_tx.clone());
                let result = serve(
                    &store,
                    backend,
                    options,
                    &command_rx,
                    |event| {
                        if let (HostEvent::Ready { addr, key }, Some(tx)) = (&event, ready.take()) {
                            let _ = tx.send(Ok((*addr, *key)));
                        }
                        on_event(event);
                    },
                    &stop,
                );
                if let Err(err) = result {
                    if ready.is_none() {
                        on_event(HostEvent::Failed(err.to_string()));
                    } else {
                        let _ = ready_tx.send(Err(StartError::Service(err)));
                    }
                }
            })
        };
        let (addr, key) = ready_rx.recv().map_err(|_| StartError::Stopped)??;
        Ok(Self {
            addr,
            key,
            store,
            commands,
            stop,
            thread: Some(thread),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn key(&self) -> PublicKey {
        self.key
    }

    /// Lets one new phone pair for [`PAIRING_TTL`], replacing any earlier offer.
    pub fn start_pairing(&self) -> Result<PairingOffer, confey_net::Error> {
        let token = PairingToken::generate()?;
        let invite = PairingInvite {
            host: self.key,
            token: token.clone(),
            addrs: lan_addr(self.addr.port()).into_iter().collect(),
        };
        let _ = self.commands.send(Command::StartPairing {
            token,
            ttl: PAIRING_TTL,
        });
        Ok(PairingOffer {
            uri: invite.to_uri(),
            expires_at: Instant::now() + PAIRING_TTL,
        })
    }

    pub fn cancel_pairing(&self) {
        let _ = self.commands.send(Command::CancelPairing);
    }

    /// Forgets the device for good and cuts its connection. Returns whether it was paired.
    pub fn unpair(&self, key: &PublicKey) -> Result<bool, StoreError> {
        let removed = self.store.remove_paired(key)?;
        let _ = self.commands.send(Command::Unpair(*key));
        Ok(removed)
    }

    pub fn devices(&self) -> Result<Vec<Device>, StoreError> {
        self.store.devices()
    }

    pub fn rename(&self, key: &PublicKey, name: Option<String>) -> Result<bool, StoreError> {
        self.store.rename(key, name)
    }

    pub fn stop(mut self) {
        self.shut_down();
    }

    fn shut_down(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for HostHandle {
    fn drop(&mut self) {
        self.shut_down();
    }
}
