// SPDX-License-Identifier: GPL-3.0-or-later

//! Phone-side logic for confey. The Android app drives this crate and only
//! draws the UI and reads touches.

mod connection;
mod hosts;
mod link;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use confey_net::discovery::browse;
use confey_net::keyfile::{self, StoreError};
use confey_net::{Client, Identity, PairingInvite, PublicKey};

pub use connection::Connection;
use connection::Reconnect;
pub use hosts::SavedHost;
pub use link::{Link, Timing};

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Net(#[from] confey_net::Error),
    #[error("this QR code is not a confey pairing invite")]
    InvalidInvite,
    #[error("the invite has no address; connect to the PC over the same Wi-Fi first")]
    NoAddress,
    #[error("invalid address: {0}")]
    InvalidAddress(String),
    #[error("could not reach the PC at any address")]
    Unreachable,
    #[error("the connection is closed")]
    Closed,
}

/// A PC found on the network by mDNS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundHost {
    pub name: String,
    pub addrs: Vec<SocketAddr>,
    pub fingerprint: String,
    /// True when this phone has already paired with that PC.
    pub paired: bool,
}

/// Entry point: owns this phone's identity and the PCs it has paired with.
pub struct ConfeyClient {
    dir: PathBuf,
    identity: Identity,
    timing: Timing,
}

impl ConfeyClient {
    /// `dir` is the app's private storage; it is created if missing.
    pub fn new(dir: impl AsRef<Path>) -> Result<Self, ClientError> {
        Self::with_timing(dir, Timing::default())
    }

    /// Like [`ConfeyClient::new`], with custom reconnect timing for its connections.
    pub fn with_timing(dir: impl AsRef<Path>, timing: Timing) -> Result<Self, ClientError> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir).map_err(|source| keyfile::io_error(&dir, source))?;
        let identity = keyfile::load_or_create_identity(&dir)?;
        Ok(Self {
            dir,
            identity,
            timing,
        })
    }

    /// Lists PCs answering on the network within `wait`.
    pub fn discover(&self, wait: Duration) -> Result<Vec<FoundHost>, ClientError> {
        let saved = hosts::load(&self.dir)?;
        Ok(browse(wait)?
            .into_iter()
            .map(|found| FoundHost {
                paired: saved
                    .iter()
                    .any(|host| host.key.fingerprint() == found.fingerprint),
                name: found.name,
                addrs: found.addrs,
                fingerprint: found.fingerprint,
            })
            .collect())
    }

    pub fn saved_hosts(&self) -> Result<Vec<SavedHost>, ClientError> {
        hosts::load(&self.dir)
    }

    pub fn forget(&self, host: &PublicKey) -> Result<bool, ClientError> {
        hosts::remove(&self.dir, host)
    }

    /// Pairs with the PC that showed `invite_uri` as a QR code, then connects.
    pub fn pair(&self, invite_uri: &str, name: &str) -> Result<Connection, ClientError> {
        let invite = PairingInvite::from_uri(invite_uri).map_err(|_| ClientError::InvalidInvite)?;
        if invite.addrs.is_empty() {
            return Err(ClientError::NoAddress);
        }
        let (client, addr) = first_reachable(&invite.addrs, |addr| {
            Client::pair(&self.identity, &invite.host, &invite.token, addr)
        })?;
        hosts::save(&self.dir, SavedHost::new(invite.host, name, addr))?;
        let reconnect = self.reconnector(invite.host, addr, &invite.addrs);
        Ok(Connection::start(client, reconnect, self.timing))
    }

    /// Connects to a PC this phone already paired with.
    pub fn connect(
        &self,
        host: &PublicKey,
        addrs: &[SocketAddr],
    ) -> Result<Connection, ClientError> {
        let (client, addr) =
            first_reachable(addrs, |addr| Client::connect(&self.identity, host, addr))?;
        hosts::touch(&self.dir, host, addr)?;
        let reconnect = self.reconnector(*host, addr, addrs);
        Ok(Connection::start(client, reconnect, self.timing))
    }

    /// Tries the last good address, then every known one, then mDNS, because
    /// the PC may have come back with a different IP.
    fn reconnector(&self, host: PublicKey, reached: SocketAddr, known: &[SocketAddr]) -> Reconnect {
        let dir = self.dir.clone();
        let identity = self.identity.clone();
        let known = known.to_vec();
        let discovery_wait = self.timing.discovery_wait;
        let last_good = Mutex::new(reached);
        Box::new(move |cancelled| {
            let mut tried = Vec::new();
            let mut candidates = vec![*last_good.lock().unwrap()];
            candidates.extend(saved_addr(&dir, &host));
            candidates.extend(&known);
            let mut found = reach(&identity, &host, &candidates, &mut tried, cancelled);
            if found.is_none() && !discovery_wait.is_zero() && !cancelled() {
                let discovered: Vec<SocketAddr> = browse(discovery_wait)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|pc| pc.fingerprint == host.fingerprint())
                    .flat_map(|pc| pc.addrs)
                    .collect();
                found = reach(&identity, &host, &discovered, &mut tried, cancelled);
            }
            let (client, addr) = found.ok_or(if cancelled() {
                ClientError::Closed
            } else {
                ClientError::Unreachable
            })?;
            *last_good.lock().unwrap() = addr;
            // A failed write only means the next app start tries an old address first.
            let _ = hosts::touch(&dir, &host, addr);
            Ok(client)
        })
    }
}

fn saved_addr(dir: &Path, host: &PublicKey) -> Option<SocketAddr> {
    hosts::load(dir)
        .ok()?
        .into_iter()
        .find(|saved| saved.key == *host)?
        .last_addr
}

/// Connects to the first address that answers, skipping ones already `tried`.
fn reach(
    identity: &Identity,
    host: &PublicKey,
    addrs: &[SocketAddr],
    tried: &mut Vec<SocketAddr>,
    cancelled: &dyn Fn() -> bool,
) -> Option<(Client, SocketAddr)> {
    for &addr in addrs {
        if cancelled() {
            return None;
        }
        if tried.contains(&addr) {
            continue;
        }
        tried.push(addr);
        if let Ok(client) = Client::connect(identity, host, addr) {
            return Some((client, addr));
        }
    }
    None
}

fn first_reachable(
    addrs: &[SocketAddr],
    mut try_addr: impl FnMut(SocketAddr) -> Result<Client, confey_net::Error>,
) -> Result<(Client, SocketAddr), ClientError> {
    for &addr in addrs {
        match try_addr(addr) {
            Ok(client) => return Ok((client, addr)),
            // A stale address answers with "refused" or not at all; try the next one.
            Err(confey_net::Error::Timeout | confey_net::Error::Io(_)) => continue,
            Err(err) => return Err(err.into()),
        }
    }
    Err(ClientError::Unreachable)
}
