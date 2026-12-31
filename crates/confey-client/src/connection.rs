// SPDX-License-Identifier: GPL-3.0-or-later

//! An open link to a PC that carries the gamepad state and reconnects on its own.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use confey_net::Client;
use confey_proto::{InputPacket, PadState};

use crate::ClientError;
use crate::link::{Link, LinkMonitor, Timing};

/// The host drops the pad after 500 ms of silence, so resend well before that.
const HEARTBEAT: Duration = Duration::from_millis(100);
/// Upper bound on how long a worker thread takes to notice `close()`, apart from `RECV_WAIT`.
const POLL: Duration = Duration::from_millis(25);
const RECV_WAIT: Duration = Duration::from_millis(100);
const FIRST_BACKOFF: Duration = Duration::from_millis(250);
const MAX_BACKOFF: Duration = Duration::from_secs(2);
const PAD_ID: u8 = 0;

/// Opens a fresh link to the same PC. The argument says whether to stop early
/// because the connection was closed meanwhile.
pub(crate) type Reconnect =
    Box<dyn Fn(&dyn Fn() -> bool) -> Result<Client, ClientError> + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Connected,
    Reconnecting,
    Lost,
    Closed,
}

struct Control {
    phase: Phase,
    nudged: bool,
}

enum Wake {
    Elapsed,
    Nudged,
    Closed,
}

/// The current client and what has been seen on it, swapped together on reconnect
/// so a late ack or error from the old client cannot touch the new link's monitor.
struct Channel {
    client: Arc<Client>,
    monitor: LinkMonitor,
}

struct Shared {
    channel: Mutex<Channel>,
    /// Also held while sending, which keeps datagrams in sequence order.
    state: Mutex<PadState>,
    last_sent: Mutex<Instant>,
    seq: AtomicU32,
    control: Mutex<Control>,
    wake: Condvar,
    reconnect: Reconnect,
    timing: Timing,
}

impl Shared {
    fn control(&self) -> MutexGuard<'_, Control> {
        self.control.lock().unwrap()
    }

    fn phase(&self) -> Phase {
        self.control().phase
    }

    /// Moves to `to` unless the connection was closed meanwhile.
    fn enter(&self, to: Phase) -> bool {
        let mut control = self.control();
        if control.phase == Phase::Closed {
            return false;
        }
        control.phase = to;
        self.wake.notify_all();
        true
    }

    /// Sleeps up to `delay`; true when the connection was closed.
    fn pause(&self, delay: Duration) -> bool {
        let control = self.control();
        let (control, _) = self
            .wake
            .wait_timeout_while(control, delay, |control| control.phase != Phase::Closed)
            .unwrap();
        control.phase == Phase::Closed
    }

    /// Like [`Shared::pause`], but a nudge also ends the wait and is consumed.
    fn wait(&self, delay: Duration) -> Wake {
        let control = self.control();
        let (mut control, _) = self
            .wake
            .wait_timeout_while(control, delay, |control| {
                control.phase != Phase::Closed && !control.nudged
            })
            .unwrap();
        if control.phase == Phase::Closed {
            Wake::Closed
        } else if std::mem::take(&mut control.nudged) {
            Wake::Nudged
        } else {
            Wake::Elapsed
        }
    }

    fn send_current(&self) {
        let state = self.state.lock().unwrap();
        self.send(&state);
    }

    fn send(&self, state: &PadState) {
        let packet = InputPacket {
            seq: self.seq.fetch_add(1, Ordering::Relaxed),
            timestamp_us: now_us(),
            pad_id: PAD_ID,
            state: *state,
        };
        let client = self.channel.lock().unwrap().client.clone();
        let result = client.send(&packet.encode());
        *self.last_sent.lock().unwrap() = Instant::now();
        if result.is_err() {
            self.on_channel(&client, LinkMonitor::failed);
        }
    }

    fn on_channel(&self, client: &Arc<Client>, update: impl FnOnce(&mut LinkMonitor)) {
        let mut channel = self.channel.lock().unwrap();
        if Arc::ptr_eq(&channel.client, client) {
            update(&mut channel.monitor);
        }
    }

    fn listen(&self) {
        while matches!(self.phase(), Phase::Connected | Phase::Reconnecting) {
            let client = self.channel.lock().unwrap().client.clone();
            match client.recv(RECV_WAIT) {
                Ok(Some(_)) => self.on_channel(&client, |monitor| monitor.heard(Instant::now())),
                Ok(None) => {}
                Err(_) => {
                    self.on_channel(&client, LinkMonitor::failed);
                    self.pause(POLL);
                }
            }
        }
    }

    fn run(&self) {
        loop {
            match self.phase() {
                Phase::Connected => self.beat(),
                Phase::Reconnecting => self.recover(),
                Phase::Lost | Phase::Closed => return,
            }
        }
    }

    fn beat(&self) {
        if self.pause(POLL) {
            return;
        }
        let lost = self.channel.lock().unwrap().monitor.is_lost(Instant::now());
        if lost {
            self.enter(Phase::Reconnecting);
            return;
        }
        let idle = self.last_sent.lock().unwrap().elapsed();
        if idle >= HEARTBEAT {
            let state = self.state.lock().unwrap();
            if self.phase() == Phase::Connected {
                self.send(&state);
            }
        }
    }

    fn recover(&self) {
        let started = Instant::now();
        let mut attempt = 0;
        loop {
            if let Ok(client) = (self.reconnect)(&|| self.phase() == Phase::Closed) {
                self.resume(client);
                return;
            }
            let left = self.timing.give_up.saturating_sub(started.elapsed());
            if left.is_zero() {
                self.enter(Phase::Lost);
                return;
            }
            match self.wait(backoff(attempt).min(left)) {
                Wake::Closed => return,
                Wake::Nudged => attempt = 0,
                Wake::Elapsed => attempt += 1,
            }
        }
    }

    fn resume(&self, client: Client) {
        {
            let mut channel = self.channel.lock().unwrap();
            channel.client = Arc::new(client);
            channel.monitor.reset(Instant::now());
        }
        // Held buttons must reach the PC at once, not on the next heartbeat.
        let state = self.state.lock().unwrap();
        if self.enter(Phase::Connected) {
            self.send(&state);
        }
    }
}

