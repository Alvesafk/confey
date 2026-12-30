// SPDX-License-Identifier: GPL-3.0-or-later

//! Host-side UDP server loop around a [`Listener`].

use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use crate::client::is_timeout;
use crate::identity::PublicKey;
use crate::listener::{Event, Listener};
use crate::pairing::PairingToken;
use crate::{Error, MAX_DATAGRAM};

/// How often the loop wakes up to check for timeouts and the stop flag.
const TICK: Duration = Duration::from_millis(20);

/// Changes applied to a running [`Server`].
#[derive(Debug)]
pub enum Command {
    /// Lets one new device pair with `token` for `ttl`. Replaces any earlier token.
    StartPairing {
        token: PairingToken,
        ttl: Duration,
    },
    CancelPairing,
    /// Forgets the device and cuts its connection if it has one.
    Unpair(PublicKey),
}

pub struct Server {
    socket: UdpSocket,
    listener: Listener,
}

impl Server {
    pub fn bind(addr: SocketAddr, listener: Listener) -> Result<Self, Error> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_read_timeout(Some(TICK))?;
        Ok(Self { socket, listener })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, Error> {
        Ok(self.socket.local_addr()?)
    }

    /// Runs until `stop` is set, applying `commands` as they arrive and passing every event to `on_event`.
    pub fn run(
        &mut self,
        stop: &AtomicBool,
        commands: &Receiver<Command>,
        mut on_event: impl FnMut(Event),
    ) -> Result<(), Error> {
        let mut buf = [0; MAX_DATAGRAM];
        while !stop.load(Ordering::Relaxed) {
            while let Ok(command) = commands.try_recv() {
                self.apply(command).into_iter().for_each(&mut on_event);
            }
            match self.socket.recv_from(&mut buf) {
                Ok((len, from)) => {
                    let handled = self
                        .listener
                        .handle_datagram(from, &buf[..len], Instant::now());
                    if let Some(reply) = handled.reply {
                        self.socket.send_to(&reply, from)?;
                    }
                    handled.events.into_iter().for_each(&mut on_event);
                }
                Err(err) if is_timeout(&err) => {}
                Err(err) => return Err(err.into()),
            }
            self.listener
                .poll_timeout(Instant::now())
                .into_iter()
                .for_each(&mut on_event);
        }
        Ok(())
    }

    fn apply(&mut self, command: Command) -> Vec<Event> {
        match command {
            Command::StartPairing { token, ttl } => {
                self.listener.start_pairing(token, Instant::now(), ttl);
                Vec::new()
            }
            Command::CancelPairing => {
                self.listener.cancel_pairing();
                Vec::new()
            }
            Command::Unpair(key) => self.listener.unpair(&key),
        }
    }
}
