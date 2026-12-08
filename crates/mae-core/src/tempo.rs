//! From a song to points in time. Every time is worked out from the start of
//! its tempo entry, never added up beat by beat, so nothing drifts.

use crate::show::{Song, Tempo, BPM, MAX_BARS};

/// A song without a length ends here.
const OPEN_END: f64 = 1800.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    /// Seconds from the first click (the count-in's, if there is one).
    pub t: f64,
    /// Count-in bars are 0, -1, ...
    pub bar: i32,
    /// From 1.
    pub beat: u32,
    pub beats_in_bar: u32,
    /// Tempo at this beat (quarter notes).
    pub bpm: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CueAt {
    pub t: f64,
    /// When its announcement starts.
    pub say: f64,
    /// In `Song::cues`.
    pub index: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timeline {
    pub beats: Vec<Beat>,
    /// The clicks between the beats.
    pub subs: Vec<f64>,
    /// In order of time. Cues at places the song does not have are left out.
    pub cues: Vec<CueAt>,
    pub end: f64,
}

/// The tempo entries as they are played: valid values, in order, from bar 1.
pub fn normalized(song: &Song) -> Vec<Tempo> {
    let mut v: Vec<Tempo> = song
        .tempo
        .iter()
        .map(|t| Tempo {
            bar: t.bar.clamp(1, MAX_BARS),
            bpm: if t.bpm.is_finite() {
                t.bpm.clamp(*BPM.start(), *BPM.end())
            } else {
                120.0
            },
            beats: t.beats.clamp(1, 32),
            unit: if [1, 2, 4, 8, 16].contains(&t.unit) {
                t.unit
            } else {
                4
            },
            ramp: t.ramp,
        })
        .collect();
    v.sort_by_key(|t| t.bar);
    // Two for one bar: the lower one in the list counts.
    v.reverse();
    v.dedup_by_key(|t| t.bar);
    v.reverse();
    match v.first_mut() {
        Some(t) => t.bar = 1,
        None => v.push(Tempo::default()),
    }
    v
}

/// Seconds for the first `q` of `all` quarter notes, gliding from `a` to `b` bpm.
fn seconds(q: f64, all: f64, a: f64, b: f64) -> f64 {
    let k = (b - a) / all;
    if k.abs() < 1e-9 {
        60.0 * q / a
    } else {
        60.0 / k * (k * q / a).ln_1p()
    }
}

impl Timeline {
    pub fn new(song: &Song) -> Timeline {
        let tempo = normalized(song);
        let sub = song.subdivision.clamp(1, 8);
        let bars = match song.bars {
            0 => MAX_BARS,
            n => n.min(MAX_BARS),
        };
        let mut out = Timeline::default();
        let Some(first) = tempo.first().copied() else {
            return out;
        };
        let count_in = song.count_in.min(16);
        let mut start = 0.0;
        // (entry, first bar number, bars, tempo at the end)
        let mut parts = vec![(first, 1 - count_in as i32, count_in, first.bpm)];
        for (i, t) in tempo.iter().enumerate() {
            let next = tempo.get(i + 1);
            let until = next.map_or(bars + 1, |n| n.bar);
            let to = next.filter(|_| t.ramp).map_or(t.bpm, |n| n.bpm);
            let len = until.min(bars + 1).saturating_sub(t.bar);
            // A glide the song ends in the middle of is cut, not squeezed.
            let whole = until.saturating_sub(t.bar);
            let to = t.bpm + (to - t.bpm) * f64::from(len) / f64::from(whole.max(1));
            parts.push((*t, t.bar as i32, len, to));
        }
        'all: for (t, bar0, len, to) in parts {
            let step = 4.0 / f64::from(t.unit);
            let in_bar = step * f64::from(t.beats);
            let all = in_bar * f64::from(len.max(1));
            let at = |q: f64| start + seconds(q, all, t.bpm, to);
            for b in 0..len {
                for n in 0..t.beats {
                    let q = in_bar * f64::from(b) + step * f64::from(n);
                    if song.bars == 0 && at(q) >= OPEN_END {
                        out.end = at(q);
                        break 'all;
                    }
                    out.beats.push(Beat {
                        t: at(q),
                        bar: bar0 + b as i32,
                        beat: n + 1,
                        beats_in_bar: t.beats,
                        bpm: t.bpm + (to - t.bpm) * q / all,
                    });
                    for s in 1..sub {
                        out.subs.push(at(q + step * f64::from(s) / f64::from(sub)));
                    }
                }
            }
            if len > 0 {
                start = at(all);
            }
            out.end = start;
        }
        for (index, c) in song.cues.iter().enumerate() {
            let key = (i32::try_from(c.bar).unwrap_or(i32::MAX), c.beat);
            let Ok(i) = out.beats.binary_search_by_key(&key, |b| (b.bar, b.beat)) else {
                continue;
            };
            let say = i.saturating_sub(c.lead_beats as usize);
            if let (Some(b), Some(s)) = (out.beats.get(i), out.beats.get(say)) {
                out.cues.push(CueAt {
                    t: b.t,
                    say: s.t,
                    index,
                });
            }
        }
        out.cues.sort_by(|a, b| a.t.total_cmp(&b.t));
        out
    }

    /// The beat sounding at `t`.
    pub fn beat_at(&self, t: f64) -> Option<&Beat> {
        let i = self.beats.partition_point(|b| b.t <= t);
        self.beats.get(i.checked_sub(1)?)
    }

    /// The last cue reached, and the next one.
    pub fn cues_at(&self, t: f64) -> (Option<&CueAt>, Option<&CueAt>) {
        let i = self.cues.partition_point(|c| c.t <= t);
        (
            i.checked_sub(1).and_then(|i| self.cues.get(i)),
            self.cues.get(i),
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::show::Cue;

    fn song(bars: u32, tempo: &[(u32, f64, u32, u32, bool)]) -> Song {
        Song {
            bars,
            count_in: 0,
            tempo: tempo
                .iter()
                .map(|&(bar, bpm, beats, unit, ramp)| Tempo {
                    bar,
                    bpm,
                    beats,
                    unit,
                    ramp,
                })
                .collect(),
            ..Song::default()
        }
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} is not {b}");
    }

    #[test]
    fn steady_tempo_does_not_drift() {
        // 93 bpm for an hour and a bit: every beat within a nanosecond.
        let t = Timeline::new(&song(1500, &[(1, 93.0, 4, 4, false)]));
        assert_eq!(t.beats.len(), 6000);
        for (i, b) in t.beats.iter().enumerate() {
            near(b.t, i as f64 * 60.0 / 93.0);
        }
        near(t.end, 6000.0 * 60.0 / 93.0);
    }

    #[test]
    fn meter_and_tempo_changes() {
        // Two bars of 4/4 at 120, two of 6/8 at 120 (an eighth is 0.25 s), one of 3/4 at 60.
        let t = Timeline::new(&song(
            5,
            &[
                (1, 120.0, 4, 4, false),
                (3, 120.0, 6, 8, false),
                (5, 60.0, 3, 4, false),
            ],
        ));
        assert_eq!(t.beats.len(), 8 + 12 + 3);
        let b = t.beats.iter().find(|b| b.bar == 3 && b.beat == 2).unwrap();
        near(b.t, 4.25);
        assert_eq!(b.beats_in_bar, 6);
        near(t.beats.last().unwrap().t, 4.0 + 3.0 + 2.0);
        near(t.end, 10.0);
    }

    #[test]
    fn a_glide_arrives_at_its_tempo() {
        let t = Timeline::new(&song(8, &[(1, 60.0, 4, 4, true), (5, 120.0, 4, 4, false)]));
        // 16 quarters from 60 to 120: 16 * 60 / 60 * ln 2 seconds.
        let b = t.beats.iter().find(|b| b.bar == 5).unwrap();
        near(b.t, 16.0 * 2f64.ln());
        near(b.bpm, 120.0);
        for w in t.beats[..17].windows(3) {
            assert!(w[2].t - w[1].t < w[1].t - w[0].t, "every beat is shorter");
        }
        // Cut off in the middle: the first beats stay where they were.
        let cut = Timeline::new(&song(2, &[(1, 60.0, 4, 4, true), (5, 120.0, 4, 4, false)]));
        for (a, b) in t.beats.iter().zip(&cut.beats) {
            near(a.t, b.t);
        }
        // And slowing down.
        let s = Timeline::new(&song(5, &[(1, 120.0, 4, 4, true), (5, 60.0, 4, 4, false)]));
        near(s.beats[16].t, 16.0 * 2f64.ln());
    }

    #[test]
    fn count_in_subdivisions_and_cues() {
        let mut s = song(2, &[(1, 120.0, 4, 4, false)]);
        s.count_in = 1;
        s.subdivision = 2;
        s.cues = vec![
            Cue {
                bar: 2,
                beat: 1,
                lead_beats: 4,
                ..Cue::default()
            },
            Cue {
                bar: 1,
                beat: 1,
                lead_beats: 99,
                ..Cue::default()
            },
            Cue {
                bar: 2,
                beat: 5,
                ..Cue::default()
            },
        ];
        let t = Timeline::new(&s);
        assert_eq!((t.beats[0].bar, t.beats[4].bar), (0, 1));
        assert_eq!(t.subs.len(), 12);
        near(t.subs[0], 0.25);
        assert_eq!(t.cues.len(), 2, "there is no beat 5");
        assert_eq!((t.cues[0].index, t.cues[0].t, t.cues[0].say), (1, 2.0, 0.0));
        assert_eq!((t.cues[1].index, t.cues[1].t, t.cues[1].say), (0, 4.0, 2.0));
        assert_eq!(t.beat_at(-0.1), None);
        assert_eq!(t.beat_at(2.6).map(|b| (b.bar, b.beat)), Some((1, 2)));
        assert_eq!(t.cues_at(3.0).0.map(|c| c.index), Some(1));
        assert_eq!(t.cues_at(3.0).1.map(|c| c.index), Some(0));
    }

    #[test]
    fn nonsense_still_plays() {
        for tempo in [
            vec![],
            vec![(0, f64::NAN, 0, 3, true)],
            vec![(9, -5.0, 999, 0, true), (9, 1e9, 1, 16, true)],
        ] {
            let t = Timeline::new(&song(4, &tempo));
            assert!(!t.beats.is_empty());
            assert!(t.end.is_finite() && t.end > 0.0);
            assert!(t.beats.windows(2).all(|w| w[0].t < w[1].t));
        }
        // Entries after the end, and an open end.
        assert_eq!(
            Timeline::new(&song(2, &[(1, 120.0, 4, 4, true), (90, 60.0, 4, 4, true)]))
                .beats
                .len(),
            8
        );
        let open = Timeline::new(&song(0, &[(1, 120.0, 4, 4, false)]));
        assert!(open.end >= OPEN_END && open.end < OPEN_END + 1.0);
    }
}
