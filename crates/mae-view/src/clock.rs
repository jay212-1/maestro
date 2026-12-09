//! Where the playing song is on this process's clock, and so what the
//! screen shows at a moment. Every status says where the song was when it was
//! sent; the earliest start that this implies is the true one (a status can
//! only arrive late, never early). The window and the NDI process both use it.

use crate::Scene;
use mae_core::ipc::Playing;
use mae_core::show::{Id, Show, Song};
use mae_core::tempo::Timeline;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Statuses (20 a second) the clock looks back on.
const KEEP: usize = 20;

/// Where the playing song is, on this process's clock.
#[derive(Default)]
pub struct ViewClock {
    key: Option<(Id, u64)>,
    starts: VecDeque<Instant>,
    last: Option<Instant>,
}

pub fn shift(t: Instant, secs: f64) -> Instant {
    let d = Duration::from_secs_f64(secs.abs().min(1e6));
    match secs >= 0.0 {
        true => t + d,
        false => t.checked_sub(d).unwrap_or(t),
    }
}

impl ViewClock {
    pub fn observe(&mut self, p: Option<&Playing>, received: Instant) {
        let Some(p) = p else {
            self.key = None;
            self.starts.clear();
            return;
        };
        if self.last == Some(received) {
            return;
        }
        self.last = Some(received);
        if self.key != Some((p.song, p.key)) {
            self.key = Some((p.song, p.key));
            self.starts.clear();
        }
        self.starts.push_back(shift(received, -p.secs));
        if self.starts.len() > KEEP {
            self.starts.pop_front();
        }
    }

    /// Seconds since the first click at `at`.
    pub fn secs(&self, at: Instant) -> Option<f64> {
        let start = *self.starts.iter().min()?;
        Some(match at.checked_duration_since(start) {
            Some(d) => d.as_secs_f64(),
            None => -start.duration_since(at).as_secs_f64(),
        })
    }
}

/// The song on the screen and its beats, worked out once.
#[derive(Default)]
pub struct Shown {
    song: Option<Song>,
    time: Timeline,
}

impl Shown {
    pub fn get(&mut self, song: &Song) -> &Timeline {
        if self.song.as_ref() != Some(song) {
            self.time = Timeline::new(song);
            self.song = Some(song.clone());
        }
        &self.time
    }
}

/// What the screen shows at `at`: the song playing, or the text entry
/// selected, or nothing.
pub fn now(
    show: &Show,
    playing: Option<&Playing>,
    selected: Option<Id>,
    clock: &ViewClock,
    shown: &mut Shown,
    at: Instant,
) -> Scene {
    if let Some(p) = playing {
        let (Some(song), Some(secs)) = (show.song(p.song), clock.secs(at)) else {
            return Scene::default();
        };
        return crate::scene(song, shown.get(song), show.screen, secs);
    }
    match selected.and_then(|id| show.song(id)) {
        Some(s) if s.is_text() => crate::text(&s.text),
        _ => Scene::default(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn playing(key: u64, secs: f64) -> Playing {
        Playing {
            song: 1,
            key,
            title: String::new(),
            secs,
            length: 60.0,
            bar: 1,
            beat: 1,
            beats_in_bar: 4,
            bpm: 120.0,
            cue: String::new(),
            next_cue: String::new(),
            next_in: 0.0,
        }
    }

    #[test]
    fn the_least_late_status_counts() {
        let t0 = Instant::now();
        let mut c = ViewClock::default();
        // Sent every 50 ms, arriving 0–8 ms late.
        for (k, late) in [3, 8, 0, 5, 1, 7].iter().enumerate() {
            let sent = 1.0 + k as f64 * 0.05;
            let at = t0 + Duration::from_secs_f64(sent) + Duration::from_millis(*late);
            c.observe(Some(&playing(1, sent)), at);
        }
        let s = c.secs(t0 + Duration::from_secs(2)).unwrap();
        assert!((s - 2.0).abs() < 1e-6, "{s}");
        // Before the first click.
        assert!((c.secs(t0).unwrap() + 0.0).abs() < 1e-6);
        let mut d = ViewClock::default();
        d.observe(Some(&playing(1, -0.4)), t0);
        assert!((d.secs(t0 + Duration::from_millis(100)).unwrap() + 0.3).abs() < 1e-6);
    }

    #[test]
    fn a_new_start_forgets_the_old_one() {
        let t0 = Instant::now();
        let mut c = ViewClock::default();
        c.observe(Some(&playing(1, 5.0)), t0);
        // Moved 2 s back (timecode located): a new key.
        c.observe(Some(&playing(2, 3.0)), t0 + Duration::from_millis(50));
        let s = c.secs(t0 + Duration::from_millis(50)).unwrap();
        assert!((s - 3.0).abs() < 1e-6, "{s}");
        c.observe(None, t0);
        assert!(c.secs(t0).is_none());
    }
}
