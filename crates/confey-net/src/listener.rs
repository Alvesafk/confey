// SPDX-License-Identifier: GPL-3.0-or-later

//! Host-side connection logic, independent of sockets.
//!
//! Feed it received datagrams and the current time; it returns what to send
//! back and what happened. One phone is connected at a time.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use crate::identity::{Identity, PublicKey};
use crate::session::{Session, accept};
use crate::wire::{self, DATA, HANDSHAKE_INIT, HANDSHAKE_REPLY};

/// Silence longer than this ends the connection.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// A device finished the handshake and sent its first valid datagram.
    Connected(PublicKey),
    /// Decrypted payload from the connected device.
    Data(Vec<u8>),
    /// The connection ended because nothing arrived within the timeout.
    Disconnected,
    /// A handshake came from a device that is not paired.
    Rejected(PublicKey),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Handled {
    /// Datagram to send back to the sender, if any.
    pub reply: Option<Vec<u8>>,
    pub events: Vec<Event>,
}

struct Active {
    session: Session,
    addr: SocketAddr,
    last_received: Instant,
}

struct Pending {
    session: Session,
    addr: SocketAddr,
}

pub struct Listener {
    identity: Identity,
    is_paired: Box<dyn Fn(&PublicKey) -> bool + Send>,
    timeout: Duration,
    active: Option<Active>,
    pending: Option<Pending>,
}

impl Listener {
    pub fn new(
        identity: Identity,
        is_paired: impl Fn(&PublicKey) -> bool + Send + 'static,
        timeout: Duration,
    ) -> Self {
        Self {
            identity,
            is_paired: Box::new(is_paired),
            timeout,
            active: None,
            pending: None,
        }
    }

    pub fn handle_datagram(&mut self, from: SocketAddr, datagram: &[u8], now: Instant) -> Handled {
        match datagram.split_first() {
            Some((&HANDSHAKE_INIT, body)) => self.handle_init(from, body),
            Some((&DATA, body)) => self.handle_data(from, body, now),
            _ => Handled::default(),
        }
    }

    /// Call periodically. Ends the connection once the timeout has passed.
    pub fn poll_timeout(&mut self, now: Instant) -> Vec<Event> {
        let expired = self
            .active
            .as_ref()
            .is_some_and(|active| now.duration_since(active.last_received) > self.timeout);
        if expired {
            self.active = None;
            vec![Event::Disconnected]
        } else {
            Vec::new()
        }
    }

    fn handle_init(&mut self, from: SocketAddr, body: &[u8]) -> Handled {
        // Failed handshakes get no reply, so the host cannot be used to amplify traffic.
        let Ok((reply, session)) = accept(&self.identity, body, b"") else {
            return Handled::default();
        };
        let peer = session.peer();
        if !(self.is_paired)(&peer) {
            return Handled {
                reply: None,
                events: vec![Event::Rejected(peer)],
            };
        }
        // A replayed handshake must not replace a live connection, so the new
        // session only takes over once it delivers a valid datagram.
        self.pending = Some(Pending {
            session,
            addr: from,
        });
        Handled {
            reply: Some(wire::frame(HANDSHAKE_REPLY, &reply)),
            events: Vec::new(),
        }
    }

    fn handle_data(&mut self, from: SocketAddr, body: &[u8], now: Instant) -> Handled {
        if let Some(active) = &mut self.active
            && let Ok(payload) = active.session.open(body)
        {
            active.addr = from;
            active.last_received = now;
            return Handled {
                reply: None,
                events: vec![Event::Data(payload)],
            };
        }
        self.promote_pending(from, body, now)
    }

