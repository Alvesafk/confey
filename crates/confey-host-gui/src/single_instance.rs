// SPDX-License-Identifier: GPL-3.0-or-later

//! Keeps one window per user. The first instance owns a loopback UDP port and answers the next
//! launch, which asks it to show its window and then exits.

use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const PORT: u16 = 47891;

const SHOW_REQUEST: &[u8] = b"confey-show-window";
const ACK: &[u8] = b"confey-ok";
const ACK_TIMEOUT: Duration = Duration::from_millis(500);
const POLL_INTERVAL: Duration = Duration::from_millis(100);

pub enum Claim {
    First(Guard),
    AlreadyRunning,
    /// Something that is not confey holds the port. Starting anyway beats refusing to start.
    Unguarded,
}

pub fn default_addr() -> SocketAddr {
    (Ipv4Addr::LOCALHOST, PORT).into()
}

/// Dropping the guard stops its thread and releases the port.
pub struct Guard {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

pub fn claim(addr: SocketAddr, on_show: impl Fn() + Send + 'static) -> Claim {
    match UdpSocket::bind(addr) {
        Ok(socket) => match Guard::start(socket, on_show) {
            Ok(guard) => Claim::First(guard),
            Err(_) => Claim::Unguarded,
        },
        Err(_) if ask_to_show(addr) => Claim::AlreadyRunning,
        Err(_) => Claim::Unguarded,
    }
}

fn ask_to_show(addr: SocketAddr) -> bool {
    let probe = || -> io::Result<bool> {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        socket.set_read_timeout(Some(ACK_TIMEOUT))?;
        socket.send_to(SHOW_REQUEST, addr)?;
        let mut buf = [0; 32];
        let (len, from) = socket.recv_from(&mut buf)?;
        Ok(from == addr && &buf[..len] == ACK)
    };
    probe().unwrap_or(false)
}

impl Guard {
    fn start(socket: UdpSocket, on_show: impl Fn() + Send + 'static) -> io::Result<Self> {
        socket.set_read_timeout(Some(POLL_INTERVAL))?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread = thread::Builder::new()
            .name("single-instance".into())
            .spawn({
                let stop = stop.clone();
                move || answer_requests(&socket, &stop, on_show)
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn answer_requests(socket: &UdpSocket, stop: &AtomicBool, on_show: impl Fn()) {
    let mut buf = [0; 32];
    while !stop.load(Ordering::Relaxed) {
        match socket.recv_from(&mut buf) {
            Ok((len, from)) if &buf[..len] == SHOW_REQUEST => {
                on_show();
                let _ = socket.send_to(ACK, from);
            }
            Ok(_) => {}
            // Windows reports an ICMP port-unreachable from an earlier reply as a read error.
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                ) => {}
            Err(_) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn free_addr() -> SocketAddr {
        UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
    }

    fn counter() -> (Arc<AtomicUsize>, impl Fn() + Send + 'static) {
        let count = Arc::new(AtomicUsize::new(0));
        let hits = count.clone();
        (count, move || {
            hits.fetch_add(1, Ordering::SeqCst);
        })
    }

    #[test]
    fn first_claim_wins() {
        let (count, on_show) = counter();
        assert!(matches!(claim(free_addr(), on_show), Claim::First(_)));
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn second_claim_sees_the_first_and_asks_it_to_show_once() {
        let addr = free_addr();
        let (count, on_show) = counter();
        let Claim::First(_guard) = claim(addr, on_show) else {
            panic!("expected to be first");
        };
        let (second_count, second_on_show) = counter();
        assert!(matches!(claim(addr, second_on_show), Claim::AlreadyRunning));
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert_eq!(second_count.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_port_held_by_another_program_fails_open() {
        let stranger = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let (count, on_show) = counter();
        let claim = claim(stranger.local_addr().unwrap(), on_show);
        assert!(matches!(claim, Claim::Unguarded));
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn stray_datagrams_do_not_show_the_window() {
        let addr = free_addr();
        let (count, on_show) = counter();
        let Claim::First(_guard) = claim(addr, on_show) else {
            panic!("expected to be first");
        };
        let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        sender.send_to(b"hello", addr).unwrap();
        assert!(ask_to_show(addr));
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn dropping_the_guard_frees_the_port() {
        let addr = free_addr();
        let Claim::First(guard) = claim(addr, || {}) else {
            panic!("expected to be first");
        };
        drop(guard);
        assert!(matches!(claim(addr, || {}), Claim::First(_)));
    }
}
