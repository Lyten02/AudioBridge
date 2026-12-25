//! Peak level for the UI. Written from the audio threads: lock-free, no allocation.

use std::sync::atomic::{AtomicU32, Ordering};

pub(crate) fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |p, s| s.abs().max(p))
}

/// The highest peak since the last `take`, as `f32` bits: non-negative floats order like their bits.
#[derive(Default)]
pub(crate) struct LevelMeter(AtomicU32);

impl LevelMeter {
    pub(crate) fn add(&self, peak: f32) {
        self.0.fetch_max(peak.to_bits(), Ordering::Relaxed);
    }

    pub(crate) fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Ordering::Relaxed)).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_highest_peak_until_taken() {
        let meter = LevelMeter::default();
        meter.add(peak(&[0.1, -0.6, 0.2]));
        meter.add(peak(&[0.3]));
        assert_eq!(meter.take(), 0.6);
        assert_eq!(meter.take(), 0.0);
        meter.add(1.7);
        assert_eq!(meter.take(), 1.0);
    }
}
