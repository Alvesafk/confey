// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use confey_net::{Client, Error, Event, Identity, Listener, Server};

const EVENT_WAIT: Duration = Duration::from_secs(3);

struct Host {
    addr: std::net::SocketAddr,
    identity: Identity,
    events: mpsc::Receiver<Event>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Host {
    fn start(allowed: Option<confey_net::PublicKey>) -> Self {
        let identity = Identity::generate().unwrap();
        let listener = Listener::new(
            identity.clone(),
            move |key| allowed.is_none_or(|a| a == *key),
            Duration::from_millis(300),
        );
        let mut server = Server::bind(([127, 0, 0, 1], 0).into(), listener).unwrap();
        let addr = server.local_addr().unwrap();
        let (tx, events) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = thread::spawn(move || {
            server.run(&flag, |event| tx.send(event).unwrap()).unwrap();
        });
        Self {
            addr,
            identity,
            events,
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
    let host = Host::start(None);
    let phone = Identity::generate().unwrap();
    let mut client = Client::connect(&phone, &host.identity.public(), host.addr).unwrap();

    client.send(b"one").unwrap();
    assert_eq!(host.next(), Event::Connected(phone.public()));
    assert_eq!(host.next(), Event::Data(b"one".to_vec()));
    client.send(b"two").unwrap();
    assert_eq!(host.next(), Event::Data(b"two".to_vec()));

    assert_eq!(host.next(), Event::Disconnected);
}

#[test]
fn unpaired_device_cannot_connect() {
    let allowed = Identity::generate().unwrap();
    let host = Host::start(Some(allowed.public()));
    let intruder = Identity::generate().unwrap();
    let result = Client::connect(&intruder, &host.identity.public(), host.addr);
    assert!(matches!(result, Err(Error::Timeout)));
    assert_eq!(host.next(), Event::Rejected(intruder.public()));
}

#[test]
fn client_reconnects_after_a_timeout() {
    let host = Host::start(None);
    let phone = Identity::generate().unwrap();
    let mut first = Client::connect(&phone, &host.identity.public(), host.addr).unwrap();
    first.send(b"a").unwrap();
    assert_eq!(host.next(), Event::Connected(phone.public()));
    assert_eq!(host.next(), Event::Data(b"a".to_vec()));
    assert_eq!(host.next(), Event::Disconnected);

    let mut second = Client::connect(&phone, &host.identity.public(), host.addr).unwrap();
    second.send(b"b").unwrap();
    assert_eq!(host.next(), Event::Connected(phone.public()));
    assert_eq!(host.next(), Event::Data(b"b".to_vec()));
}
