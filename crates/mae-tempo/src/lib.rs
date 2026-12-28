//! Tempo detection: where the beats of a recording are, the tempo sections
//! they make, the meter and which beat is bar 1. Pure: samples in, times out.
//!
//! 1. Onset strength (`onset.rs`): what rises in the bass, the middle and the
//!    treble, each measured against its surroundings, so a quiet verse counts
//!    as much as a loud chorus.
//! 2. Beats (`track.rs`): tempo and beat are searched together, over the whole
//!    song. Each beat may be a little longer or shorter than the one before,
//!    so the beats go along with a band that breathes, slows down or pushes.
//!    Beats a person tapped lead the way where the music is unclear.
//! 3. Each beat is moved onto the attack nearby; beats without one lie evenly
//!    between their neighbours.
//! 4. Grid (`grid.rs`): sections of steady tempo and glides. Whether they fit
//!    the beats says if the song was played to a click or freely.

mod grid;
mod onset;
mod track;

pub use grid::grid;

use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};

const MIN_BPM: f64 = 40.0;
const MAX_BPM: f64 = 240.0;
/// Never louder than this (-80 dB): silence, there is no beat in it.
const SILENT: f32 = 1e-4;
/// Audio at lower rates says nothing about beats.
const MIN_RATE: u32 = 4_000;

/// The analysis was stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

/// A stretch of steady tempo (or a glide to the next section).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Section {
    /// Index of its first beat in [`Analysis::beats`].
    pub start_beat: usize,
    /// Seconds of its first beat.
    pub start: f64,
    /// Beats per minute.
    pub bpm: f64,
    /// It glides to the tempo of the next section.
    pub ramp: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Analysis {
    /// Seconds of every beat.
    pub beats: Vec<f64>,
    /// Steady sections fitted to the beats.
    pub sections: Vec<Section>,
    /// The tempo floats: the sections do not fit, each beat counts.
    pub floating: bool,
    /// Beats in a bar (3 or 4).
    pub meter: u32,
    /// Index of the first beat of a bar.
    pub bar_one: usize,
    /// 0..1: how clearly the beats stand out.
    pub confidence: f32,
}

/// What the audio is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Music.
    Music,
    /// A click track: its clicks are the beats.
    Click,
}

pub(crate) fn stopped(cancel: &AtomicBool) -> Result<(), Cancelled> {
    match cancel.load(Ordering::Relaxed) {
        true => Err(Cancelled),
        false => Ok(()),
    }
}

pub(crate) fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    s.get(s.len() / 2).copied().unwrap_or(0.0)
}

/// The clicks of a click track.
fn clicks(x: &[f32], rate: u32) -> Vec<f64> {
    let r = f64::from(rate);
    let hop = (r / 1000.0).max(1.0) as usize;
    let peak = x.iter().fold(0f32, |m, s| m.max(s.abs()));
    if peak <= 0.0 {
        return Vec::new();
    }
    let gate = peak * 0.25;
    let mut out = Vec::new();
    let mut last = f64::MIN;
    let mut i = 0;
    while i < x.len() {
        if x[i].abs() >= gate {
            let t = i as f64 / r;
            if t - last > 0.15 {
                // Back to where it starts to rise.
                let mut j = i;
                while j > 0 && x[j - 1].abs() >= peak * 0.02 && i - j < hop * 3 {
                    j -= 1;
                }
                out.push(j as f64 / r);
                last = t;
            }
            i += hop * 10;
            continue;
        }
        i += 1;
    }
    out
}

/// Nothing found: no beats, 4/4.
fn nothing() -> Analysis {
    Analysis {
        meter: 4,
        ..Analysis::default()
    }
}

/// Find the beats of `x` (one channel) at `rate`. `taps`: beats a person
/// tapped along, in seconds; may be empty. Silence has no beats.
pub fn analyze(
    x: &[f32],
    rate: u32,
    mode: Mode,
    taps: &[f64],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Analysis, Cancelled> {
    // A damaged file may hold samples that are no numbers.
    let x: Cow<[f32]> = match x.iter().all(|s| s.is_finite()) {
        true => Cow::Borrowed(x),
        false => x
            .iter()
            .map(|s| if s.is_finite() { *s } else { 0.0 })
            .collect(),
    };
    let x: &[f32] = &x;
    if rate < MIN_RATE || x.iter().all(|s| s.abs() < SILENT) {
        stopped(cancel)?;
        progress(1.0);
        return Ok(nothing());
    }
    let mut taps: Vec<f64> = taps
        .iter()
        .copied()
        .filter(|t| t.is_finite() && *t >= 0.0)
        .collect();
    taps.sort_by(f64::total_cmp);
    taps.dedup_by(|a, b| (*a - *b).abs() < 0.15);
    let o = onset::onsets(x, rate, cancel, progress)?;
    let mut beats = match mode {
        Mode::Click => clicks(x, rate),
        Mode::Music => {
            let frames = track::track(&o, &taps, cancel, progress)?;
            let b: Vec<f64> = frames.iter().map(|f| o.time(*f)).collect();
            track::refine(x, rate, &b)
        }
    };
    beats.iter_mut().for_each(|b| *b = b.max(0.0));
    beats.sort_by(f64::total_cmp);
    beats.dedup_by(|a, b| (*a - *b).abs() < 0.05);
    stopped(cancel)?;
    let (meter, bar_one) = grid::meter(&o, &beats);
    let sections = grid::grid(&beats, 2 * meter as usize);
    let floating = mode == Mode::Music && grid::floats(&beats, &sections);
    let confidence = match mode {
        Mode::Click => 1.0,
        Mode::Music => o.clarity(&beats),
    };
    progress(1.0);
    Ok(Analysis {
        beats,
        sections,
        floating,
        meter,
        bar_one,
        confidence,
    })
}
