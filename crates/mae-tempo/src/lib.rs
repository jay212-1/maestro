//! Tempo detection: where the beats of a recording are, the tempo sections
//! they make, the meter and which beat is bar 1. Pure: samples in, times out.
//!
//! 1. Onset strength: spectral flux of a short-time Fourier transform.
//! 2. Tempo: autocorrelation of the onset strength over sliding windows,
//!    preferring 70-180 BPM.
//! 3. Beats: dynamic programming (Ellis 2007), onset strength against even
//!    spacing at the local tempo; then each beat is moved onto the attack
//!    nearby, to the millisecond.
//! 4. Grid: the beats as sections of steady tempo (and glides); Free: the
//!    beats as they are.

use rustfft::num_complex::Complex;
use rustfft::FftPlanner;
use std::sync::atomic::{AtomicBool, Ordering};

const WIN: usize = 2048;
const HOP: usize = 512;
/// Tempo window and its step, in seconds.
const TEMPO_WIN: f64 = 8.0;
const TEMPO_STEP: f64 = 1.0;
const MIN_BPM: f64 = 40.0;
const MAX_BPM: f64 = 240.0;
/// How strongly beats keep to the tempo.
const TIGHT: f64 = 100.0;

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
    /// [`Mode::Grid`]: steady sections fitted to the beats.
    pub sections: Vec<Section>,
    /// Beats in a bar (3 or 4).
    pub meter: u32,
    /// Index of the first beat of a bar.
    pub bar_one: usize,
    /// 0..1: how clearly the beats stand out.
    pub confidence: f32,
}

/// What the beats are taken as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Recorded to a click: steady sections.
    Grid,
    /// Played freely: every beat where it is.
    Free,
    /// The audio is a click: its clicks are the beats.
    Click,
}

/// The onset strength, one value per hop, and the bass energy.
struct Onsets {
    flux: Vec<f64>,
    bass: Vec<f64>,
    /// Frames per second.
    fps: f64,
    /// Seconds of frame 0.
    offset: f64,
}

fn onsets(
    x: &[f32],
    rate: u32,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Onsets, Cancelled> {
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(WIN);
    let window: Vec<f32> = (0..WIN)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WIN as f32).cos())
        .collect();
    let bins = WIN / 2;
    let hz = rate as f32 / WIN as f32;
    let top = ((8000.0 / hz) as usize).min(bins);
    let bass_top = ((150.0 / hz) as usize).clamp(1, bins);
    let frames = x.len() / HOP + 1;
    let mut prev = vec![0f32; top];
    let mut cur = vec![0f32; top];
    let mut buf = vec![Complex::new(0f32, 0f32); WIN];
    let mut flux = Vec::with_capacity(frames);
    let mut bass = Vec::with_capacity(frames);
    for f in 0..frames {
        if f % 512 == 0 {
            if cancel.load(Ordering::Relaxed) {
                return Err(Cancelled);
            }
            progress(0.6 * f as f32 / frames.max(1) as f32);
        }
        // Frame f is centred on sample f * HOP.
        let start = (f * HOP) as isize - (WIN / 2) as isize;
        for (i, b) in buf.iter_mut().enumerate() {
            let s = usize::try_from(start + i as isize)
                .ok()
                .and_then(|j| x.get(j))
                .copied()
                .unwrap_or(0.0);
            *b = Complex::new(s * window[i], 0.0);
        }
        fft.process(&mut buf);
        let mut sum = 0f64;
        let mut low = 0f64;
        for k in 1..top {
            let m = buf[k].norm();
            cur[k] = (1.0 + 100.0 * m).ln();
            let d = cur[k] - prev[k];
            if d > 0.0 {
                sum += f64::from(d);
            }
            if k < bass_top {
                low += f64::from(m * m);
            }
        }
        std::mem::swap(&mut prev, &mut cur);
        flux.push(sum);
        bass.push(low);
    }
    // Take away the slow part, keep what rises.
    let fps = f64::from(rate) / HOP as f64;
    let half = (0.25 * fps) as usize;
    let mean = moving_mean(&flux, half);
    let mut flux: Vec<f64> = flux
        .iter()
        .zip(&mean)
        .map(|(f, m)| (f - m).max(0.0))
        .collect();
    let peak = flux.iter().cloned().fold(0.0, f64::max);
    if peak > 0.0 {
        flux.iter_mut().for_each(|f| *f /= peak);
    }
    Ok(Onsets {
        flux,
        bass,
        fps,
        offset: 0.0,
    })
}