    fn promote_pending(&mut self, from: SocketAddr, body: &[u8], now: Instant) -> Handled {
        let Some(mut pending) = self.pending.take_if(|pending| pending.addr == from) else {
            return Handled::default();
        };
        let Ok(payload) = pending.session.open(body) else {
            self.pending = Some(pending);
            return Handled::default();
        };
        let peer = pending.session.peer();
        self.active = Some(Active {
            session: pending.session,
            addr: pending.addr,
            last_received: now,
        });
        Handled {
            reply: None,
            events: vec![Event::Connected(peer), Event::Data(payload)],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{PendingInitiator, initiate};

    const TIMEOUT: Duration = Duration::from_millis(500);

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    struct Phone {
        session: Session,
    }

    fn listener(paired: Option<PublicKey>) -> (Listener, Identity) {
        let host = Identity::generate().unwrap();
        let listener = Listener::new(
            host.clone(),
            move |key| paired.is_none_or(|allowed| allowed == *key),
            TIMEOUT,
        );
        (listener, host)
    }

    fn start(phone: &Identity, host: &Identity) -> (PendingInitiator, Vec<u8>) {
        let (pending, first) = initiate(phone, &host.public(), b"").unwrap();
        (pending, wire::frame(HANDSHAKE_INIT, &first))
    }

    fn finish(pending: PendingInitiator, reply: &[u8]) -> Phone {
        assert_eq!(reply[0], HANDSHAKE_REPLY);
        Phone {
            session: pending.finish(&reply[1..]).unwrap(),
        }
    }

    fn data(phone: &mut Phone, payload: &[u8]) -> Vec<u8> {
        wire::frame(DATA, &phone.session.seal(payload).unwrap())
    }

    fn connect(listener: &mut Listener, host: &Identity, now: Instant) -> Phone {
        let phone_id = Identity::generate().unwrap();
        let (pending, init) = start(&phone_id, host);
        let reply = listener
            .handle_datagram(addr(1000), &init, now)
            .reply
            .unwrap();
        let mut phone = finish(pending, &reply);
        let first = data(&mut phone, b"hello");
        listener.handle_datagram(addr(1000), &first, now);
        phone
    }

    #[test]
    fn connects_after_first_valid_datagram() {
        let (mut listener, host) = listener(None);
        let phone_id = Identity::generate().unwrap();
        let now = Instant::now();
        let (pending, init) = start(&phone_id, &host);

        let handled = listener.handle_datagram(addr(1000), &init, now);
        assert!(
            handled.events.is_empty(),
            "no connection before data arrives"
        );

        let mut phone = finish(pending, &handled.reply.unwrap());
        let packet = data(&mut phone, b"press A");
        let handled = listener.handle_datagram(addr(1000), &packet, now);
        assert_eq!(
            handled.events,
            vec![
                Event::Connected(phone_id.public()),
                Event::Data(b"press A".to_vec())
            ]
        );
    }

    #[test]
    fn delivers_later_datagrams_as_data() {
        let (mut listener, host) = listener(None);
        let now = Instant::now();
        let mut phone = connect(&mut listener, &host, now);
        let packet = data(&mut phone, b"next");
        let handled = listener.handle_datagram(addr(1000), &packet, now);
        assert_eq!(handled.events, vec![Event::Data(b"next".to_vec())]);
    }

    #[test]
    fn rejects_unpaired_device_without_reply() {
        let allowed = Identity::generate().unwrap();
        let (mut listener, host) = listener(Some(allowed.public()));
        let intruder = Identity::generate().unwrap();
        let (_, init) = start(&intruder, &host);
        let handled = listener.handle_datagram(addr(1000), &init, Instant::now());
        assert_eq!(handled.reply, None);
        assert_eq!(handled.events, vec![Event::Rejected(intruder.public())]);
    }

    #[test]
    fn ignores_garbage_and_wrong_host_handshakes() {
        let (mut listener, _) = listener(None);
        let now = Instant::now();
        assert_eq!(
            listener.handle_datagram(addr(1), &[], now),
            Handled::default()
        );
        assert_eq!(
            listener.handle_datagram(addr(1), &[HANDSHAKE_INIT, 1, 2], now),
            Handled::default()
        );
        assert_eq!(
            listener.handle_datagram(addr(1), &[DATA, 1, 2], now),
            Handled::default()
        );
        let other_host = Identity::generate().unwrap();
        let (_, init) = start(&Identity::generate().unwrap(), &other_host);
        assert_eq!(
            listener.handle_datagram(addr(1), &init, now),
            Handled::default()
        );
    }

    #[test]
    fn times_out_after_silence() {
        let (mut listener, host) = listener(None);
        let now = Instant::now();
        connect(&mut listener, &host, now);
        assert!(listener.poll_timeout(now + TIMEOUT).is_empty());
        assert_eq!(
            listener.poll_timeout(now + TIMEOUT + Duration::from_millis(1)),
            vec![Event::Disconnected]
        );
        assert!(
            listener
                .poll_timeout(now + Duration::from_secs(5))
                .is_empty()
        );
    }

    #[test]
    fn traffic_keeps_the_connection_alive() {
        let (mut listener, host) = listener(None);
        let now = Instant::now();
        let mut phone = connect(&mut listener, &host, now);
        let later = now + Duration::from_millis(400);
        let packet = data(&mut phone, b"beat");
        listener.handle_datagram(addr(1000), &packet, later);
        assert!(
            listener
                .poll_timeout(later + Duration::from_millis(400))
                .is_empty()
        );
    }

    #[test]
    fn replayed_handshake_does_not_drop_live_connection() {
        let (mut listener, host) = listener(None);
        let now = Instant::now();
        let phone_id = Identity::generate().unwrap();
        let (pending, init) = start(&phone_id, &host);
        let reply = listener
            .handle_datagram(addr(1000), &init, now)
            .reply
            .unwrap();
        let mut phone = finish(pending, &reply);
        let packet = data(&mut phone, b"hello");
        listener.handle_datagram(addr(1000), &packet, now);

        listener.handle_datagram(addr(2000), &init, now);
        let packet = data(&mut phone, b"still here");
        let handled = listener.handle_datagram(addr(1000), &packet, now);
        assert_eq!(handled.events, vec![Event::Data(b"still here".to_vec())]);
    }

    #[test]
    fn reconnecting_device_replaces_the_old_session() {
        let (mut listener, host) = listener(None);
        let now = Instant::now();
        let phone_id = Identity::generate().unwrap();
        for round in 0..2u16 {
            let (pending, init) = start(&phone_id, &host);
            let reply = listener
                .handle_datagram(addr(1000 + round), &init, now)
                .reply
                .unwrap();
            let mut phone = finish(pending, &reply);
            let packet = data(&mut phone, b"hi");
            let handled = listener.handle_datagram(addr(1000 + round), &packet, now);
            assert_eq!(handled.events.last(), Some(&Event::Data(b"hi".to_vec())));
        }
    }
}
