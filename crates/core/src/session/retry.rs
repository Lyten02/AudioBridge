//! When an unreachable PC is dialed again, and when the phone gives up until the next wake.

use std::time::{Duration, Instant};

/// Delays between attempts on an unmetered network (about 9 minutes in total).
const UNMETERED: [Duration; 8] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(300),
];
/// Delays between attempts on a metered (cellular) network.
const METERED: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(2)];
/// No attempt starts on a metered network once this much time has passed since the last wake.
const METERED_WINDOW: Duration = Duration::from_secs(30);

/// Attempts since the last wake, network change or stable session.
pub(super) struct RetrySchedule {
    failures: usize,
    since: Instant,
}

impl RetrySchedule {
    pub(super) fn new(now: Instant) -> Self {
        Self { failures: 0, since: now }
    }

    pub(super) fn reset(&mut self, now: Instant) {
        *self = Self::new(now);
    }

    /// Records a failed attempt. Returns the delay before the next one, or `None` when the
    /// attempts are used up; it stays `None` until [`Self::reset`].
    pub(super) fn failed(&mut self, metered: bool, now: Instant) -> Option<Duration> {
        let attempt = self.failures;
        self.failures = self.failures.saturating_add(1);
        if !metered {
            return UNMETERED.get(attempt).copied();
        }
        let delay = METERED.get(attempt).copied()?;
        (now.duration_since(self.since) + delay < METERED_WINDOW).then_some(delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmetered_backs_off_to_five_minutes_then_rests() {
        let t0 = Instant::now();
        let mut r = RetrySchedule::new(t0);
        let delays: Vec<u64> = std::iter::from_fn(|| r.failed(false, t0)).map(|d| d.as_secs()).collect();
        assert_eq!(delays, [1, 2, 4, 8, 15, 30, 60, 300]);
        assert_eq!(r.failed(false, t0 + Duration::from_secs(3600)), None, "rests until reset");
        r.reset(t0);
        assert_eq!(r.failed(false, t0), Some(Duration::from_secs(1)));
    }

    #[test]
    fn metered_makes_three_attempts() {
        let t0 = Instant::now();
        let mut r = RetrySchedule::new(t0);
        assert_eq!(r.failed(true, t0), Some(Duration::from_secs(1)));
        assert_eq!(r.failed(true, t0), Some(Duration::from_secs(2)));
        assert_eq!(r.failed(true, t0), None);
    }

    #[test]
    fn metered_stops_after_half_a_minute() {
        // every dial runs into the 15 s connect timeout
        let t0 = Instant::now();
        let mut r = RetrySchedule::new(t0);
        assert!(r.failed(true, t0 + Duration::from_secs(15)).is_some());
        assert_eq!(r.failed(true, t0 + Duration::from_secs(31)), None);
    }

    #[test]
    fn switching_to_metered_mid_backoff_rests() {
        let t0 = Instant::now();
        let mut r = RetrySchedule::new(t0);
        for _ in 0..5 {
            assert!(r.failed(false, t0).is_some());
        }
        assert_eq!(r.failed(true, t0), None);
    }
}
