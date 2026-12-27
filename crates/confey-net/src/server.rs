// SPDX-License-Identifier: GPL-3.0-or-later

//! Host-side UDP server loop around a [`Listener`].

use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::client::is_timeout;
use crate::listener::{Event, Listener};
use crate::{Error, MAX_DATAGRAM};

/// How often the loop wakes up to check for timeouts and the stop flag.
const TICK: Duration = Duration::from_millis(20);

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

    /// Runs until `stop` is set, passing every event to `on_event`.
    pub fn run(&mut self, stop: &AtomicBool, mut on_event: impl FnMut(Event)) -> Result<(), Error> {
        let mut buf = [0; MAX_DATAGRAM];
        while !stop.load(Ordering::Relaxed) {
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
}
