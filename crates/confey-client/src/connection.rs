// SPDX-License-Identifier: GPL-3.0-or-later

//! An open link to a PC that carries the gamepad state.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use confey_net::Client;
use confey_proto::{InputPacket, PadState};

use crate::ClientError;
use crate::link::{LinkMonitor, SILENCE_LIMIT};

/// The host drops the pad after 500 ms of silence, so resend well before that.
const HEARTBEAT: Duration = Duration::from_millis(100);
const HEARTBEAT_POLL: Duration = Duration::from_millis(25);
const RECV_WAIT: Duration = Duration::from_millis(100);
const PAD_ID: u8 = 0;

struct Shared {
    client: Client,
    state: Mutex<PadState>,
    last_sent: Mutex<Instant>,
    monitor: Mutex<LinkMonitor>,
    seq: AtomicU32,
    closed: AtomicBool,
}

impl Shared {
    fn send_current(&self) -> Result<(), ClientError> {
        // Holding the state lock while sending keeps datagrams in sequence order.
        let state = self.state.lock().unwrap();
        let packet = InputPacket {
            seq: self.seq.fetch_add(1, Ordering::Relaxed),
            timestamp_us: now_us(),
            pad_id: PAD_ID,
            state: *state,
        };
        let result = self.client.send(&packet.encode());
        *self.last_sent.lock().unwrap() = Instant::now();
        if result.is_err() {
            self.monitor.lock().unwrap().failed();
        }
        Ok(result?)
    }

    fn listen(&self) {
        while !self.closed.load(Ordering::Relaxed) {
            match self.client.recv(RECV_WAIT) {
                Ok(Some(_)) => self.monitor.lock().unwrap().heard(Instant::now()),
                Ok(None) => {}
                Err(_) => {
                    self.monitor.lock().unwrap().failed();
                    thread::sleep(HEARTBEAT_POLL);
                }
            }
        }
    }
}

pub struct Connection {
    shared: Arc<Shared>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Connection {
    pub(crate) fn start(client: Client) -> Self {
        let shared = Arc::new(Shared {
            client,
            state: Mutex::new(PadState::default()),
            last_sent: Mutex::new(Instant::now()),
            monitor: Mutex::new(LinkMonitor::new(SILENCE_LIMIT, Instant::now())),
            seq: AtomicU32::new(0),
            closed: AtomicBool::new(false),
        });
        // Announce the pad right away; the host only counts a phone as connected once data arrives.
        let _ = shared.send_current();
        let worker = shared.clone();
        let heartbeat = thread::spawn(move || {
            while !worker.closed.load(Ordering::Relaxed) {
                thread::sleep(HEARTBEAT_POLL);
                let idle = worker.last_sent.lock().unwrap().elapsed();
                if idle >= HEARTBEAT && !worker.closed.load(Ordering::Relaxed) {
                    let _ = worker.send_current();
                }
            }
        });
        let worker = shared.clone();
        let receiver = thread::spawn(move || worker.listen());
        Self {
            shared,
            threads: Mutex::new(vec![heartbeat, receiver]),
        }
    }

    /// Sets the full gamepad state and sends it immediately.
    pub fn set_state(&self, state: PadState) -> Result<(), ClientError> {
        if self.shared.closed.load(Ordering::Relaxed) {
            return Err(ClientError::Closed);
        }
        *self.shared.state.lock().unwrap() = state;
        self.shared.send_current()
    }

    /// False once the connection was closed or the host is gone: a send failed,
    /// or a host that acks went silent.
    pub fn is_alive(&self) -> bool {
        !self.shared.closed.load(Ordering::Relaxed)
            && !self.shared.monitor.lock().unwrap().is_lost(Instant::now())
    }

    /// Stops sending. The host releases the pad shortly after.
    pub fn close(&self) {
        self.shared.closed.store(true, Ordering::Relaxed);
        for handle in self.threads.lock().unwrap().drain(..) {
            let _ = handle.join();
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.close();
    }
}

fn now_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_micros() as u64)
}
