//! A song, ready to be played: which sound starts at which sample.

use crate::{gain, sound};
use mae_core::show::{count_in_file, Click, Song};
use mae_core::tempo::Timeline;
use std::sync::Arc;

/// The pitch of first beat, beat and what is between.
pub const PITCH: [f32; 3] = [1.5, 1.0, 0.75];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    Click = 0,
    Say = 1,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Sample, from the first click.
    pub at: u64,
    /// In `Score::sounds`.
    pub sound: usize,
    pub bus: Bus,
    pub gain: f32,
}

#[derive(Debug, Default)]
pub struct Score {
    pub hits: Vec<Hit>,
    pub sounds: Vec<Arc<Vec<f32>>>,
    /// The last sound is over.
    pub end: u64,
}

/// The spoken word starts on the beat, not after the file's silence.
fn from_the_first_sound(x: &[f32], rate: u32) -> Vec<f32> {
    let first = x.iter().position(|s| s.abs() > 0.02).unwrap_or(0);
    x.get(first.saturating_sub(rate as usize / 500)..)
        .unwrap_or_default()
        .to_vec()
}

impl Score {
    /// `say` finds the announcement of a cue and the spoken numbers of the
    /// count-in (as files relative to the show).
    pub fn new(
        song: &Song,
        time: &Timeline,
        click: &Click,
        rate: u32,
        mut say: impl FnMut(&str) -> Option<Arc<Vec<f32>>>,
    ) -> Score {
        let at = |t: f64| (t * f64::from(rate)).round().max(0.0) as u64;
        let mut s = Score {
            sounds: PITCH
                .iter()
                .map(|p| Arc::new(sound::click(click.sound, *p, rate)))
                .collect(),
            ..Score::default()
        };
        // Beat number -> its spoken word in `sounds`; a missing file clicks.
        let mut words: Vec<(u32, Option<usize>)> = Vec::new();
        if song.spoken_count {
            for b in time.beats.iter().filter(|b| b.bar <= 0) {
                if words.iter().all(|(n, _)| *n != b.beat) {
                    let word = say(&count_in_file(b.beat)).map(|x| {
                        s.sounds.push(Arc::new(from_the_first_sound(&x, rate)));
                        s.sounds.len() - 1
                    });
                    words.push((b.beat, word));
                }
            }
        }
        let mut hit = |t: f64, sound: usize, db: f32| {
            s.hits.push(Hit {
                at: at(t),
                sound,
                bus: Bus::Click,
                gain: gain(db),
            });
        };
        for b in &time.beats {
            let word = words
                .iter()
                .find(|(n, _)| b.bar <= 0 && *n == b.beat)
                .and_then(|(_, w)| *w);
            match (word, b.beat) {
                (Some(w), _) => hit(b.t, w, click.accent_db),
                (None, 1) => hit(b.t, 0, click.accent_db),
                (None, _) => hit(b.t, 1, click.beat_db),
            }
        }
        for t in &time.subs {
            hit(*t, 2, click.sub_db);
        }
        for c in &time.cues {
            let file = song.cues.get(c.index).map(|c| c.audio.as_str());
            let Some(x) = file.filter(|f| !f.is_empty()).and_then(&mut say) else {
                continue;
            };
            s.hits.push(Hit {
                at: at(c.say),
                sound: s.sounds.len(),
                bus: Bus::Say,
                gain: 1.0,
            });
            s.sounds.push(x);
        }
        s.hits.sort_by_key(|h| h.at);
        s.end = s
            .hits
            .iter()
            .map(|h| h.at + s.sounds.get(h.sound).map_or(0, |x| x.len() as u64))
            .max()
            .unwrap_or(0)
            .max(at(time.end));
        s
    }
}