fn moving_mean(x: &[f64], half: usize) -> Vec<f64> {
    let mut pre = Vec::with_capacity(x.len() + 1);
    pre.push(0.0);
    for v in x {
        pre.push(pre.last().copied().unwrap_or(0.0) + v);
    }
    (0..x.len())
        .map(|i| {
            let a = i.saturating_sub(half);
            let b = (i + half + 1).min(x.len());
            (pre[b] - pre[a]) / (b - a).max(1) as f64
        })
        .collect()
}

/// Weight of a beat period: a broad preference around 120 BPM.
fn prior(bpm: f64) -> f64 {
    let o = (bpm / 120.0).log2();
    (-0.5 * (o / 0.9).powi(2)).exp()
}

/// The beat period (in frames) at each frame.
fn periods(o: &Onsets, cancel: &AtomicBool) -> Result<Vec<f64>, Cancelled> {
    let n = o.flux.len();
    let win = (TEMPO_WIN * o.fps) as usize;
    let step = ((TEMPO_STEP * o.fps) as usize).max(1);
    let lo = (60.0 * o.fps / MAX_BPM).floor().max(1.0) as usize;
    let hi = (60.0 * o.fps / MIN_BPM).ceil() as usize;
    // One period per window centre.
    let mut centres = Vec::new();
    let mut best = Vec::new();
    let mut start = 0usize;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Cancelled);
        }
        let end = (start + win).min(n);
        let seg = &o.flux[start..end];
        if seg.len() > hi + 2 {
            let ac: Vec<f64> = (0..=hi.min(seg.len() - 1))
                .map(|lag| seg.iter().zip(&seg[lag..]).map(|(a, b)| a * b).sum::<f64>())
                .collect();
            // A period is good when its multiples are too.
            let score = |lag: usize| {
                let mut s = 0.0;
                for (k, w) in [(1usize, 1.0), (2, 0.5), (3, 0.33), (4, 0.25)] {
                    if let Some(v) = ac.get(lag * k) {
                        s += w * v;
                    }
                }
                s * prior(60.0 * o.fps / lag as f64)
            };
            let mut top = (lo, f64::MIN);
            for lag in lo..=hi.min(ac.len() - 1) {
                let s = score(lag);
                if s > top.1 {
                    top = (lag, s);
                }
            }
            // Between lags: the peak of a parabola through its neighbours.
            let l = top.0;
            let p = match (ac.get(l - 1), ac.get(l), ac.get(l + 1)) {
                (Some(a), Some(b), Some(c)) if l > 0 => {
                    let d = a - 2.0 * b + c;
                    if d.abs() > 1e-12 {
                        l as f64 + 0.5 * (a - c) / d
                    } else {
                        l as f64
                    }
                }
                _ => l as f64,
            };
            centres.push((start + end) as f64 / 2.0);
            best.push(p.clamp(lo as f64, hi as f64));
        }
        if end >= n {
            break;
        }
        start += step;
    }
    if best.is_empty() {
        return Ok(vec![60.0 * o.fps / 120.0; n]);
    }
    // Windows that disagree with their neighbours by an octave are made to agree.
    let med = median(&best);
    for p in &mut best {
        for k in [2.0, 0.5, 3.0, 1.0 / 3.0] {
            if (*p * k / med - 1.0).abs() < 0.08 && (*p / med - 1.0).abs() > 0.15 {
                *p *= k;
            }
        }
    }
    let best = median_filter(&best, 2);
    Ok((0..n)
        .map(|i| {
            let t = i as f64;
            let j = centres.partition_point(|c| *c <= t);
            match (j.checked_sub(1), centres.get(j)) {
                (Some(a), Some(&cb)) => {
                    let ca = centres[a];
                    let w = (t - ca) / (cb - ca).max(1e-9);
                    best[a] + (best[j] - best[a]) * w
                }
                (Some(a), None) => best[a],
                (None, _) => best[0],
            }
        })
        .collect())
}

