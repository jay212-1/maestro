//! Onset strength: how much begins at each moment.

use crate::{stopped, Cancelled};
use rustfft::num_complex::Complex;
use rustfft::FftPlanner;
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;

const WIN: usize = 2048;
const HOP: usize = 256;
/// A frame is compared with the one this many before.
const LAG: usize = 3;
/// Bands per octave and where they lie.
const PER_OCTAVE: f64 = 4.0;
const LOW_HZ: f64 = 40.0;
const HIGH_HZ: f64 = 11_000.0;
/// Up to here is bass, from there on treble.
const BASS_HZ: f64 = 180.0;
const TREBLE_HZ: f64 = 2_500.0;
/// Bass, middle, treble. Hi-hats say least about where the beat is.
const WEIGHT: [f64; 3] = [1.0, 1.0, 0.6];
/// Loudness is measured against this much around it, in seconds.
const AROUND: f64 = 4.0;

pub(crate) struct Onsets {
    /// 0..1, one value per frame.
    pub strength: Vec<f64>,
    /// The bass part of it.
    pub bass: Vec<f64>,
    /// The bands of each frame, one after the other (compressed energy).
    bands: Vec<f32>,
    per_frame: usize,
    /// Frames per second.
    pub fps: f64,
}

/// Mean over `half` values to each side.
pub(crate) fn moving_mean(x: &[f64], half: usize) -> Vec<f64> {
    let mut pre = Vec::with_capacity(x.len() + 1);
    let mut sum = 0.0;
    pre.push(0.0);
    for v in x {
        sum += v;
        pre.push(sum);
    }
    (0..x.len())
        .map(|i| {
            let a = i.saturating_sub(half);
            let b = (i + half + 1).min(x.len());
            (pre[b] - pre[a]) / (b - a).max(1) as f64
        })
        .collect()
}

/// Largest over `half` values to each side.
fn moving_max(x: &[f64], half: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(x.len());
    let mut q: VecDeque<usize> = VecDeque::new();
    let mut next = 0;
    for i in 0..x.len() {
        while next < (i + half + 1).min(x.len()) {
            while q.back().is_some_and(|b| x[*b] <= x[next]) {
                q.pop_back();
            }
            q.push_back(next);
            next += 1;
        }
        while q.front().is_some_and(|f| f + half < i) {
            q.pop_front();
        }
        out.push(q.front().map_or(0.0, |f| x[*f]));
    }
    out
}

/// Against its surroundings: 1 is as loud as it gets around there. What is
/// far quieter than the rest of the song stays quiet.
fn level(x: &[f64], fps: f64) -> Vec<f64> {
    let half = (AROUND * fps) as usize;
    let around = moving_mean(&moving_max(x, half / 2), half / 2);
    let top = around.iter().cloned().fold(0.0, f64::max);
    let floor = (top * 0.08).max(1e-9);
    x.iter()
        .zip(&around)
        .map(|(v, a)| (v / a.max(floor)).min(1.0))
        .collect()
}

