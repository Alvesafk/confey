// SPDX-License-Identifier: GPL-3.0-or-later

//! Decides whether the host is still reachable, from what was sent and heard.

use std::time::{Duration, Instant};

/// How long the host may stay silent before the link counts as lost.
pub const SILENCE_LIMIT: Duration = Duration::from_secs(1);
/// How long reconnecting may keep failing before the connection gives up.
pub const GIVE_UP: Duration = Duration::from_secs(30);
/// How long a reconnect listens for the PC over mDNS, in case its address changed.
pub const DISCOVERY_WAIT: Duration = Duration::from_secs(2);

/// What the phone currently knows about its link to the PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Connected,
    /// The PC stopped answering; input is kept and sent once it is back.
    Reconnecting,
    /// Reconnecting gave up, or the connection was closed. Terminal.
    Lost,
}

/// How quickly a connection notices a lost PC and how long it tries to get it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    pub silence_limit: Duration,
    pub give_up: Duration,
    /// Zero skips mDNS while reconnecting.
    pub discovery_wait: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            silence_limit: SILENCE_LIMIT,
            give_up: GIVE_UP,
            discovery_wait: DISCOVERY_WAIT,
        }
    }
}

/// Pure bookkeeping: every method takes the current time, so tests can simulate it.
///
/// Silence only counts once the host has acked at least once on this link.
/// Hosts older than the ack never send anything, and treating their silence
/// as loss would reconnect to them over and over. Against such a host only a
/// failed send reveals a lost link.
#[derive(Debug)]
pub(crate) struct LinkMonitor {
    silence_limit: Duration,
    heard_ack: bool,
    last_heard: Instant,
    send_failed: bool,
}

impl LinkMonitor {
    pub(crate) fn new(silence_limit: Duration, now: Instant) -> Self {
        Self {
            silence_limit,
            heard_ack: false,
            last_heard: now,
            send_failed: false,
        }
    }

    /// The host sent a valid datagram, such as an ack.
    pub(crate) fn heard(&mut self, now: Instant) {
        self.heard_ack = true;
        self.last_heard = now;
    }

    /// Sending or receiving on the socket failed, e.g. Wi-Fi dropped or the host port closed.
    pub(crate) fn failed(&mut self) {
        self.send_failed = true;
    }

    pub(crate) fn is_lost(&self, now: Instant) -> bool {
        self.send_failed
            || (self.heard_ack
                && now.saturating_duration_since(self.last_heard) > self.silence_limit)
    }

    /// Starts over on a fresh link; the new host has to ack before silence counts again.
    pub(crate) fn reset(&mut self, now: Instant) {
        *self = Self::new(self.silence_limit, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: Duration = Duration::from_secs(1);

    fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    #[test]
    fn a_fresh_link_is_not_lost() {
        let start = Instant::now();
        assert!(!LinkMonitor::new(LIMIT, start).is_lost(start));
    }

    #[test]
    fn an_old_host_that_never_acks_is_never_lost_to_silence() {
        let start = Instant::now();
        let monitor = LinkMonitor::new(LIMIT, start);
        assert!(!monitor.is_lost(start + Duration::from_secs(3600)));
    }

    #[test]
    fn a_failed_send_loses_the_link_even_without_acks() {
        let start = Instant::now();
        let mut monitor = LinkMonitor::new(LIMIT, start);
        monitor.failed();
        assert!(monitor.is_lost(start));
    }

    #[test]
    fn silence_after_an_ack_loses_the_link_only_past_the_limit() {
        let start = Instant::now();
        let mut monitor = LinkMonitor::new(LIMIT, start);
        monitor.heard(start);
        assert!(!monitor.is_lost(start + LIMIT));
        assert!(monitor.is_lost(start + LIMIT + ms(1)));
    }

    #[test]
    fn steady_acks_keep_the_link() {
        let start = Instant::now();
        let mut monitor = LinkMonitor::new(LIMIT, start);
        for step in 0..100 {
            let now = start + ms(100) * step;
            monitor.heard(now);
            assert!(!monitor.is_lost(now + ms(900)));
        }
    }

    #[test]
    fn the_limit_is_a_parameter() {
        let start = Instant::now();
        let mut monitor = LinkMonitor::new(ms(200), start);
        monitor.heard(start);
        assert!(!monitor.is_lost(start + ms(200)));
        assert!(monitor.is_lost(start + ms(201)));
    }

    #[test]
    fn reset_clears_a_failure() {
        let start = Instant::now();
        let mut monitor = LinkMonitor::new(LIMIT, start);
        monitor.failed();
        monitor.reset(start + ms(10));
        assert!(!monitor.is_lost(start + ms(10)));
    }

    #[test]
    fn after_reset_silence_waits_for_the_new_host_to_ack() {
        let start = Instant::now();
        let mut monitor = LinkMonitor::new(LIMIT, start);
        monitor.heard(start);
        let reconnected = start + Duration::from_secs(5);
        monitor.reset(reconnected);
        assert!(
            !monitor.is_lost(reconnected + Duration::from_secs(60)),
            "the new host may be an old one that never acks"
        );

        monitor.heard(reconnected + ms(50));
        assert!(!monitor.is_lost(reconnected + ms(50) + LIMIT));
        assert!(monitor.is_lost(reconnected + ms(51) + LIMIT));
    }
}