/// A beat on nothing, with a clear onset between its neighbours, goes there
/// (the tracker keeps the old tempo a little after a change).
fn onto_onsets(frames: &mut [usize], flux: &[f64]) {
    if frames.len() < 3 {
        return;
    }
    let strength: Vec<f64> = frames.iter().map(|f| window_max(flux, *f, 1)).collect();
    let typical = median(&strength);
    for i in 1..frames.len() - 1 {
        if window_max(flux, frames[i], 1) >= 0.3 * typical {
            continue;
        }
        let (a, b) = (frames[i - 1], frames[i + 1]);
        let lo = a + (b - a) / 4;
        let hi = b - (b - a) / 4;
        let best = (lo..=hi).max_by(|x, y| flux[*x].total_cmp(&flux[*y]));
        if let Some(j) = best.filter(|j| flux[*j] >= 0.6 * typical) {
            frames[i] = j;
        }
    }
}

/// The period at each frame from the beats around it (median of five
/// intervals); before the first and after the last beat, `old`.
fn from_beats(frames: &[usize], old: &[f64]) -> Vec<f64> {
    if frames.len() < 6 {
        return old.to_vec();
    }
    let iv: Vec<f64> = frames.windows(2).map(|w| (w[1] - w[0]) as f64).collect();
    let smooth = median_filter(&iv, 2);
    let mut out = old.to_vec();
    for (k, w) in frames.windows(2).enumerate() {
        for p in out.iter_mut().take(w[1]).skip(w[0]) {
            *p = smooth[k];
        }
    }
    out
}

fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    s.get(s.len() / 2).copied().unwrap_or(0.0)
}

fn median_filter(v: &[f64], half: usize) -> Vec<f64> {
    (0..v.len())
        .map(|i| median(&v[i.saturating_sub(half)..(i + half + 1).min(v.len())]))
        .collect()
}

/// Beat frames by dynamic programming.
// `q` is a frame number used for more than indexing (the distance to `t`).
#[allow(clippy::needless_range_loop)]
fn track(flux: &[f64], period: &[f64], cancel: &AtomicBool) -> Result<Vec<usize>, Cancelled> {
    let n = flux.len();
    if n == 0 {
        return Ok(Vec::new());
    }
    let mut score = vec![0f64; n];
    let mut back = vec![usize::MAX; n];
    for t in 0..n {
        if t % 4096 == 0 && cancel.load(Ordering::Relaxed) {
            return Err(Cancelled);
        }
        let p = period[t].max(1.0);
        let a = (t as f64 - 2.0 * p).floor().max(0.0) as usize;
        let b = (t as f64 - 0.5 * p).ceil();
        let mut best = (usize::MAX, 0.0);
        if b >= 0.0 {
            for q in a..=(b as usize).min(t.saturating_sub(1)) {
                if q >= t {
                    break;
                }
                let r = ((t - q) as f64 / p).ln();
                let s = score[q] - TIGHT * r * r;
                if best.0 == usize::MAX || s > best.1 {
                    best = (q, s);
                }
            }
        }
        let (q, s) = best;
        if q != usize::MAX && s > 0.0 {
            score[t] = flux[t] + s;
            back[t] = q;
        } else {
            score[t] = flux[t];
        }
    }
    // The end: the best score among the last period's frames.
    let p = period[n - 1].max(1.0) as usize;
    let mut t = (n.saturating_sub(p)..n)
        .max_by(|a, b| score[*a].total_cmp(&score[*b]))
        .unwrap_or(n - 1);
    let mut beats = vec![t];
    while back[t] != usize::MAX {
        t = back[t];
        beats.push(t);
    }
    beats.reverse();
    // Leading and trailing beats in silence are not beats.
    let strong = flux.iter().cloned().fold(0.0, f64::max) * 0.02;
    let first = beats
        .iter()
        .position(|b| window_max(flux, *b, 2) > strong)
        .unwrap_or(0);
    let last = beats
        .iter()
        .rposition(|b| window_max(flux, *b, 2) > strong)
        .unwrap_or(beats.len().saturating_sub(1));
    Ok(beats
        .get(first..=last)
        .map(<[usize]>::to_vec)
        .unwrap_or_default())
}

