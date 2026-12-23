//! Measures how many frames arrive and how many are lost (story V-02).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The rate is an average over this time.
const WINDOW: Duration = Duration::from_secs(1);
/// A shorter time gives no reliable rate.
const SHORTEST: Duration = Duration::from_millis(500);

/// Frames per second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameRate {
    /// Every frame that reached this PC, even if it was lost later.
    pub received: f64,
    /// Frames that went on to the calculations.
    pub used: f64,
}

#[derive(Default)]
pub(crate) struct Meter {
    recent: VecDeque<Arrival>,
    last_number: Option<u64>,
    lost: usize,
    dropped: usize,
}

struct Arrival {
    time: Instant,
    /// This frame, and lost ones just before it.
    received: usize,
    is_used: bool,
}

impl Meter {
    /// `number` counts every frame received, so gaps show what was lost.
    pub fn add(&mut self, time: Instant, number: u64, is_used: bool) {
        let expected = self.last_number.map_or(number, |last| last + 1);
        let missing = number.saturating_sub(expected) as usize;
        self.last_number = Some(number);
        self.lost += missing;
        self.dropped += usize::from(!is_used);
        self.recent.push_back(Arrival {
            time,
            received: 1 + missing,
            is_used,
        });
        while self.recent.front().is_some_and(|a| time - a.time > WINDOW) {
            self.recent.pop_front();
        }
    }

    /// Frames start again from any number, and the pause must not count.
    pub fn restart(&mut self) {
        self.recent.clear();
        self.last_number = None;
    }

    /// Frames lost before they could be read.
    pub fn lost(&self) -> usize {
        self.lost
    }

    /// Frames that came too fast for the calculations.
    pub fn dropped(&self) -> usize {
        self.dropped
    }

    /// `None` until enough frames have arrived.
    pub fn rate(&self) -> Option<FrameRate> {
        let time = self.recent.back()?.time - self.recent.front()?.time;
        // The first frame only marks the start of the time.
        let counted = || self.recent.iter().skip(1);
        let per_second = |count: usize| count as f64 / time.as_secs_f64();
        (time >= SHORTEST).then(|| FrameRate {
            received: per_second(counted().map(|a| a.received).sum()),
            used: per_second(counted().filter(|a| a.is_used).count()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: Duration = Duration::from_millis(10);

    #[test]
    fn it_tells_received_used_and_lost_frames_apart() {
        let (mut meter, start) = (Meter::default(), Instant::now());
        // Of every 10 frames, number 3 is lost and number 7 is dropped.
        for number in (500..1000).filter(|n| n % 10 != 3) {
            let time = start + STEP * (number - 500);
            meter.add(time, u64::from(number), number % 10 != 7);
        }
        assert_eq!((meter.lost(), meter.dropped()), (50, 50));
        let rate = meter.rate().unwrap();
        assert!((rate.received - 100.0).abs() < 0.01, "{rate:?}");
        assert!((rate.used - 80.0).abs() < 1.5, "{rate:?}");
    }

    #[test]
    fn a_pause_is_neither_lost_frames_nor_a_low_rate() {
        let (mut meter, start) = (Meter::default(), Instant::now());
        for (offset, first) in [(0, 0), (60, 7000), (120, 3)] {
            meter.restart();
            assert_eq!(meter.rate(), None);
            let start = start + Duration::from_secs(offset);
            for i in 0..100 {
                meter.add(start + STEP * i, first + u64::from(i), true);
            }
            let rate = meter.rate().unwrap();
            assert!((rate.received - 100.0).abs() < 0.01, "{rate:?}");
        }
        assert_eq!((meter.lost(), meter.dropped()), (0, 0));
    }
}
