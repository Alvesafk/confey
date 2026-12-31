// SPDX-License-Identifier: GPL-3.0-or-later

//! Phone-side UDP client.

use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::sync::Mutex;
use std::time::Duration;

use crate::identity::{Identity, PublicKey};
use crate::pairing::PairingToken;
use crate::session::{Session, initiate};
use crate::wire::{self, DATA, HANDSHAKE_INIT, HANDSHAKE_REPLY};
use crate::{Error, MAX_DATAGRAM};

const HANDSHAKE_ATTEMPTS: u32 = 5;
const ATTEMPT_WAIT: Duration = Duration::from_millis(400);

/// One thread may block in [`Client::recv`] while another calls [`Client::send`].
pub struct Client {
    socket: UdpSocket,
    session: Mutex<Session>,
}

impl Client {
    /// Connects to an already paired host at `addr`, whose public key is `host`.
    pub fn connect(identity: &Identity, host: &PublicKey, addr: SocketAddr) -> Result<Self, Error> {
        Self::handshake(identity, host, addr, b"")
    }

    /// First connection to a host: presents the token from its pairing QR code.
    /// Afterwards the host remembers this device and [`Client::connect`] works.
    pub fn pair(
        identity: &Identity,
        host: &PublicKey,
        token: &PairingToken,
        addr: SocketAddr,
    ) -> Result<Self, Error> {
        Self::handshake(identity, host, addr, token.as_bytes())
    }

    /// Each attempt starts a fresh handshake, so a late reply to an earlier
    /// attempt cannot be mistaken for the current one.
    fn handshake(
        identity: &Identity,
        host: &PublicKey,
        addr: SocketAddr,
        prologue: &[u8],
    ) -> Result<Self, Error> {
        let bind: SocketAddr = if addr.is_ipv4() {
            ([0, 0, 0, 0], 0).into()
        } else {
            ([0u16; 8], 0).into()
        };
        let socket = UdpSocket::bind(bind)?;
        socket.connect(addr)?;
        socket.set_read_timeout(Some(ATTEMPT_WAIT))?;

        let mut buf = [0; MAX_DATAGRAM];
        for _ in 0..HANDSHAKE_ATTEMPTS {
            let (pending, first) = initiate(identity, host, prologue)?;
            socket.send(&wire::frame(HANDSHAKE_INIT, &first))?;
            let len = match socket.recv(&mut buf) {
                Ok(len) => len,
                Err(err) if is_timeout(&err) => continue,
                Err(err) => return Err(err.into()),
            };
            if let Some((&HANDSHAKE_REPLY, body)) = buf[..len].split_first()
                && let Ok(session) = pending.finish(body)
            {
                return Ok(Self {
                    socket,
                    session: Mutex::new(session),
                });
            }
        }
        Err(Error::Timeout)
    }

    /// Concurrent calls may reach the host out of order, and the host drops
    /// the older datagram, so callers that care must send from one place.
    pub fn send(&self, payload: &[u8]) -> Result<(), Error> {
        let sealed = self.session.lock().unwrap().seal(payload)?;
        self.socket.send(&wire::frame(DATA, &sealed))?;
        Ok(())
    }

    /// Waits up to `wait` for a payload from the host. `None` means nothing valid arrived.
    pub fn recv(&self, wait: Duration) -> Result<Option<Vec<u8>>, Error> {
        self.socket.set_read_timeout(Some(wait))?;
        let mut buf = [0; MAX_DATAGRAM];
        let len = match self.socket.recv(&mut buf) {
            Ok(len) => len,
            Err(err) if is_timeout(&err) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        Ok(match buf[..len].split_first() {
            Some((&DATA, body)) => self.session.lock().unwrap().open(body).ok(),
            _ => None,
        })
    }
}

pub(crate) fn is_timeout(err: &std::io::Error) -> bool {
    matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}
