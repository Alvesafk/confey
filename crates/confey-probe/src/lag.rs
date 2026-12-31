// SPDX-License-Identifier: GPL-3.0-or-later

//! A UDP forwarder that delays and drops datagrams, to test the link under bad network conditions.
//!
//! The scheduling lives in [`Lane`], which never touches a socket or a clock,
//! so delay, jitter and loss can be tested with made-up instants.

use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;
use std::io::ErrorKind;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

const MAX_DATAGRAM: usize = 65535;
const IDLE_WAIT: Duration = Duration::from_millis(50);
/// Socket read timeouts are rounded up to the kernel tick (about 4 ms here), which would
/// release datagrams late. Within this window of the next release the loop polls instead.
const SPIN_WINDOW: Duration = Duration::from_millis(5);
const REPORT_EVERY: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug)]
pub struct Impairment {
    pub delay: Duration,
    /// Each datagram is delayed by `delay` plus a uniform amount in `[-jitter, +jitter]`, never below zero.
    pub jitter: Duration,
    pub loss_percent: f64,
}

/// splitmix64: tiny, fast and good enough to pick which datagrams to drop.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

struct Queued<T> {
    release: Instant,
    order: u64,
    item: T,
}

impl<T> PartialEq for Queued<T> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl<T> Eq for Queued<T> {}

