// SPDX-License-Identifier: GPL-3.0-or-later

//! Host-side connection logic, independent of sockets.
//!
//! Feed it received datagrams and the current time; it returns what to send
//! back and what happened. One phone is connected at a time.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use crate::identity::{Identity, PublicKey};
use crate::pairing::PairingToken;
use crate::session::{Session, accept};
use crate::wire::{self, DATA, HANDSHAKE_INIT, HANDSHAKE_REPLY};

/// Silence longer than this ends the connection.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(500);

/// The connected phone gets an empty sealed datagram at most this often, so it can tell the host is still there.
pub const ACK_INTERVAL: Duration = Duration::from_millis(100);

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
    /// A new device presented the pairing token and is now paired. Persist its key.
    Paired(PublicKey),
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
    last_ack: Option<Instant>,
}

impl Active {
    fn ack(&mut self, now: Instant) -> Option<Vec<u8>> {
        if self
            .last_ack
            .is_some_and(|last| now.saturating_duration_since(last) < ACK_INTERVAL)
        {
            return None;
        }
        let sealed = self.session.seal(&[]).ok()?;
        self.last_ack = Some(now);
        Some(wire::frame(DATA, &sealed))
    }
}

struct Pending {
    session: Session,
    addr: SocketAddr,
}

struct Pairing {
    token: PairingToken,
    expires: Instant,
}

pub struct Listener {
    identity: Identity,
    paired: HashSet<PublicKey>,
    pairing: Option<Pairing>,
    timeout: Duration,
    active: Option<Active>,
    pending: Option<Pending>,
}

impl Listener {
    pub fn new(
        identity: Identity,
        paired: impl IntoIterator<Item = PublicKey>,
        timeout: Duration,
    ) -> Self {
        Self {
            identity,
            paired: paired.into_iter().collect(),
            pairing: None,
            timeout,
            active: None,
            pending: None,
        }
    }

    /// Lets a device that presents `token` pair, until `ttl` runs out. Replaces any earlier token.
    pub fn start_pairing(&mut self, token: PairingToken, now: Instant, ttl: Duration) {
        self.pairing = Some(Pairing {
            token,
            expires: now + ttl,
        });
    }

    pub fn cancel_pairing(&mut self) {
        self.pairing = None;
    }

    pub fn is_paired(&self, key: &PublicKey) -> bool {
        self.paired.contains(key)
    }

    /// Forgets `key` and cuts its connection, so unpairing takes effect at once.
    pub fn unpair(&mut self, key: &PublicKey) -> Vec<Event> {
        self.paired.remove(key);
        self.pending
            .take_if(|pending| pending.session.peer() == *key);
        match self.active.take_if(|active| active.session.peer() == *key) {
            Some(_) => vec![Event::Disconnected],
            None => Vec::new(),
        }
    }

    pub fn handle_datagram(&mut self, from: SocketAddr, datagram: &[u8], now: Instant) -> Handled {
        match datagram.split_first() {
            Some((&HANDSHAKE_INIT, body)) => self.handle_init(from, body, now),
            Some((&DATA, body)) => self.handle_data(from, body, now),
            _ => Handled::default(),
        }
    }

