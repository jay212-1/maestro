//! What the conductor screen shows at one moment of a song.

use crate::color;
use egui::Color32;
use mae_core::show::{Screen, Song};
use mae_core::tempo::{normalized, Timeline};

/// How long the flash at a cue lasts.
pub const PUNCH: f64 = 0.25;

#[derive(Clone, Debug, PartialEq)]
pub struct Next {
    pub text: String,
    pub color: Color32,
    /// Beats until it, counting its own.
    pub beats: usize,
    pub bars: i32,
    /// Its lead has begun: count beats.
    pub close: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Streamer {
    /// 0 when the lead begins, 1 at the cue.
    pub progress: f32,
    /// The beats on the way, 0..=1.
    pub ticks: Vec<f32>,
    pub color: Color32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub screen: Screen,
    pub title: String,
    pub bpm: f64,
    /// e.g. "6/8"
    pub meter: String,
    pub time_left: f64,
    /// Count-in bars are 0, -1, ...; 0 before the first click.
    pub bar: i32,
    pub beat: u32,
    pub beats_in_bar: u32,
    /// The song is not running.
    pub ready: bool,
    pub cue: Option<(String, Color32)>,
    pub next: Option<Next>,
    pub streamer: Option<Streamer>,
    /// A cue was just reached: its colour, fading 1 → 0.
    pub punch: Option<(Color32, f32)>,
    /// Beats left in the count-in.
    pub count_in: Option<usize>,
    /// (start 0..=1, colour) per cue, and where the song is (0..=1).
    pub song_bar: Vec<(f32, Color32)>,
    pub at: f32,
}

/// `secs`: since the first click (negative before); `None`: not playing.
pub fn scene(song: &Song, time: &Timeline, screen: Screen, secs: Option<f64>) -> Scene {
    let ready = secs.is_none();
    let secs = secs.unwrap_or(f64::NEG_INFINITY);
    let length = time.end.max(0.001);
    let i = time.beats.partition_point(|b| b.t <= secs);
    let now = i.checked_sub(1).and_then(|i| time.beats.get(i));
    let shown = now.or(time.beats.first());
    let tempo = normalized(song);
    let bar = now.map_or(0, |b| b.bar);
    let meter = tempo
        .iter()
        .rev()
        .find(|t| i64::from(t.bar) <= i64::from(bar.max(1)))
        .or(tempo.first())
        .map_or(String::new(), |t| format!("{}/{}", t.beats, t.unit));
    let first = time.beats.iter().position(|b| b.bar >= 1);
    let count_in = match (now, first) {
        (Some(b), Some(f)) if b.bar <= 0 => Some(f.saturating_sub(i - 1)),
        _ => None,
    };
    let (last, next) = time.cues_at(secs);
    let text = |index: usize| {
        song.cues
            .get(index)
            .map(|c| (c.text.clone(), color(&c.color)))
    };
    let next_cue = next.filter(|_| !ready).and_then(|n| {
        let (text, color) = text(n.index)?;
        let at = time.beats.partition_point(|b| b.t < n.t - 1e-9);
        let cue_bar = time.beats.get(at).map_or(bar, |b| b.bar);
        Some(Next {
            text,
            color,
            beats: at.saturating_sub(i) + 1,
            bars: cue_bar - bar,
            close: secs >= n.say,
        })
    });
    let streamer = next
        .filter(|n| !ready && secs >= n.say && n.t > n.say)
        .map(|n| {
            let len = n.t - n.say;
            Streamer {
                progress: ((secs - n.say) / len) as f32,
                ticks: time
                    .beats
                    .iter()
                    .filter(|b| b.t >= n.say - 1e-9 && b.t <= n.t + 1e-9)
                    .map(|b| ((b.t - n.say) / len) as f32)
                    .collect(),
                color: text(n.index).map_or(crate::TEXT, |t| t.1),
            }
        });
    let punch = last.filter(|c| secs - c.t < PUNCH).and_then(|c| {
        let (_, color) = text(c.index)?;
        Some((color, (1.0 - (secs - c.t) / PUNCH) as f32))
    });
    Scene {
        screen,
        title: if song.title.is_empty() {
            "Untitled song".into()
        } else {
            song.title.clone()
        },
        bpm: shown.map_or(0.0, |b| b.bpm),
        meter,
        time_left: if ready {
            length
        } else {
            (length - secs).clamp(0.0, length)
        },
        bar,
        beat: now.map_or(0, |b| b.beat),
        beats_in_bar: shown.map_or(4, |b| b.beats_in_bar),
        ready,
        cue: last.and_then(|c| text(c.index)).filter(|_| !ready),
        next: next_cue,
        streamer,
        punch: punch.filter(|_| !ready),
        count_in,
        song_bar: time
            .cues
            .iter()
            .filter_map(|c| Some(((c.t / length) as f32, text(c.index)?.1)))
            .collect(),
        at: if ready {
            0.0
        } else {
            (secs / length).clamp(0.0, 1.0) as f32
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use mae_core::show::Cue;

    /// 120 BPM 4/4, a bar of count-in, cue at bar 3 with 4 beats lead.
    fn song() -> Song {
        Song {
            title: "Test".into(),
            bars: 8,
            count_in: 1,
            cues: vec![Cue {
                bar: 3,
                beat: 1,
                text: "Chorus".into(),
                color: "blue".into(),
                lead_beats: 4,
                ..Cue::default()
            }],
            ..Song::default()
        }
    }

    fn at(secs: f64) -> Scene {
        let s = song();
        scene(&s, &Timeline::new(&s), Screen::default(), Some(secs))
    }

    #[test]
    fn count_in_counts_down() {
        assert_eq!(at(0.0).count_in, Some(4));
        assert_eq!(at(1.6).count_in, Some(1));
        let s = at(2.0);
        assert_eq!((s.count_in, s.bar, s.beat), (None, 1, 1));
        assert!(at(-0.2).count_in.is_none());
    }

    #[test]
    fn the_next_cue_comes_closer() {
        // Bar 1 beat 1 at 2.0 s; the cue (bar 3) at 6.0 s, its lead from 4.0 s.
        let n = at(2.0).next.unwrap();
        assert_eq!((n.beats, n.bars, n.close), (8, 2, false));
        assert!(at(2.0).streamer.is_none());
        let s = at(5.0);
        let n = s.next.unwrap();
        assert_eq!((n.beats, n.close), (2, true));
        // The lead's first beat counts 4.
        assert_eq!(at(4.0).next.unwrap().beats, 4);
        let st = s.streamer.unwrap();
        assert!((st.progress - 0.5).abs() < 1e-6);
        assert_eq!(st.ticks, [0.0, 0.25, 0.5, 0.75, 1.0]);
        let s = at(6.1);
        assert_eq!(s.cue.unwrap().0, "Chorus");
        assert!(s.next.is_none() && s.streamer.is_none());
        assert!(s.punch.unwrap().1 > 0.5);
        assert!(at(6.3).punch.is_none());
    }

    #[test]
    fn ready_shows_the_song_but_nothing_running() {
        let s = song();
        let r = scene(&s, &Timeline::new(&s), Screen::default(), None);
        assert!(r.ready && r.cue.is_none() && r.next.is_none() && r.count_in.is_none());
        assert_eq!((r.meter.as_str(), r.bpm), ("4/4", 120.0));
        assert_eq!(r.song_bar.len(), 1);
        assert!((r.time_left - 18.0).abs() < 1e-9);
    }
}
