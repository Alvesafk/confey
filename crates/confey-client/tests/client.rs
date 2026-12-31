// SPDX-License-Identifier: GPL-3.0-or-later

use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use confey_client::{ClientError, ConfeyClient, Connection, Link, Timing};
use confey_net::wire::HANDSHAKE_REPLY;
use confey_net::{Event, Identity, Listener, PairingInvite, PairingToken, PublicKey, Server};
use confey_proto::{Buttons, InputPacket, PadState};

const HOST_TIMEOUT: Duration = Duration::from_millis(300);

/// Spec behaviour with shorter limits, so losing and regaining a host takes well under a second.
const FAST: Timing = Timing {
    silence_limit: Duration::from_millis(300),
    give_up: Duration::from_secs(20),
    discovery_wait: Duration::ZERO,
};

struct Host {
    addr: SocketAddr,
    identity: Identity,
    key: PublicKey,
    token: PairingToken,
    _commands: mpsc::Sender<confey_net::Command>,
    events: mpsc::Receiver<Event>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Host {
    fn start(paired: &[PublicKey]) -> Self {
        Self::serve(
            Identity::generate().unwrap(),
            paired,
            ([127, 0, 0, 1], 0).into(),
        )
    }

    fn serve(identity: Identity, paired: &[PublicKey], addr: SocketAddr) -> Self {
        let token = PairingToken::generate().unwrap();
        let mut listener = Listener::new(identity.clone(), paired.iter().copied(), HOST_TIMEOUT);
        listener.start_pairing(token.clone(), Instant::now(), Duration::from_secs(60));
        let mut server = Server::bind(addr, listener).unwrap();
        let addr = server.local_addr().unwrap();
        let (tx, events) = mpsc::channel();
        let (_command_tx, commands) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = thread::spawn(move || {
            server
                .run(&flag, &commands, |event| tx.send(event).unwrap())
                .unwrap();
        });
        Self {
            addr,
            key: identity.public(),
            identity,
            token,
            _commands: _command_tx,
            events,
            stop,
            thread: Some(thread),
        }
    }

    fn invite(&self) -> String {
        PairingInvite {
            host: self.key,
            token: self.token.clone(),
            addrs: vec![self.addr],
        }
        .to_uri()
    }

    fn next(&self) -> Event {
        self.events
            .recv_timeout(Duration::from_secs(3))
            .expect("event within timeout")
    }

    fn next_connected(&self) {
        while !matches!(self.next(), Event::Connected(_)) {}
    }

    /// Next input packet, skipping connection events.
    fn next_packet(&self) -> InputPacket {
        loop {
            if let Event::Data(bytes) = self.next() {
                return InputPacket::decode(&bytes).unwrap();
            }
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

/// What the relay between phone and host lets through on the way back to the phone.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Relay {
    Everything,
    /// Acts like a host from before acks existed.
    HandshakesOnly,
    Nothing,
}

/// A UDP relay standing in for the Wi-Fi between phone and host.
struct Forwarder {
    addr: SocketAddr,
    relay: Arc<AtomicU8>,
    to_phone: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    threads: Vec<thread::JoinHandle<()>>,
}

impl Forwarder {
    fn start(host: SocketAddr) -> Self {
        let front = UdpSocket::bind("127.0.0.1:0").unwrap();
        let back = UdpSocket::bind("127.0.0.1:0").unwrap();
        back.connect(host).unwrap();
        for socket in [&front, &back] {
            socket
                .set_read_timeout(Some(Duration::from_millis(20)))
                .unwrap();
        }
        let addr = front.local_addr().unwrap();
        let relay = Arc::new(AtomicU8::new(Relay::Everything as u8));
        let to_phone = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let phone = Arc::new(Mutex::new(None));
        let (front, back) = (Arc::new(front), Arc::new(back));

        let upstream = {
            let (front, back, relay, stop, phone) = (
                front.clone(),
                back.clone(),
                relay.clone(),
                stop.clone(),
                phone.clone(),
            );
            thread::spawn(move || {
                let mut buf = [0; 2048];
                while !stop.load(Ordering::Relaxed) {
                    if let Ok((len, from)) = front.recv_from(&mut buf) {
                        *phone.lock().unwrap() = Some(from);
                        if relay.load(Ordering::Relaxed) != Relay::Nothing as u8 {
                            let _ = back.send(&buf[..len]);
                        }
                    }
                }
            })
        };
        let downstream = {
            let (relay, stop, to_phone) = (relay.clone(), stop.clone(), to_phone.clone());
            thread::spawn(move || {
                let mut buf = [0; 2048];
                while !stop.load(Ordering::Relaxed) {
                    let Ok(len) = back.recv(&mut buf) else {
                        continue;
                    };
                    let pass = match relay.load(Ordering::Relaxed) {
                        mode if mode == Relay::Everything as u8 => true,
                        mode if mode == Relay::HandshakesOnly as u8 => buf[0] == HANDSHAKE_REPLY,
                        _ => false,
                    };
                    if let (true, Some(phone)) = (pass, *phone.lock().unwrap()) {
                        let _ = front.send_to(&buf[..len], phone);
                        to_phone.fetch_add(1, Ordering::Relaxed);
                    }
                }
            })
        };
        Self {
            addr,
            relay,
            to_phone,
            stop,
            threads: vec![upstream, downstream],
        }
    }

    fn set(&self, relay: Relay) {
        self.relay.store(relay as u8, Ordering::Relaxed);
    }

    /// Waits until at least `count` datagrams reached the phone.
    fn wait_for_replies(&self, count: usize) {
        wait_until("replies to reach the phone", Duration::from_secs(3), || {
            self.to_phone.load(Ordering::Relaxed) >= count
        });
    }
}

impl Drop for Forwarder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            thread.join().unwrap();
        }
    }
}

