// SPDX-License-Identifier: GPL-3.0-or-later

//! Round-trip statistics, kept free of sockets and clocks so they can be unit tested.

use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
pub struct RttSummary {
    pub sent: u64,
    pub received: u64,
    /// `None` when no echo came back.
    pub stats: Option<RttStats>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RttStats {
    pub min: Duration,
    pub mean: Duration,
    pub p50: Duration,
    pub p95: Duration,
    pub p99: Duration,
    pub max: Duration,
    /// Mean absolute difference between consecutive samples, in the order given.
    pub jitter: Duration,
}

impl RttSummary {
    /// `samples` are the round trips that came back, in the order the packets were sent.
    /// `sent` is how many packets went out, so lost packets show up as loss.
    ///
    /// Percentiles use the nearest-rank definition: the p-th percentile of `n`
    /// sorted samples is the one at 1-based rank `ceil(p / 100 * n)`.
    pub fn from(samples: &[Duration], sent: u64) -> Self {
        let received = samples.len() as u64;
        if samples.is_empty() {
            return Self {
                sent,
                received,
                stats: None,
            };
        }
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        let total: u128 = sorted.iter().map(Duration::as_nanos).sum();
        let steps: u128 = samples
            .windows(2)
            .map(|pair| pair[0].abs_diff(pair[1]).as_nanos())
            .sum();
        let stats = RttStats {
            min: sorted[0],
            mean: nanos(total / u128::from(received)),
            p50: nearest_rank(&sorted, 50),
            p95: nearest_rank(&sorted, 95),
            p99: nearest_rank(&sorted, 99),
            max: sorted[sorted.len() - 1],
            jitter: nanos(steps / (samples.len() as u128 - 1).max(1)),
        };
        Self {
            sent,
            received,
            stats: Some(stats),
        }
    }

    pub fn loss_percent(&self) -> f64 {
        if self.sent == 0 {
            return 0.0;
        }
        100.0 * self.sent.saturating_sub(self.received) as f64 / self.sent as f64
    }
}

fn nearest_rank(sorted: &[Duration], percentile: usize) -> Duration {
    let rank = (percentile * sorted.len()).div_ceil(100).max(1);
    sorted[rank - 1]
}

fn nanos(value: u128) -> Duration {
    Duration::from_nanos(u64::try_from(value).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(values: &[u64]) -> Vec<Duration> {
        values.iter().map(|&v| Duration::from_millis(v)).collect()
    }

    #[test]
    fn no_samples_means_total_loss_and_no_stats() {
        let summary = RttSummary::from(&[], 10);
        assert_eq!(summary.stats, None);
        assert_eq!(summary.received, 0);
        assert_eq!(summary.loss_percent(), 100.0);
    }

    #[test]
    fn nothing_sent_is_not_a_division_by_zero() {
        let summary = RttSummary::from(&[], 0);
        assert_eq!(summary.loss_percent(), 0.0);
    }

    #[test]
    fn single_sample_fills_every_statistic() {
        let summary = RttSummary::from(&ms(&[7]), 1);
        assert_eq!(summary.loss_percent(), 0.0);
        let stats = summary.stats.unwrap();
        let seven = Duration::from_millis(7);
        assert_eq!(
            [
                stats.min, stats.mean, stats.p50, stats.p95, stats.p99, stats.max
            ],
            [seven; 6]
        );
        assert_eq!(stats.jitter, Duration::ZERO);
    }

    #[test]
    fn percentiles_use_nearest_rank() {
        let samples: Vec<u64> = (1..=100).rev().collect();
        let stats = RttSummary::from(&ms(&samples), 100).stats.unwrap();
        assert_eq!(stats.min, Duration::from_millis(1));
        assert_eq!(stats.p50, Duration::from_millis(50));
        assert_eq!(stats.p95, Duration::from_millis(95));
        assert_eq!(stats.p99, Duration::from_millis(99));
        assert_eq!(stats.max, Duration::from_millis(100));
        assert_eq!(stats.mean, Duration::from_micros(50_500));
    }

    #[test]
    fn rank_rounds_up_for_small_sets() {
        let stats = RttSummary::from(&ms(&[1, 2, 3, 4]), 4).stats.unwrap();
        assert_eq!(stats.p50, Duration::from_millis(2));
        assert_eq!(stats.p95, Duration::from_millis(4));
        assert_eq!(stats.p99, Duration::from_millis(4));
    }

    #[test]
    fn jitter_follows_send_order_not_sorted_order() {
        let stats = RttSummary::from(&ms(&[10, 20, 10, 20]), 4).stats.unwrap();
        assert_eq!(stats.jitter, Duration::from_millis(10));
        let steady = RttSummary::from(&ms(&[10, 10, 10]), 3).stats.unwrap();
        assert_eq!(steady.jitter, Duration::ZERO);
    }

    #[test]
    fn loss_is_the_share_of_packets_without_an_echo() {
        let summary = RttSummary::from(&ms(&[1; 90]), 100);
        assert_eq!(summary.received, 90);
        assert!((summary.loss_percent() - 10.0).abs() < 1e-9);
    }
}