pub(crate) fn onsets(
    x: &[f32],
    rate: u32,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Onsets, Cancelled> {
    let fft = FftPlanner::<f32>::new().plan_fft_forward(WIN);
    let window: Vec<f32> = (0..WIN)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WIN as f32).cos())
        .collect();
    let hz = f64::from(rate) / WIN as f64;
    // Bands: bins from..to, and which part of the sound they are.
    let mut bands: Vec<(usize, usize, usize)> = Vec::new();
    let mut f = LOW_HZ;
    while f < HIGH_HZ {
        let g = f * 2f64.powf(1.0 / PER_OCTAVE);
        let a = bands.last().map_or((f / hz) as usize, |b| b.1).max(1);
        let b = ((g / hz).round() as usize).min(WIN / 2);
        if b > a {
            let part = usize::from(f >= BASS_HZ) + usize::from(f >= TREBLE_HZ);
            bands.push((a, b, part));
        }
        f = g;
    }
    let n = bands.len();
    let frames = x.len() / HOP + 1;
    let mut all = vec![0f32; frames * n];
    let mut parts = [
        Vec::with_capacity(frames),
        Vec::with_capacity(frames),
        Vec::with_capacity(frames),
    ];
    let mut buf = vec![Complex::new(0f32, 0f32); WIN];
    let mut scratch = vec![Complex::new(0f32, 0f32); fft.get_inplace_scratch_len()];
    for f in 0..frames {
        if f % 512 == 0 {
            stopped(cancel)?;
            progress(0.6 * f as f32 / frames as f32);
        }
        // Frame f is centred on sample f * HOP.
        let start = (f * HOP) as isize - (WIN / 2) as isize;
        for (i, (b, w)) in buf.iter_mut().zip(&window).enumerate() {
            let s = usize::try_from(start + i as isize)
                .ok()
                .and_then(|j| x.get(j))
                .copied()
                .unwrap_or(0.0);
            *b = Complex::new(s * w, 0.0);
        }
        fft.process_with_scratch(&mut buf, &mut scratch);
        for (v, (a, b, _)) in all[f * n..].iter_mut().zip(&bands) {
            let e: f32 = buf[*a..*b].iter().map(|c| c.norm_sqr()).sum();
            *v = (e / (*b - *a) as f32).sqrt();
        }
    }
    let fps = f64::from(rate) / HOP as f64;
    // Against how loud it is around there: a quiet verse counts like a loud
    // chorus, but a soft note beside a loud one stays soft.
    let loud: Vec<f64> = all
        .chunks_exact(n.max(1))
        .map(|f| f.iter().map(|v| f64::from(*v)).sum::<f64>() / n as f64)
        .collect();
    let around = moving_mean(&loud, (AROUND * fps) as usize);
    let floor = (around.iter().cloned().fold(0.0, f64::max) * 0.03).max(1e-6);
    for (f, l) in all.chunks_exact_mut(n.max(1)).zip(&around) {
        let k = (1.0 / l.max(floor)) as f32;
        f.iter_mut().for_each(|v| *v = (1.0 + k * *v).ln());
    }
    for f in 0..frames {
        let mut sum = [0f64; 3];
        // Before the start it was silent: a song may begin with its first beat.
        let old: &[f32] = match f.checked_sub(LAG) {
            Some(g) => &all[g * n..(g + 1) * n],
            None => &[],
        };
        let now = &all[f * n..(f + 1) * n];
        for (k, (_, _, part)) in bands.iter().enumerate() {
            // The loudest of the neighbours: vibrato and slides are no onsets.
            let was = old
                .get(k.saturating_sub(1)..(k + 2).min(n))
                .unwrap_or(&[])
                .iter()
                .cloned()
                .fold(0f32, f32::max);
            sum[*part] += f64::from((now[k] - was).max(0.0));
        }
        for (p, s) in parts.iter_mut().zip(sum) {
            p.push(s);
        }
    }
    let near = (0.15 * fps) as usize;
    let mut strength = vec![0f64; frames];
    let mut bass = Vec::new();
    for (i, (p, w)) in parts.iter().zip(WEIGHT).enumerate() {
        // What stands out of its nearest surroundings.
        let mean = moving_mean(p, near);
        let up: Vec<f64> = p.iter().zip(&mean).map(|(v, m)| (v - m).max(0.0)).collect();
        // A part that hardly plays in the song says little.
        let share = up.iter().sum::<f64>();
        let l = level(&up, fps);
        if share > 1e-6 {
            strength.iter_mut().zip(&l).for_each(|(s, v)| *s += w * v);
        }
        if i == 0 {
            bass = l;
        }
    }
    let strength = level(&strength, fps);
    Ok(Onsets {
        strength,
        bass,
        bands: all,
        per_frame: n,
        fps,
    })
}

impl Onsets {
    /// Seconds of a frame (the middle of its window).
    pub fn time(&self, frame: usize) -> f64 {
        frame as f64 / self.fps
    }

    fn frame(&self, t: f64) -> usize {
        ((t * self.fps).round().max(0.0) as usize).min(self.strength.len().saturating_sub(1))
    }

    /// The strongest of `x` within 25 ms of `t`.
    pub fn near(&self, x: &[f64], t: f64) -> f64 {
        let i = self.frame(t);
        let half = (0.025 * self.fps).ceil() as usize;
        x.get(i.saturating_sub(half)..(i + half + 1).min(x.len()))
            .unwrap_or(&[])
            .iter()
            .cloned()
            .fold(0.0, f64::max)
    }

    /// The mean sound from `a` to `b` seconds, band by band, as a direction
    /// (length 1): what is played, not how loud.
    pub fn sound(&self, a: f64, b: f64) -> Vec<f64> {
        let (a, b) = (self.frame(a), self.frame(b));
        let n = self.per_frame;
        let mut out = vec![0f64; n];
        for f in a..b.max(a + 1) {
            if let Some(v) = self.bands.get(f * n..(f + 1) * n) {
                out.iter_mut().zip(v).for_each(|(o, x)| *o += f64::from(*x));
            }
        }
        let mean = out.iter().sum::<f64>() / n.max(1) as f64;
        out.iter_mut().for_each(|o| *o -= mean);
        let len = out.iter().map(|o| o * o).sum::<f64>().sqrt().max(1e-9);
        out.iter_mut().for_each(|o| *o /= len);
        out
    }

    /// How much stronger every other beat is than those between, 0..1: the
    /// median over stretches of 16 beats.
    pub fn alternates(&self, beats: &[f64]) -> f64 {
        let on: Vec<f64> = beats
            .iter()
            .map(|t| self.near(&self.strength, *t))
            .collect();
        let parts: Vec<f64> = on
            .chunks_exact(16)
            .map(|c| {
                let a: f64 = c.iter().step_by(2).sum();
                let b: f64 = c.iter().skip(1).step_by(2).sum();
                (a - b).abs() / (a + b).max(1e-9)
            })
            .collect();
        crate::median(&parts)
    }

    /// 0..1: how much stronger it is on the beats than elsewhere.
    pub fn clarity(&self, beats: &[f64]) -> f32 {
        if beats.len() < 2 {
            return 0.0;
        }
        let on = beats
            .iter()
            .map(|t| self.near(&self.strength, *t))
            .sum::<f64>()
            / beats.len() as f64;
        // The same between the beats, a little beside the eighths.
        let off = beats
            .windows(2)
            .map(|w| self.near(&self.strength, w[0] + 0.37 * (w[1] - w[0])))
            .sum::<f64>()
            / (beats.len() - 1) as f64;
        ((on - off) / 0.6).clamp(0.0, 1.0) as f32
    }
}