fn wait_until(what: &str, limit: Duration, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_for_link(connection: &Connection, link: Link, limit: Duration) {
    wait_until(&format!("{link:?}"), limit, || connection.link() == link);
}

/// Pairs a fresh phone with `host` and returns the phone's key as the host saw it.
fn pair_fast(
    host: &Host,
    invite_addr: SocketAddr,
    timing: Timing,
) -> (ConfeyClient, Connection, PublicKey, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let client = ConfeyClient::with_timing(dir.path(), timing).unwrap();
    let invite = PairingInvite {
        host: host.key,
        token: host.token.clone(),
        addrs: vec![invite_addr],
    }
    .to_uri();
    let connection = client.pair(&invite, "PC").unwrap();
    let Event::Paired(phone) = host.next() else {
        panic!("expected Paired")
    };
    host.next_connected();
    (client, connection, phone, dir)
}

fn pressing(buttons: Buttons) -> PadState {
    PadState {
        buttons,
        ..PadState::default()
    }
}

#[test]
fn pairing_by_invite_connects_and_remembers_the_pc() {
    let host = Host::start(&[]);
    let dir = tempfile::tempdir().unwrap();
    let client = ConfeyClient::new(dir.path()).unwrap();

    let connection = client.pair(&host.invite(), "Living room PC").unwrap();
    assert!(matches!(host.next(), Event::Paired(_)));
    assert!(matches!(host.next(), Event::Connected(_)));

    connection.set_state(pressing(Buttons::A)).unwrap();
    assert!(loop {
        if host.next_packet().state.buttons == Buttons::A {
            break true;
        }
    });

    let saved = client.saved_hosts().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].key, host.key);
    assert_eq!(saved[0].name, "Living room PC");
    assert_eq!(saved[0].last_addr, Some(host.addr));
}

#[test]
fn reconnecting_needs_no_invite_and_survives_an_app_restart() {
    let host = Host::start(&[]);
    let dir = tempfile::tempdir().unwrap();
    let first = ConfeyClient::new(dir.path()).unwrap();
    drop(first.pair(&host.invite(), "PC").unwrap());

    let restarted = ConfeyClient::new(dir.path()).unwrap();
    let saved = restarted.saved_hosts().unwrap();
    let connection = restarted.connect(&saved[0].key, &[host.addr]).unwrap();
    connection.set_state(pressing(Buttons::B)).unwrap();
    loop {
        if host.next_packet().state.buttons == Buttons::B {
            break;
        }
    }
}

