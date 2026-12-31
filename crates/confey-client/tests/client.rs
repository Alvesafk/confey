// SPDX-License-Identifier: GPL-3.0-or-later

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use confey_client::{ClientError, ConfeyClient};
use confey_net::{Event, Identity, Listener, PairingInvite, PairingToken, PublicKey, Server};
use confey_proto::{Buttons, InputPacket, PadState};

const HOST_TIMEOUT: Duration = Duration::from_millis(300);

struct Host {
    addr: SocketAddr,
    key: PublicKey,
    token: PairingToken,
    _commands: mpsc::Sender<confey_net::Command>,
    events: mpsc::Receiver<Event>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Host {
    fn start(paired: &[PublicKey]) -> Self {
        let identity = Identity::generate().unwrap();
        let token = PairingToken::generate().unwrap();
        let mut listener = Listener::new(identity.clone(), paired.iter().copied(), HOST_TIMEOUT);
        listener.start_pairing(token.clone(), Instant::now(), Duration::from_secs(60));
        let mut server = Server::bind(([127, 0, 0, 1], 0).into(), listener).unwrap();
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
    assert!(connection.is_alive());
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
fn a_host_that_goes_away_is_noticed() {
    let host = Host::start(&[]);
    let dir = tempfile::tempdir().unwrap();
    let client = ConfeyClient::new(dir.path()).unwrap();
    let connection = client.pair(&host.invite(), "PC").unwrap();
    assert!(connection.is_alive());
    drop(host);
    let deadline = Instant::now() + Duration::from_secs(5);
    while connection.is_alive() {
        assert!(Instant::now() < deadline, "the link should be lost");
        thread::sleep(Duration::from_millis(20));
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
    assert!(!connection.is_alive());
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