fn window_max(x: &[f64], i: usize, half: usize) -> f64 {
    x[i.saturating_sub(half)..(i + half + 1).min(x.len())]
        .iter()
        .cloned()
        .fold(0.0, f64::max)
}

/// The attack near `t`: where the energy rises fastest, within `reach` seconds.
fn attack(x: &[f32], rate: u32, t: f64, reach: f64) -> Option<f64> {
    let r = f64::from(rate);
    let hop = (r / 1000.0).max(1.0) as usize; // 1 ms
    let win = hop * 2;
    let a = ((t - reach) * r).max(0.0) as usize;
    let b = (((t + reach) * r) as usize).min(x.len());
    if b <= a + 4 * win {
        return None;
    }
    // Energy of the first difference (the attack is in the highs).
    let e: Vec<f64> = (a..b - win)
        .step_by(hop)
        .map(|s| {
            let mut sum = 0.0;
            for i in s.max(1)..s + win {
                let d = f64::from(x[i] - x[i - 1]);
                sum += d * d;
            }
            (sum + 1e-12).ln()
        })
        .collect();
    let mut best = (0usize, 0.0f64);
    for i in 2..e.len() {
        let rise = e[i] - e[i - 2];
        if rise > best.1 {
            best = (i, rise);
        }
    }
    // A clear rise (more than 6 dB in 2 ms).
    (best.1 > 1.4).then(|| (a + best.0 * hop) as f64 / r)
}