#[test]
fn heartbeat_keeps_the_host_connected_while_the_state_is_unchanged() {
    let host = Host::start(&[]);
    let dir = tempfile::tempdir().unwrap();
    let client = ConfeyClient::new(dir.path()).unwrap();
    let connection = client.pair(&host.invite(), "PC").unwrap();
    connection.set_state(pressing(Buttons::X)).unwrap();

    // Well past the host's silence timeout, with no further set_state calls.
    thread::sleep(HOST_TIMEOUT * 3);
    assert_eq!(connection.link(), Link::Connected);
    let mut disconnected = false;
    let mut last_buttons = None;
    while let Ok(event) = host.events.try_recv() {
        match event {
            Event::Disconnected => disconnected = true,
            Event::Data(bytes) => {
                last_buttons = Some(InputPacket::decode(&bytes).unwrap().state.buttons)
            }
            _ => {}
        }
    }
    assert!(!disconnected, "heartbeat must prevent the host timeout");
    assert_eq!(
        last_buttons,
        Some(Buttons::X),
        "heartbeat repeats the held state"
    );

    connection.close();
    loop {
        if host.next() == Event::Disconnected {
            break;
        }
    }
}

#[test]
fn sequence_numbers_only_grow() {
    let host = Host::start(&[]);
    let dir = tempfile::tempdir().unwrap();
    let client = ConfeyClient::new(dir.path()).unwrap();
    let connection = client.pair(&host.invite(), "PC").unwrap();
    for _ in 0..20 {
        connection.set_state(PadState::default()).unwrap();
    }
    let mut last = host.next_packet().seq;
    for _ in 0..20 {
        let seq = host.next_packet().seq;
        assert!(seq > last);
        last = seq;
    }
}

#[test]
fn closed_connection_refuses_input() {
    let host = Host::start(&[]);
    let dir = tempfile::tempdir().unwrap();
    let client = ConfeyClient::new(dir.path()).unwrap();
    let connection = client.pair(&host.invite(), "PC").unwrap();
    connection.close();
    assert_eq!(connection.link(), Link::Lost);
    assert!(matches!(
        connection.set_state(PadState::default()),
        Err(ClientError::Closed)
    ));
}

#[test]
fn identity_is_stable_across_restarts() {
    let host = Host::start(&[]);
    let dir = tempfile::tempdir().unwrap();
    drop(
        ConfeyClient::new(dir.path())
            .unwrap()
            .pair(&host.invite(), "PC")
            .unwrap(),
    );
    let Event::Paired(first) = host.next() else {
        panic!("expected Paired")
    };
    let again = ConfeyClient::new(dir.path()).unwrap();
    let saved = again.saved_hosts().unwrap();
    drop(again.connect(&saved[0].key, &[host.addr]).unwrap());
    loop {
        if let Event::Connected(second) = host.next() {
            assert_eq!(first, second);
            break;
        }
    }
}

#[test]
fn bad_invites_and_unreachable_hosts_give_clear_errors() {
    let dir = tempfile::tempdir().unwrap();
    let client = ConfeyClient::new(dir.path()).unwrap();
    assert!(matches!(
        client.pair("https://example.com", "PC"),
        Err(ClientError::InvalidInvite)
    ));

    let host = Host::start(&[]);
    let no_address = PairingInvite {
        host: host.key,
        token: host.token.clone(),
        addrs: vec![],
    }
    .to_uri();
    assert!(matches!(
        client.pair(&no_address, "PC"),
        Err(ClientError::NoAddress)
    ));

    let nobody: SocketAddr = "127.0.0.1:9".parse().unwrap();
    assert!(matches!(
        client.connect(&host.key, &[nobody]),
        Err(ClientError::Unreachable)
    ));
}

#[test]
fn forgetting_a_pc_removes_it() {
    let host = Host::start(&[]);
    let dir = tempfile::tempdir().unwrap();
    let client = ConfeyClient::new(dir.path()).unwrap();
    drop(client.pair(&host.invite(), "PC").unwrap());
    assert!(client.forget(&host.key).unwrap());
    assert!(!client.forget(&host.key).unwrap());
    assert!(client.saved_hosts().unwrap().is_empty());
}