    /// Seals `payload` for the connected device. Returns where to send the
    /// framed datagram, or `None` when nobody is connected.
    pub fn seal_for_active(&mut self, payload: &[u8]) -> Option<(SocketAddr, Vec<u8>)> {
        let active = self.active.as_mut()?;
        let sealed = active.session.seal(payload).ok()?;
        Some((active.addr, wire::frame(DATA, &sealed)))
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

    fn handle_init(&mut self, from: SocketAddr, body: &[u8], now: Instant) -> Handled {
        // Failed handshakes get no reply, so the host cannot be used to amplify traffic.
        if let Ok((reply, session)) = accept(&self.identity, body, b"") {
            let peer = session.peer();
            if !self.paired.contains(&peer) {
                return Handled {
                    reply: None,
                    events: vec![Event::Rejected(peer)],
                };
            }
            return self.stage(from, reply, session, Vec::new());
        }
        let Some(pairing) = self.pairing.take_if(|pairing| now <= pairing.expires) else {
            return Handled::default();
        };
        let Ok((reply, session)) = accept(&self.identity, body, pairing.token.as_bytes()) else {
            self.pairing = Some(pairing);
            return Handled::default();
        };
        // The token is spent: one QR code pairs one phone.
        let peer = session.peer();
        self.paired.insert(peer);
        self.stage(from, reply, session, vec![Event::Paired(peer)])
    }

    /// A replayed handshake must not replace a live connection, so the new
    /// session only takes over once it delivers a valid datagram.
    fn stage(
        &mut self,
        from: SocketAddr,
        reply: Vec<u8>,
        session: Session,
        events: Vec<Event>,
    ) -> Handled {
        self.pending = Some(Pending {
            session,
            addr: from,
        });
        Handled {
            reply: Some(wire::frame(HANDSHAKE_REPLY, &reply)),
            events,
        }
    }

    fn handle_data(&mut self, from: SocketAddr, body: &[u8], now: Instant) -> Handled {
        if let Some(active) = &mut self.active
            && let Ok(payload) = active.session.open(body)
        {
            active.addr = from;
            active.last_received = now;
            return Handled {
                reply: active.ack(now),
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
        let active = self.active.insert(Active {
            session: pending.session,
            addr: pending.addr,
            last_received: now,
            last_ack: None,
        });
        Handled {
            reply: active.ack(now),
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

    fn host_pairing(paired: &[&Identity]) -> (Listener, Identity) {
        let host = Identity::generate().unwrap();
        let listener = Listener::new(
            host.clone(),
            paired.iter().map(|phone| phone.public()),
            TIMEOUT,
        );
        (listener, host)
    }

    fn start(phone: &Identity, host: &Identity, prologue: &[u8]) -> (PendingInitiator, Vec<u8>) {
        let (pending, first) = initiate(phone, &host.public(), prologue).unwrap();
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

    fn connect(listener: &mut Listener, phone: &Identity, host: &Identity, now: Instant) -> Phone {
        let (pending, init) = start(phone, host, b"");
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
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        let now = Instant::now();
        let (pending, init) = start(&phone_id, &host, b"");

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
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        let now = Instant::now();
        let mut phone = connect(&mut listener, &phone_id, &host, now);
        let packet = data(&mut phone, b"next");
        let handled = listener.handle_datagram(addr(1000), &packet, now);
        assert_eq!(handled.events, vec![Event::Data(b"next".to_vec())]);
    }

    #[test]
    fn rejects_unpaired_device_without_reply() {
        let (mut listener, host) = host_pairing(&[]);
        let intruder = Identity::generate().unwrap();
        let (_, init) = start(&intruder, &host, b"");
        let handled = listener.handle_datagram(addr(1000), &init, Instant::now());
        assert_eq!(handled.reply, None);
        assert_eq!(handled.events, vec![Event::Rejected(intruder.public())]);
    }

    #[test]
    fn ignores_garbage_and_wrong_host_handshakes() {
        let (mut listener, _) = host_pairing(&[]);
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
        let (_, init) = start(&Identity::generate().unwrap(), &other_host, b"");
        assert_eq!(
            listener.handle_datagram(addr(1), &init, now),
            Handled::default()
        );
    }

    #[test]
    fn times_out_after_silence() {
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        let now = Instant::now();
        connect(&mut listener, &phone_id, &host, now);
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
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        let now = Instant::now();
        let mut phone = connect(&mut listener, &phone_id, &host, now);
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
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        let now = Instant::now();
        let (pending, init) = start(&phone_id, &host, b"");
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
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        let now = Instant::now();
        for round in 0..2u16 {
            let (pending, init) = start(&phone_id, &host, b"");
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

    #[test]
    fn first_data_gets_an_empty_ack_the_phone_can_open() {
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        let now = Instant::now();
        let (pending, init) = start(&phone_id, &host, b"");
        let reply = listener
            .handle_datagram(addr(1000), &init, now)
            .reply
            .unwrap();
        let mut phone = finish(pending, &reply);
        let packet = data(&mut phone, b"press A");

        let ack = listener
            .handle_datagram(addr(1000), &packet, now)
            .reply
            .expect("first data is acked");
        assert_eq!(ack[0], DATA);
        assert_eq!(phone.session.open(&ack[1..]).unwrap(), b"");
    }

    #[test]
    fn acks_are_sent_at_most_once_per_interval() {
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        let now = Instant::now();
        let mut phone = connect(&mut listener, &phone_id, &host, now);

        let soon = now + ACK_INTERVAL - Duration::from_millis(1);
        let packet = data(&mut phone, b"soon");
        let handled = listener.handle_datagram(addr(1000), &packet, soon);
        assert_eq!(handled.events, vec![Event::Data(b"soon".to_vec())]);
        assert_eq!(handled.reply, None);

        let later = now + ACK_INTERVAL;
        let packet = data(&mut phone, b"later");
        let ack = listener
            .handle_datagram(addr(1000), &packet, later)
            .reply
            .expect("acked again after the interval");
        assert_eq!(phone.session.open(&ack[1..]).unwrap(), b"");
    }

    #[test]
    fn senders_without_an_active_session_get_no_ack() {
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        let now = Instant::now();
        let (pending, init) = start(&phone_id, &host, b"");
        let reply = listener
            .handle_datagram(addr(1000), &init, now)
            .reply
            .unwrap();
        let mut phone = finish(pending, &reply);

        let packet = data(&mut phone, b"wrong port");
        assert_eq!(
            listener.handle_datagram(addr(2000), &packet, now),
            Handled::default(),
            "a pending session only counts from its own address"
        );
        assert_eq!(
            listener.handle_datagram(addr(1000), &[DATA, 0, 1, 2], now),
            Handled::default(),
            "garbage from the pending address is not acked"
        );

        let other_host = Identity::generate().unwrap();
        let intruder_id = Identity::generate().unwrap();
        let mut intruder_listener =
            Listener::new(other_host.clone(), [intruder_id.public()], TIMEOUT);
        let mut intruder = connect(&mut intruder_listener, &intruder_id, &other_host, now);
        let packet = data(&mut intruder, b"let me in");
        assert_eq!(
            listener.handle_datagram(addr(3000), &packet, now),
            Handled::default(),
            "an unpaired device is not acked"
        );
    }

    const PAIRING_TTL: Duration = Duration::from_secs(120);

    fn pairing_host(now: Instant) -> (Listener, Identity, PairingToken) {
        let (mut listener, host) = host_pairing(&[]);
        let token = PairingToken::generate().unwrap();
        listener.start_pairing(token.clone(), now, PAIRING_TTL);
        (listener, host, token)
    }

    #[test]
    fn pairs_a_new_device_with_the_token_then_reconnects_without_it() {
        let now = Instant::now();
        let (mut listener, host, token) = pairing_host(now);
        let phone_id = Identity::generate().unwrap();

        let (pending, init) = start(&phone_id, &host, token.as_bytes());
        let handled = listener.handle_datagram(addr(1000), &init, now);
        assert_eq!(handled.events, vec![Event::Paired(phone_id.public())]);
        let mut phone = finish(pending, &handled.reply.unwrap());
        let packet = data(&mut phone, b"first");
        let handled = listener.handle_datagram(addr(1000), &packet, now);
        assert_eq!(
            handled.events.first(),
            Some(&Event::Connected(phone_id.public()))
        );

        assert!(listener.is_paired(&phone_id.public()));
        let (pending, init) = start(&phone_id, &host, b"");
        let handled = listener.handle_datagram(addr(1001), &init, now);
        assert!(handled.reply.is_some());
        finish(pending, &handled.reply.unwrap());
    }

    #[test]
    fn a_token_pairs_only_one_device() {
        let now = Instant::now();
        let (mut listener, host, token) = pairing_host(now);
        let first = Identity::generate().unwrap();
        let second = Identity::generate().unwrap();

        let (_, init) = start(&first, &host, token.as_bytes());
        assert!(
            listener
                .handle_datagram(addr(1), &init, now)
                .reply
                .is_some()
        );
        let (_, init) = start(&second, &host, token.as_bytes());
        assert_eq!(
            listener.handle_datagram(addr(2), &init, now),
            Handled::default()
        );
        assert!(!listener.is_paired(&second.public()));
    }

    #[test]
    fn a_wrong_token_neither_pairs_nor_spends_the_real_one() {
        let now = Instant::now();
        let (mut listener, host, token) = pairing_host(now);
        let intruder = Identity::generate().unwrap();
        let wrong = PairingToken::generate().unwrap();

        let (_, init) = start(&intruder, &host, wrong.as_bytes());
        assert_eq!(
            listener.handle_datagram(addr(1), &init, now),
            Handled::default()
        );
        assert!(!listener.is_paired(&intruder.public()));

        let phone_id = Identity::generate().unwrap();
        let (_, init) = start(&phone_id, &host, token.as_bytes());
        assert!(
            listener
                .handle_datagram(addr(2), &init, now)
                .reply
                .is_some()
        );
    }

    #[test]
    fn an_expired_token_is_refused() {
        let now = Instant::now();
        let (mut listener, host, token) = pairing_host(now);
        let phone_id = Identity::generate().unwrap();
        let (_, init) = start(&phone_id, &host, token.as_bytes());
        let late = now + PAIRING_TTL + Duration::from_secs(1);
        assert_eq!(
            listener.handle_datagram(addr(1), &init, late),
            Handled::default()
        );
        assert!(!listener.is_paired(&phone_id.public()));
    }

    #[test]
    fn cancelled_pairing_refuses_the_token() {
        let now = Instant::now();
        let (mut listener, host, token) = pairing_host(now);
        listener.cancel_pairing();
        let phone_id = Identity::generate().unwrap();
        let (_, init) = start(&phone_id, &host, token.as_bytes());
        assert_eq!(
            listener.handle_datagram(addr(1), &init, now),
            Handled::default()
        );
    }

    #[test]
    fn unpairing_cuts_a_live_connection() {
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        let now = Instant::now();
        let mut phone = connect(&mut listener, &phone_id, &host, now);
        assert_eq!(
            listener.unpair(&phone_id.public()),
            vec![Event::Disconnected]
        );
        let packet = data(&mut phone, b"still here?");
        assert_eq!(
            listener.handle_datagram(addr(1000), &packet, now),
            Handled::default()
        );
        assert!(
            listener
                .poll_timeout(now + Duration::from_secs(5))
                .is_empty()
        );
    }

    #[test]
    fn unpairing_blocks_the_device_again() {
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        assert!(listener.unpair(&phone_id.public()).is_empty());
        let (_, init) = start(&phone_id, &host, b"");
        let handled = listener.handle_datagram(addr(1), &init, Instant::now());
        assert_eq!(handled.events, vec![Event::Rejected(phone_id.public())]);
    }

    fn open_datagram(phone: &mut Phone, datagram: &[u8]) -> Vec<u8> {
        assert_eq!(datagram[0], DATA);
        phone.session.open(&datagram[1..]).unwrap()
    }

    #[test]
    fn seals_payloads_for_the_connected_phone() {
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        let mut phone = connect(&mut listener, &phone_id, &host, Instant::now());

        let (to, datagram) = listener.seal_for_active(b"rumble").unwrap();
        assert_eq!(to, addr(1000));
        assert_eq!(open_datagram(&mut phone, &datagram), b"rumble");
        let (_, datagram) = listener.seal_for_active(b"again").unwrap();
        assert_eq!(open_datagram(&mut phone, &datagram), b"again");
    }

    #[test]
    fn seals_nothing_when_nobody_is_connected() {
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        assert_eq!(listener.seal_for_active(b"x"), None);

        let (pending, init) = start(&phone_id, &host, b"");
        let reply = listener
            .handle_datagram(addr(1000), &init, Instant::now())
            .reply
            .unwrap();
        finish(pending, &reply);
        assert_eq!(
            listener.seal_for_active(b"x"),
            None,
            "a handshake alone is not a connection"
        );
    }

    #[test]
    fn seals_nothing_after_unpair_or_timeout() {
        let phone_id = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&phone_id]);
        let now = Instant::now();
        connect(&mut listener, &phone_id, &host, now);
        listener.unpair(&phone_id.public());
        assert_eq!(listener.seal_for_active(b"x"), None);

        let other = Identity::generate().unwrap();
        let (mut listener, host) = host_pairing(&[&other]);
        connect(&mut listener, &other, &host, now);
        listener.poll_timeout(now + TIMEOUT + Duration::from_millis(1));
        assert_eq!(listener.seal_for_active(b"x"), None);
    }
}
