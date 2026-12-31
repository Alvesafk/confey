// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use confey_net::{
    Client, Command, Error, Event, Identity, Listener, PairingToken, PublicKey, Server,
};

const EVENT_WAIT: Duration = Duration::from_secs(3);

struct Host {
    addr: std::net::SocketAddr,
    identity: Identity,
    events: mpsc::Receiver<Event>,
    commands: mpsc::Sender<Command>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Host {
    fn start(paired: &[PublicKey]) -> Self {
        Self::start_pairing(paired, None)
    }

    fn start_pairing(paired: &[PublicKey], token: Option<&PairingToken>) -> Self {
        let identity = Identity::generate().unwrap();
        let mut listener = Listener::new(
            identity.clone(),
            paired.iter().copied(),
            Duration::from_millis(300),
        );
        if let Some(token) = token {
            listener.start_pairing(
                token.clone(),
                std::time::Instant::now(),
                Duration::from_secs(60),
            );
        }
        let mut server = Server::bind(([127, 0, 0, 1], 0).into(), listener).unwrap();
        let addr = server.local_addr().unwrap();
        let (tx, events) = mpsc::channel();
        let (command_tx, commands) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = thread::spawn(move || {
            server
                .run(&flag, &commands, |event| tx.send(event).unwrap())
                .unwrap();
        });
        Self {
            addr,
            identity,
            events,
            commands: command_tx,
            stop,
            thread: Some(thread),
        }
    }

    fn next(&self) -> Event {
        self.events
            .recv_timeout(EVENT_WAIT)
            .expect("event within timeout")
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

#[test]
fn input_reaches_the_host_and_silence_disconnects() {
    let phone = Identity::generate().unwrap();
    let host = Host::start(&[phone.public()]);
    let client = Client::connect(&phone, &host.identity.public(), host.addr).unwrap();

    client.send(b"one").unwrap();
    assert_eq!(host.next(), Event::Connected(phone.public()));
    assert_eq!(host.next(), Event::Data(b"one".to_vec()));
    client.send(b"two").unwrap();
    assert_eq!(host.next(), Event::Data(b"two".to_vec()));

    assert_eq!(host.next(), Event::Disconnected);
}

#[test]
fn unpaired_device_cannot_connect() {
    let host = Host::start(&[]);
    let intruder = Identity::generate().unwrap();
    let result = Client::connect(&intruder, &host.identity.public(), host.addr);
    assert!(matches!(result, Err(Error::Timeout)));
    assert_eq!(host.next(), Event::Rejected(intruder.public()));
}

#[test]
fn client_reconnects_after_a_timeout() {
    let phone = Identity::generate().unwrap();
    let host = Host::start(&[phone.public()]);
    let first = Client::connect(&phone, &host.identity.public(), host.addr).unwrap();
    first.send(b"a").unwrap();
    assert_eq!(host.next(), Event::Connected(phone.public()));
    assert_eq!(host.next(), Event::Data(b"a".to_vec()));
    assert_eq!(host.next(), Event::Disconnected);

    let second = Client::connect(&phone, &host.identity.public(), host.addr).unwrap();
    second.send(b"b").unwrap();
    assert_eq!(host.next(), Event::Connected(phone.public()));
    assert_eq!(host.next(), Event::Data(b"b".to_vec()));
}

#[test]
fn pairing_with_the_token_lets_the_device_reconnect_later() {
    let token = PairingToken::generate().unwrap();
    let host = Host::start_pairing(&[], Some(&token));
    let phone = Identity::generate().unwrap();

    let paired = Client::pair(&phone, &host.identity.public(), &token, host.addr).unwrap();
    assert_eq!(host.next(), Event::Paired(phone.public()));
    paired.send(b"hello").unwrap();
    assert_eq!(host.next(), Event::Connected(phone.public()));
    assert_eq!(host.next(), Event::Data(b"hello".to_vec()));
    assert_eq!(host.next(), Event::Disconnected);

    let again = Client::connect(&phone, &host.identity.public(), host.addr).unwrap();
    again.send(b"again").unwrap();
    assert_eq!(host.next(), Event::Connected(phone.public()));
}

#[test]
fn pairing_fails_with_the_wrong_token() {
    let token = PairingToken::generate().unwrap();
    let host = Host::start_pairing(&[], Some(&token));
    let phone = Identity::generate().unwrap();
    let wrong = PairingToken::generate().unwrap();
    let result = Client::pair(&phone, &host.identity.public(), &wrong, host.addr);
    assert!(matches!(result, Err(Error::Timeout)));
}

#[test]
fn pairing_can_be_opened_and_cancelled_while_running() {
    let host = Host::start(&[]);
    let phone = Identity::generate().unwrap();
    let token = PairingToken::generate().unwrap();
    let key = host.identity.public();

    let early = Client::pair(&phone, &key, &token, host.addr);
    assert!(matches!(early, Err(Error::Timeout)));

    host.commands
        .send(Command::StartPairing {
            token: token.clone(),
            ttl: Duration::from_secs(60),
        })
        .unwrap();
    host.commands.send(Command::CancelPairing).unwrap();
    let cancelled = Client::pair(&phone, &key, &token, host.addr);
    assert!(matches!(cancelled, Err(Error::Timeout)));

    host.commands
        .send(Command::StartPairing {
            token: token.clone(),
            ttl: Duration::from_secs(60),
        })
        .unwrap();
    Client::pair(&phone, &key, &token, host.addr).unwrap();
    assert_eq!(host.next(), Event::Paired(phone.public()));
}

#[test]
fn unpairing_while_running_disconnects_the_device() {
    let phone = Identity::generate().unwrap();
    let host = Host::start(&[phone.public()]);
    let client = Client::connect(&phone, &host.identity.public(), host.addr).unwrap();
    client.send(b"hi").unwrap();
    assert_eq!(host.next(), Event::Connected(phone.public()));
    assert_eq!(host.next(), Event::Data(b"hi".to_vec()));

    host.commands.send(Command::Unpair(phone.public())).unwrap();
    assert_eq!(host.next(), Event::Disconnected);

    let again = Client::connect(&phone, &host.identity.public(), host.addr);
    assert!(matches!(again, Err(Error::Timeout)));
    assert_eq!(host.next(), Event::Rejected(phone.public()));
}

#[test]
fn host_send_reaches_the_connected_phone() {
    let phone = Identity::generate().unwrap();
    let host = Host::start(&[phone.public()]);
    let client = Client::connect(&phone, &host.identity.public(), host.addr).unwrap();
    client.send(b"hi").unwrap();
    assert_eq!(host.next(), Event::Connected(phone.public()));

    host.commands
        .send(Command::Send(b"rumble".to_vec()))
        .unwrap();
    // The host also acks the phone's data with empty payloads, which are not what this asserts.
    let deadline = std::time::Instant::now() + EVENT_WAIT;
    let message = loop {
        let wait = deadline
            .saturating_duration_since(std::time::Instant::now())
            .max(Duration::from_millis(1));
        match client.recv(wait).unwrap() {
            Some(payload) if payload.is_empty() => continue,
            other => break other,
        }
    };
    assert_eq!(message.as_deref(), Some(&b"rumble"[..]));
}

#[test]
fn host_send_with_nobody_connected_is_dropped() {
    let phone = Identity::generate().unwrap();
    let host = Host::start(&[phone.public()]);
    host.commands.send(Command::Send(b"lost".to_vec())).unwrap();

    let client = Client::connect(&phone, &host.identity.public(), host.addr).unwrap();
    assert_eq!(client.recv(Duration::from_millis(100)).unwrap(), None);
    client.send(b"hi").unwrap();
    assert_eq!(host.next(), Event::Connected(phone.public()));
    assert_eq!(host.next(), Event::Data(b"hi".to_vec()));
}