#[test]
fn a_restarted_host_gets_the_phone_and_its_held_buttons_back() {
    let host = Host::start(&[]);
    let (_client, connection, phone, _dir) = pair_fast(&host, host.addr, FAST);
    connection.set_state(pressing(Buttons::A)).unwrap();
    let (identity, addr) = (host.identity.clone(), host.addr);
    drop(host);

    wait_for_link(&connection, Link::Reconnecting, Duration::from_secs(3));
    connection
        .set_state(pressing(Buttons::A | Buttons::B))
        .expect("input is kept while reconnecting");

    let host = Host::serve(identity, &[phone], addr);
    host.next_connected();
    assert_eq!(
        host.next_packet().state.buttons,
        Buttons::A | Buttons::B,
        "the current state is the first thing the new host hears"
    );
    wait_for_link(&connection, Link::Connected, Duration::from_secs(3));
}

#[test]
fn a_network_outage_is_bridged() {
    let host = Host::start(&[]);
    let forwarder = Forwarder::start(host.addr);
    let (_client, connection, _phone, _dir) = pair_fast(&host, forwarder.addr, FAST);
    // The handshake reply plus at least two acks, so the phone knows this host acks.
    forwarder.wait_for_replies(3);

    forwarder.set(Relay::Nothing);
    wait_for_link(&connection, Link::Reconnecting, Duration::from_secs(3));
    loop {
        if host.next() == Event::Disconnected {
            break;
        }
    }
    thread::sleep(Duration::from_secs(2));
    assert_eq!(connection.link(), Link::Reconnecting);

    forwarder.set(Relay::Everything);
    connection.set_state(pressing(Buttons::Y)).unwrap();
    wait_for_link(&connection, Link::Connected, Duration::from_secs(10));
    host.next_connected();
    loop {
        if host.next_packet().state.buttons == Buttons::Y {
            break;
        }
    }
}

#[test]
fn a_host_that_never_acks_is_not_mistaken_for_a_lost_one() {
    let host = Host::start(&[]);
    let forwarder = Forwarder::start(host.addr);
    forwarder.set(Relay::HandshakesOnly);
    let (_client, connection, _phone, _dir) = pair_fast(&host, forwarder.addr, FAST);

    let quiet_until = Instant::now() + FAST.silence_limit * 4;
    while Instant::now() < quiet_until {
        assert_eq!(connection.link(), Link::Connected);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        host.events
            .try_iter()
            .all(|event| matches!(event, Event::Data(_))),
        "the phone stayed on its first session"
    );
}

#[test]
fn a_host_that_never_returns_ends_in_lost() {
    let host = Host::start(&[]);
    let timing = Timing {
        give_up: Duration::from_secs(1),
        ..FAST
    };
    let (_client, connection, _phone, _dir) = pair_fast(&host, host.addr, timing);
    drop(host);

    wait_for_link(&connection, Link::Reconnecting, Duration::from_secs(3));
    wait_for_link(&connection, Link::Lost, Duration::from_secs(5));
    assert!(matches!(
        connection.set_state(PadState::default()),
        Err(ClientError::Closed)
    ));
}

#[test]
fn closing_while_reconnecting_returns_promptly() {
    let host = Host::start(&[]);
    let (_client, connection, _phone, _dir) = pair_fast(&host, host.addr, FAST);
    drop(host);
    wait_for_link(&connection, Link::Reconnecting, Duration::from_secs(3));

    let started = Instant::now();
    connection.close();
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "close took {:?}",
        started.elapsed()
    );
    assert_eq!(connection.link(), Link::Lost);
}

#[test]
fn a_nudge_retries_without_waiting_out_the_backoff() {
    let host = Host::start(&[]);
    let (_client, connection, phone, _dir) = pair_fast(&host, host.addr, FAST);
    let (identity, addr) = (host.identity.clone(), host.addr);
    drop(host);
    wait_for_link(&connection, Link::Reconnecting, Duration::from_secs(3));
    // Long enough for the backoff to reach its 2 s cap.
    thread::sleep(Duration::from_millis(1900));

    let host = Host::serve(identity, &[phone], addr);
    let nudged = Instant::now();
    connection.nudge();
    wait_for_link(&connection, Link::Connected, Duration::from_secs(3));
    assert!(
        nudged.elapsed() < Duration::from_millis(1000),
        "reconnected {:?} after the nudge",
        nudged.elapsed()
    );
    host.next_connected();
}