/// Beats nearer to their attacks.
fn refine(x: &[f32], rate: u32, beats: &mut [f64]) {
    for b in beats.iter_mut() {
        if let Some(t) = attack(x, rate, *b, 0.035) {
            *b = t;
        }
    }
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

/// Beats per minute between two beats.
fn bpm(a: f64, b: f64) -> f64 {
    60.0 / (b - a).max(1e-6)
}

/// Least squares line through (i, beats[i]) for i in a..b: (start, period, worst error).
fn line(beats: &[f64], a: usize, b: usize) -> (f64, f64, f64) {
    let n = (b - a) as f64;
    let (mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0);
    for (i, y) in beats[a..b].iter().enumerate() {
        let x = i as f64;
        sx += x;
        sy += y;
        sxx += x * x;
        sxy += x * y;
    }
    let d = n * sxx - sx * sx;
    let p = if d.abs() < 1e-12 {
        0.5
    } else {
        (n * sxy - sx * sy) / d
    };
    let c = (sy - p * sx) / n;
    let worst = beats[a..b]
        .iter()
        .enumerate()
        .map(|(i, y)| (y - (c + p * i as f64)).abs())
        .fold(0.0, f64::max);
    (c, p, worst)
}

/// Sections of steady tempo, at least `min` beats long; shorter stretches
/// between two sections of different tempo become a glide.
pub fn grid(beats: &[f64], min: usize) -> Vec<Section> {
    const TOL: f64 = 0.012;
    let n = beats.len();
    if n < 2 {
        return Vec::new();
    }
    // Greedy: each section as long as one line fits it.
    let mut cuts = vec![0usize];
    let mut a = 0;
    while a + 1 < n {
        let mut b = (a + 2).min(n);
        while b < n && line(beats, a, b + 1).2 < TOL {
            b += 1;
        }
        cuts.push(b);
        // The next section starts at the last beat of this one.
        a = if b >= n { n } else { b - 1 };
    }
    let mut parts: Vec<(usize, usize)> = cuts
        .windows(2)
        .map(|w| (if w[0] == 0 { 0 } else { w[0] - 1 }, w[1]))
        .collect();
    // Neighbours of the same tempo are one section.
    let tempo = |(a, b): (usize, usize)| 60.0 / line(beats, a, b).1.max(1e-6);
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for p in parts.drain(..) {
        match merged.last_mut() {
            Some(m)
                if (tempo(*m) - tempo(p)).abs() < 0.5 && line(beats, m.0, p.1).2 < TOL * 2.0 =>
            {
                m.1 = p.1;
            }
            _ => merged.push(p),
        }
    }
    let mut out: Vec<Section> = Vec::new();
    for (i, &(a, b)) in merged.iter().enumerate() {
        let long = b - a >= min;
        let bpm = match b - a {
            0 | 1 => bpm(beats[a], beats[(a + 1).min(n - 1)]),
            _ => tempo((a, b)),
        };
        let start = beats[a];
        match out.last_mut() {
            // A short stretch after a section: part of a glide from it.
            Some(prev) if !long && i + 1 < merged.len() => prev.ramp = true,
            _ => out.push(Section {
                start_beat: a,
                start,
                bpm,
                ramp: false,
            }),
        }
    }
    // A glide needs a section after it.
    if let Some(last) = out.last_mut() {
        last.ramp = false;
    }
    out
}

/// Beats in a bar and which beat is bar 1, from the bass on each beat.
fn meter(o: &Onsets, beats: &[f64]) -> (u32, usize) {
    if beats.len() < 8 {
        return (4, 0);
    }
    let at = |t: f64| (((t - o.offset) * o.fps).round().max(0.0) as usize).min(o.flux.len() - 1);
    let accent: Vec<f64> = beats
        .iter()
        .map(|t| {
            let i = at(*t);
            let bass = window_max(&o.bass, i, 2);
            bass.ln_1p() + 2.0 * window_max(&o.flux, i, 1)
        })
        .collect();
    // Per meter: the best phase and how much it stands out.
    let mut best = [(4u32, 0usize, f64::MIN), (3u32, 0usize, f64::MIN)];
    for (slot, m) in [4u32, 3].into_iter().enumerate() {
        for phase in 0..m as usize {
            let (mut on, mut off, mut n_on, mut n_off) = (0.0, 0.0, 0, 0);
            for (i, a) in accent.iter().enumerate() {
                if i % m as usize == phase {
                    on += a;
                    n_on += 1;
                } else {
                    off += a;
                    n_off += 1;
                }
            }
            let c = on / n_on.max(1) as f64 - off / n_off.max(1) as f64;
            if c > best[slot].2 {
                best[slot] = (m, phase, c);
            }
        }
    }
    // 4/4 unless 3/4 is clearly better.
    let [four, three] = best;
    let spread = accent.iter().cloned().fold(0.0, f64::max)
        - accent.iter().cloned().fold(f64::MAX, f64::min);
    match three.2 > four.2 + 0.1 * spread.max(1e-9) {
        true => (3, three.1),
        false => (4, four.1),
    }
}

/// Find the beats of `x` (one channel) at `rate`.
pub fn analyze(
    x: &[f32],
    rate: u32,
    mode: Mode,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Analysis, Cancelled> {
    let o = onsets(x, rate, cancel, progress)?;
    let mut beats = match mode {
        Mode::Click => clicks(x, rate),
        _ => {
            let period = periods(&o, cancel)?;
            progress(0.7);
            let mut frames = track(&o.flux, &period, cancel)?;
            onto_onsets(&mut frames, &o.flux);
            // Again, with the tempo the beats themselves show: it follows a
            // change within a beat or two instead of a window's length.
            let period = from_beats(&frames, &period);
            let mut frames = track(&o.flux, &period, cancel)?;
            onto_onsets(&mut frames, &o.flux);
            progress(0.85);
            let mut b: Vec<f64> = frames
                .iter()
                .map(|f| o.offset + *f as f64 / o.fps)
                .collect();
            refine(x, rate, &mut b);
            b
        }
    };
    beats.dedup_by(|a, b| (*a - *b).abs() < 0.05);
    let (meter, bar_one) = meter(&o, &beats);
    let sections = match mode {
        Mode::Free => Vec::new(),
        _ => grid(&beats, 2 * meter as usize),
    };
    // How much stronger the onsets are on the beats than overall.
    let on_beats: f64 = beats
        .iter()
        .map(|t| {
            let i = (((t - o.offset) * o.fps).round().max(0.0) as usize)
                .min(o.flux.len().saturating_sub(1));
            o.flux.get(i).map_or(0.0, |_| window_max(&o.flux, i, 2))
        })
        .sum::<f64>()
        / beats.len().max(1) as f64;
    let overall = o.flux.iter().sum::<f64>() / o.flux.len().max(1) as f64;
    let confidence = match mode {
        Mode::Click => 1.0,
        _ => ((on_beats / (overall * 4.0).max(1e-9)).min(1.0)) as f32,
    };
    progress(1.0);
    Ok(Analysis {
        beats,
        sections,
        meter,
        bar_one,
        confidence,
    })
}
