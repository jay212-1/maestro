//! Which instant a sample of the output belongs to. The clock of the output
//! moves in steps of its buffer, so a reading is late by up to one buffer;
//! the least late one of the last seconds counts (as in Show Master).

use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(2);

pub struct ClockMap {
    base: Instant,
    rate: f64,
    last: Option<u64>,
    /// Seconds from `base` to sample 0, and when that was found.
    best: Option<(f64, Instant)>,
}

impl ClockMap {
    pub fn new(rate: u32, now: Instant) -> ClockMap {
        ClockMap {
            base: now,
            rate: f64::from(rate.max(1)),
            last: None,
            best: None,
        }
    }

    pub fn observe(&mut self, clock: u64, now: Instant) {
        if self.last == Some(clock) || now < self.base {
            return;
        }
        self.last = Some(clock);
        let offset = now.duration_since(self.base).as_secs_f64() - clock as f64 / self.rate;
        match self.best {
            Some((best, at)) if offset >= best && now.duration_since(at) < WINDOW => {}
            _ => self.best = Some((offset, now)),
        }
    }

    fn offset(&self) -> f64 {
        self.best.map_or(0.0, |b| b.0)
    }

    pub fn sample_at(&self, t: Instant) -> i64 {
        let secs = match t.checked_duration_since(self.base) {
            Some(d) => d.as_secs_f64(),
            None => -self.base.duration_since(t).as_secs_f64(),
        };
        ((secs - self.offset()) * self.rate).round() as i64
    }

    pub fn instant_of(&self, sample: i64) -> Instant {
        let secs = self.offset() + sample as f64 / self.rate;
        let d = Duration::from_secs_f64(secs.abs());
        if secs >= 0.0 {
            self.base + d
        } else {
            self.base.checked_sub(d).unwrap_or(self.base)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_late_reading_counts() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut m = ClockMap::new(48_000, t0);
        m.observe(4800, t0 + ms(104));
        m.observe(9600, t0 + ms(200));
        m.observe(14_400, t0 + ms(303));
        assert!(m.sample_at(t0 + ms(1000)).abs_diff(48_000) <= 1);
        assert!(m.sample_at(m.instant_of(123_456)).abs_diff(123_456) <= 1);
        let before = t0.checked_sub(ms(500)).unwrap_or(t0);
        assert!(m.sample_at(before).abs_diff(-24_000) <= 1);
    }
}
