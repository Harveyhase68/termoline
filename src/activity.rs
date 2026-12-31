//! RX activity tracker for sidebar session indicators.
//!
//! Specification:
//! - 100% bar when data arrived within the last 1 second (>= 1 packet/second).
//! - 0% bar when no data has been received for 30 seconds or longer.
//! - Smooth linear decay between 1 s and 30 s.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Threshold below which the activity bar stays at 100%.
pub const FULL_ACTIVITY_SECS: f32 = 1.0;
/// Threshold at or above which the activity bar reaches 0%.
pub const ZERO_ACTIVITY_SECS: f32 = 30.0;

/// Tracks recent RX arrival instants for one terminal session.
#[derive(Default, Debug)]
pub struct RxActivity {
    last_rx: Option<Instant>,
    /// Timestamps of RX chunks within the recent rolling window (for bytes/s rate display).
    recent_chunks: VecDeque<(Instant, usize)>,
}

impl RxActivity {
    /// Record an incoming RX chunk at `now`.
    pub fn record_at(&mut self, now: Instant, byte_count: usize) {
        if byte_count == 0 {
            return;
        }
        self.last_rx = Some(now);
        self.recent_chunks.push_back((now, byte_count));
        self.prune_at(now);
    }

    /// Reset all activity history (e.g. on clear or fresh session).
    pub fn reset(&mut self) {
        self.last_rx = None;
        self.recent_chunks.clear();
    }

    fn prune_at(&mut self, now: Instant) {
        let cutoff = Duration::from_secs(3);
        while let Some(&(t, _)) = self.recent_chunks.front() {
            if now.saturating_duration_since(t) > cutoff {
                self.recent_chunks.pop_front();
            } else {
                break;
            }
        }
    }

    /// Seconds elapsed since the last RX byte arrived, if any.
    pub fn elapsed_secs_at(&self, now: Instant) -> Option<f32> {
        self.last_rx.map(|t| now.saturating_duration_since(t).as_secs_f32())
    }

    /// Normalized activity level in `0.0..=1.0` at `now`.
    ///
    /// - `None` (never received data) -> `0.0`
    /// - `elapsed <= 1.0 s` -> `1.0` (100%)
    /// - `elapsed >= 30.0 s` -> `0.0` (0%)
    /// - `1.0 s < elapsed < 30.0 s` -> linear decay `(30.0 - elapsed) / 29.0`
    pub fn level_at(&self, now: Instant) -> f32 {
        let Some(elapsed) = self.elapsed_secs_at(now) else {
            return 0.0;
        };
        level_from_elapsed_secs(elapsed)
    }

    /// Whether the bar is actively animating / decaying and warrants frequent UI repaints.
    pub fn is_animating_at(&self, now: Instant) -> bool {
        self.elapsed_secs_at(now).is_some_and(|e| e < ZERO_ACTIVITY_SECS + 0.5)
    }

    /// Average incoming throughput in bytes/second over the last 3 seconds.
    pub fn bytes_per_sec_at(&self, now: Instant) -> f32 {
        let window = Duration::from_secs(3);
        let sum: usize = self
            .recent_chunks
            .iter()
            .filter(|&&(t, _)| now.saturating_duration_since(t) <= window)
            .map(|&(_, n)| n)
            .sum();
        if sum == 0 {
            return 0.0;
        }
        sum as f32 / 3.0
    }
}

/// Pure mapping from elapsed seconds since last RX to activity bar level `0.0..=1.0`.
pub fn level_from_elapsed_secs(elapsed: f32) -> f32 {
    if elapsed <= FULL_ACTIVITY_SECS {
        1.0
    } else if elapsed >= ZERO_ACTIVITY_SECS {
        0.0
    } else {
        ((ZERO_ACTIVITY_SECS - elapsed) / (ZERO_ACTIVITY_SECS - FULL_ACTIVITY_SECS)).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_curve_matches_spec() {
        assert_eq!(level_from_elapsed_secs(0.0), 1.0);
        assert_eq!(level_from_elapsed_secs(0.5), 1.0);
        assert_eq!(level_from_elapsed_secs(1.0), 1.0);
        assert!((level_from_elapsed_secs(15.5) - 0.5).abs() < 1e-4);
        assert_eq!(level_from_elapsed_secs(30.0), 0.0);
        assert_eq!(level_from_elapsed_secs(120.0), 0.0);
    }

    #[test]
    fn tracker_records_and_decays() {
        let mut tracker = RxActivity::default();
        let t0 = Instant::now();
        assert_eq!(tracker.level_at(t0), 0.0);

        tracker.record_at(t0, 64);
        assert_eq!(tracker.level_at(t0), 1.0);
        assert_eq!(tracker.level_at(t0 + Duration::from_millis(900)), 1.0);
        assert!(tracker.is_animating_at(t0 + Duration::from_secs(10)));

        let mid = tracker.level_at(t0 + Duration::from_secs(15));
        assert!(mid > 0.45 && mid < 0.55, "mid={mid}");

        assert_eq!(tracker.level_at(t0 + Duration::from_secs(30)), 0.0);
        assert!(!tracker.is_animating_at(t0 + Duration::from_secs(31)));
    }
}