impl<T> PartialOrd for Queued<T> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<T> Ord for Queued<T> {
    /// Earliest release first; arrival order breaks ties so equal delays stay in order.
    fn cmp(&self, other: &Self) -> Ordering {
        (self.release, self.order).cmp(&(other.release, other.order))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LaneCounts {
    pub forwarded: u64,
    pub dropped: u64,
}

/// One direction of the degraded link.
pub struct Lane<T> {
    impairment: Impairment,
    rng: Rng,
    queue: BinaryHeap<Reverse<Queued<T>>>,
    arrivals: u64,
    counts: LaneCounts,
}

impl<T> Lane<T> {
    pub fn new(impairment: Impairment, seed: u64) -> Self {
        Self {
            impairment,
            rng: Rng(seed),
            queue: BinaryHeap::new(),
            arrivals: 0,
            counts: LaneCounts::default(),
        }
    }

    pub fn counts(&self) -> LaneCounts {
        self.counts
    }

    /// Takes in a datagram that arrived at `now`: drops it or schedules its release.
    pub fn push(&mut self, now: Instant, item: T) {
        if self.rng.next_f64() * 100.0 < self.impairment.loss_percent {
            self.counts.dropped += 1;
            return;
        }
        let order = self.arrivals;
        self.arrivals += 1;
        let release = now + self.draw_delay();
        self.queue.push(Reverse(Queued {
            release,
            order,
            item,
        }));
    }

    /// Removes and returns every datagram whose release time is at or before `now`, earliest first.
    pub fn due(&mut self, now: Instant) -> Vec<T> {
        let mut out = Vec::new();
        while self
            .queue
            .peek()
            .is_some_and(|Reverse(next)| next.release <= now)
        {
            if let Some(Reverse(next)) = self.queue.pop() {
                self.counts.forwarded += 1;
                out.push(next.item);
            }
        }
        out
    }

    pub fn next_release(&self) -> Option<Instant> {
        self.queue.peek().map(|Reverse(next)| next.release)
    }

    fn draw_delay(&mut self) -> Duration {
        let delay = self.impairment.delay.as_nanos() as i128;
        let jitter = self.impairment.jitter.as_nanos() as i128;
        let offset = (self.rng.next_u64() as i128).rem_euclid(2 * jitter + 1) - jitter;
        Duration::from_nanos((delay + offset).max(0) as u64)
    }
}

pub struct LagOptions {
    pub listen: SocketAddr,
    pub to: String,
    pub impairment: Impairment,
    pub seed: u64,
}

/// Forwards between the phone, which talks to `listen`, and the host at `to`.
///
/// One socket serves both sides. The host sees this socket as its peer, so
/// datagrams from the host's address belong to the phone and everything else
/// comes from the phone.
pub fn run(options: &LagOptions) -> Result<(), Box<dyn std::error::Error>> {
    let host = options
        .to
        .to_socket_addrs()?
        .next()
        .ok_or("--to did not resolve to an address")?;
    let socket = UdpSocket::bind(options.listen)?;
    println!(
        "forwarding {} <-> {host}, delay={:?} jitter={:?} loss={}% seed={}",
        socket.local_addr()?,
        options.impairment.delay,
        options.impairment.jitter,
        options.impairment.loss_percent,
        options.seed
    );

    let mut to_host: Lane<Vec<u8>> = Lane::new(options.impairment, options.seed);
    let mut to_phone: Lane<Vec<u8>> = Lane::new(options.impairment, options.seed ^ !0);
    let mut phone: Option<SocketAddr> = None;
    let mut buf = vec![0; MAX_DATAGRAM];
    let mut last_report = Instant::now();
    let mut reported = (LaneCounts::default(), LaneCounts::default());
    loop {
        let now = Instant::now();
        for datagram in to_host.due(now) {
            socket.send_to(&datagram, host)?;
        }
        if let Some(phone) = phone {
            for datagram in to_phone.due(now) {
                socket.send_to(&datagram, phone)?;
            }
        }

        let next = [to_host.next_release(), to_phone.next_release()]
            .into_iter()
            .flatten()
            .min();
        let wait = next.map_or(IDLE_WAIT, |at| at.saturating_duration_since(now));
        if let Some((len, from)) = wait_for_datagram(&socket, wait, &mut buf)? {
            let arrived = Instant::now();
            if from == host {
                to_phone.push(arrived, buf[..len].to_vec());
            } else {
                phone = Some(from);
                to_host.push(arrived, buf[..len].to_vec());
            }
        }

        if now.duration_since(last_report) >= REPORT_EVERY {
            last_report = now;
            let counts = (to_host.counts(), to_phone.counts());
            if counts != reported {
                reported = counts;
                println!(
                    "phone->host forwarded={} dropped={}  host->phone forwarded={} dropped={}",
                    counts.0.forwarded, counts.0.dropped, counts.1.forwarded, counts.1.dropped
                );
            }
        }
    }
}

/// Waits up to about `wait` for a datagram, blocking while the deadline is far and polling when it is near.
fn wait_for_datagram(
    socket: &UdpSocket,
    wait: Duration,
    buf: &mut [u8],
) -> std::io::Result<Option<(usize, SocketAddr)>> {
    let near = wait <= SPIN_WINDOW;
    socket.set_nonblocking(near)?;
    if !near {
        socket.set_read_timeout(Some(wait - SPIN_WINDOW))?;
    }
    match socket.recv_from(buf) {
        Ok(received) => Ok(Some(received)),
        Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            if near {
                std::hint::spin_loop();
            }
            Ok(None)
        }
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane(delay_ms: u64, jitter_ms: u64, loss_percent: f64, seed: u64) -> Lane<u32> {
        Lane::new(
            Impairment {
                delay: Duration::from_millis(delay_ms),
                jitter: Duration::from_millis(jitter_ms),
                loss_percent,
            },
            seed,
        )
    }

    #[test]
    fn datagrams_wait_for_the_delay_and_keep_their_order() {
        let mut lane = lane(10, 0, 0.0, 1);
        let t0 = Instant::now();
        lane.push(t0, 1);
        lane.push(t0 + Duration::from_millis(1), 2);
        lane.push(t0 + Duration::from_millis(1), 3);
        assert!(lane.due(t0 + Duration::from_millis(9)).is_empty());
        assert_eq!(lane.next_release(), Some(t0 + Duration::from_millis(10)));
        assert_eq!(lane.due(t0 + Duration::from_millis(10)), vec![1]);
        assert_eq!(lane.due(t0 + Duration::from_millis(50)), vec![2, 3]);
        assert_eq!(lane.next_release(), None);
    }

    #[test]
    fn a_zero_delay_lane_releases_immediately() {
        let mut lane = lane(0, 0, 0.0, 1);
        let t0 = Instant::now();
        lane.push(t0, 7);
        assert_eq!(lane.due(t0), vec![7]);
    }

    #[test]
    fn jitter_larger_than_the_delay_clamps_at_zero_instead_of_going_negative() {
        let mut lane = lane(2, 10, 0.0, 42);
        let t0 = Instant::now();
        for id in 0..10_000 {
            lane.push(t0, id);
        }
        let (mut earliest, mut latest) = (Duration::MAX, Duration::ZERO);
        while let Some(at) = lane.next_release() {
            assert!(at >= t0);
            earliest = earliest.min(at - t0);
            latest = latest.max(at - t0);
            lane.due(at);
        }
        assert_eq!(earliest, Duration::ZERO);
        assert!(latest > Duration::from_millis(11) && latest <= Duration::from_millis(12));
    }

    #[test]
    fn jitter_spreads_delays_around_the_nominal_value() {
        let mut lane = lane(20, 5, 0.0, 3);
        let t0 = Instant::now();
        for id in 0..10_000 {
            lane.push(t0, id);
        }
        let mut sum = Duration::ZERO;
        while let Some(at) = lane.next_release() {
            let delay = at - t0;
            assert!(delay >= Duration::from_millis(15) && delay <= Duration::from_millis(25));
            sum += delay;
            lane.due(at);
        }
        let mean_ms = sum.as_secs_f64() * 1000.0 / 10_000.0;
        assert!((mean_ms - 20.0).abs() < 0.2, "mean delay {mean_ms} ms");
    }

    #[test]
    fn loss_rate_matches_the_setting() {
        let mut lane = lane(0, 0, 5.0, 12345);
        let t0 = Instant::now();
        let total = 100_000;
        for id in 0..total {
            lane.push(t0, id);
        }
        let dropped = lane.counts().dropped as f64 / f64::from(total) * 100.0;
        assert!((dropped - 5.0).abs() < 0.5, "dropped {dropped}%");
        assert_eq!(
            lane.due(t0).len() as u64 + lane.counts().dropped,
            u64::from(total)
        );
    }

    #[test]
    fn loss_extremes_are_exact() {
        let t0 = Instant::now();
        let mut none = lane(0, 0, 0.0, 9);
        let mut all = lane(0, 0, 100.0, 9);
        for id in 0..1000 {
            none.push(t0, id);
            all.push(t0, id);
        }
        assert_eq!(none.due(t0).len(), 1000);
        assert!(all.due(t0).is_empty());
    }

    #[test]
    fn the_same_seed_drops_the_same_datagrams() {
        let t0 = Instant::now();
        let survivors = |seed| {
            let mut lane = lane(0, 0, 30.0, seed);
            (0..200).for_each(|id| lane.push(t0, id));
            lane.due(t0)
        };
        assert_eq!(survivors(5), survivors(5));
        assert_ne!(survivors(5), survivors(6));
    }
}