fn backoff(attempt: u32) -> Duration {
    (FIRST_BACKOFF * 2u32.pow(attempt.min(3))).min(MAX_BACKOFF)
}

pub struct Connection {
    shared: Arc<Shared>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Connection {
    pub(crate) fn start(client: Client, reconnect: Reconnect, timing: Timing) -> Self {
        let shared = Arc::new(Shared {
            channel: Mutex::new(Channel {
                client: Arc::new(client),
                monitor: LinkMonitor::new(timing.silence_limit, Instant::now()),
            }),
            state: Mutex::new(PadState::default()),
            last_sent: Mutex::new(Instant::now()),
            seq: AtomicU32::new(0),
            control: Mutex::new(Control {
                phase: Phase::Connected,
                nudged: false,
            }),
            wake: Condvar::new(),
            reconnect,
            timing,
        });
        // Announce the pad right away; the host only counts a phone as connected once data arrives.
        shared.send_current();
        let heartbeat = {
            let shared = shared.clone();
            thread::spawn(move || shared.run())
        };
        let receiver = {
            let shared = shared.clone();
            thread::spawn(move || shared.listen())
        };
        Self {
            shared,
            threads: Mutex::new(vec![heartbeat, receiver]),
        }
    }

    /// Sets the full gamepad state and sends it immediately. While reconnecting
    /// the state is kept and sent once the PC is back.
    pub fn set_state(&self, state: PadState) -> Result<(), ClientError> {
        let mut held = self.shared.state.lock().unwrap();
        match self.shared.phase() {
            Phase::Lost | Phase::Closed => Err(ClientError::Closed),
            Phase::Reconnecting => {
                *held = state;
                Ok(())
            }
            Phase::Connected => {
                *held = state;
                self.shared.send(&held);
                Ok(())
            }
        }
    }

    pub fn link(&self) -> Link {
        match self.shared.phase() {
            Phase::Connected => Link::Connected,
            Phase::Reconnecting => Link::Reconnecting,
            Phase::Lost | Phase::Closed => Link::Lost,
        }
    }

    /// Retries at once and restarts the backoff, e.g. because the network just came back.
    pub fn nudge(&self) {
        let mut control = self.shared.control();
        if control.phase == Phase::Reconnecting {
            control.nudged = true;
            self.shared.wake.notify_all();
        }
    }

    /// Stops sending and reconnecting. The host releases the pad shortly after.
    pub fn close(&self) {
        self.shared.control().phase = Phase::Closed;
        self.shared.wake.notify_all();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_up_to_a_cap() {
        let waits: Vec<u128> = (0..6).map(|n| backoff(n).as_millis()).collect();
        assert_eq!(waits, [250, 500, 1000, 2000, 2000, 2000]);
    }
}
