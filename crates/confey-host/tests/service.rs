// SPDX-License-Identifier: GPL-3.0-or-later

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use confey_host::service::{HostEvent, Options, PAIRING_TTL, serve};
use confey_host::{BackendError, InputBackend, Store};
use confey_net::{Client, Command, Identity, PairingToken, PublicKey};
use confey_proto::{Buttons, InputPacket, PadState};

#[derive(Default)]
struct Pad {
    plugged: bool,
    last: Option<PadState>,
}

#[derive(Clone, Default)]
struct SharedPad(Arc<Mutex<Pad>>);

impl InputBackend for SharedPad {
    fn plug_in(&mut self) -> Result<(), BackendError> {
        self.0.lock().unwrap().plugged = true;
        Ok(())
    }

    fn unplug(&mut self) {
        self.0.lock().unwrap().plugged = false;
    }

    fn submit(&mut self, state: &PadState) -> Result<(), BackendError> {
        self.0.lock().unwrap().last = Some(*state);
        Ok(())
    }
}

struct RunningHost {
    addr: SocketAddr,
    key: PublicKey,
    pad: SharedPad,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl RunningHost {
    fn start(dir: &std::path::Path, pairing: Option<PairingToken>) -> Self {
        let store = Store::open(dir).unwrap();
        let pad = SharedPad::default();
        let backend = pad.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (commands, command_rx) = mpsc::channel();
        if let Some(token) = pairing {
            commands
                .send(Command::StartPairing {
                    token,
                    ttl: PAIRING_TTL,
                })
                .unwrap();
        }
        let thread = thread::spawn(move || {
            let options = Options {
                bind: ([127, 0, 0, 1], 0).into(),
                name: "confey-service-test".into(),
            };
            serve(
                &store,
                backend,
                options,
                &command_rx,
                |event| {
                    if let HostEvent::Ready { addr, key } = event {
                        ready_tx.send((addr, key)).unwrap();
                    }
                },
                &flag,
            )
            .unwrap();
        });
        let (addr, key) = ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        Self {
            addr,
            key,
            pad,
            stop,
            thread: Some(thread),
        }
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }

    fn wait_for(&self, what: &str, check: impl Fn(&Pad) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if check(&self.pad.0.lock().unwrap()) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for: {what}");
    }
}

impl Drop for RunningHost {
    fn drop(&mut self) {
        self.stop();
    }
}

fn press(client: &mut Client, seq: u32, buttons: Buttons) {
    let packet = InputPacket {
        seq,
        timestamp_us: 0,
        pad_id: 0,
        state: PadState {
            buttons,
            ..PadState::default()
        },
    };
    client.send(&packet.encode()).unwrap();
}

#[test]
fn paired_phone_drives_the_pad_and_pairing_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let phone = Identity::generate().unwrap();
    let token = PairingToken::generate().unwrap();

    let mut host = RunningHost::start(dir.path(), Some(token.clone()));
    let mut client = Client::pair(&phone, &host.key, &token, host.addr).unwrap();
    press(&mut client, 0, Buttons::A);
    host.wait_for("A pressed on the pad", |pad| {
        pad.plugged && pad.last.is_some_and(|s| s.buttons == Buttons::A)
    });

    host.wait_for("pad released after the phone goes silent", |pad| {
        !pad.plugged && pad.last == Some(PadState::default())
    });
    host.stop();

    let host_key = host.key;
    let host = RunningHost::start(dir.path(), None);
    assert_eq!(
        host.key, host_key,
        "host keeps its identity across restarts"
    );
    let mut client = Client::connect(&phone, &host.key, host.addr).unwrap();
    press(&mut client, 0, Buttons::B);
    host.wait_for("B pressed after restart", |pad| {
        pad.last.is_some_and(|s| s.buttons == Buttons::B)
    });
}

#[test]
fn unpaired_phone_never_touches_the_pad() {
    let dir = tempfile::tempdir().unwrap();
    let host = RunningHost::start(dir.path(), None);
    let stranger = Identity::generate().unwrap();
    assert!(Client::connect(&stranger, &host.key, host.addr).is_err());
    assert!(!host.pad.0.lock().unwrap().plugged);
    assert!(host.pad.0.lock().unwrap().last.is_none());
}
