//! From beats to tempo sections, and to bars.

use crate::onset::Onsets;
use crate::{median, Section};

/// How far a beat of a song played to a click usually is from it, in seconds.
const LOOSE: f64 = 0.01;
/// What one more section has to be worth.
const SECTION: f64 = 40.0;
/// The most a single beat can speak against a section.
const WORST: f64 = 0.03;

/// How much speaks for the first beat found being bar 1.
const FIRST: f64 = 0.15;

/// Sums over beats 0..i, for lines through any stretch in no time.
struct Sums {
    y: Vec<f64>,
    yy: Vec<f64>,
    xy: Vec<f64>,
}

impl Sums {
    fn new(v: &[f64]) -> Sums {
        let mut s = Sums {
            y: vec![0.0],
            yy: vec![0.0],
            xy: vec![0.0],
        };
        let (mut y, mut yy, mut xy) = (0.0, 0.0, 0.0);
        for (i, b) in v.iter().enumerate() {
            y += b;
            yy += b * b;
            xy += b * i as f64;
            s.y.push(y);
            s.yy.push(yy);
            s.xy.push(xy);
        }
        s
    }

    /// The line through beats a..b: (time at a, seconds per beat, squared error).
    fn line(&self, a: usize, b: usize) -> (f64, f64, f64) {
        let n = (b - a) as f64;
        let y = self.y[b] - self.y[a];
        let yy = self.yy[b] - self.yy[a];
        let xy = self.xy[b] - self.xy[a] - a as f64 * y;
        let x = n * (n - 1.0) / 2.0;
        let xx = (n - 1.0) * n * (2.0 * n - 1.0) / 6.0;
        let d = n * xx - x * x;
        if d.abs() < 1e-9 {
            return (y / n.max(1.0), 0.5, 0.0);
        }
        let p = (n * xy - x * y) / d;
        let c = (y - p * x) / n;
        let err = yy - c * y - p * xy;
        (c, p, err.max(0.0))
    }
}

/// Beats with single stray ones put back into the row.
fn calm(beats: &[f64]) -> Vec<f64> {
    let n = beats.len();
    (0..n)
        .map(|i| {
            // Where its neighbours on both sides would have it.
            let mut say: Vec<f64> = Vec::new();
            for k in 1..=3 {
                if i >= k && i + k < n {
                    say.push((beats[i - k] + beats[i + k]) / 2.0);
                }
            }
            if say.len() < 2 {
                return beats[i];
            }
            let m = median(&say);
            let agree = say.iter().all(|s| (s - m).abs() < 0.012);
            match agree && (beats[i] - m).abs() > 0.012 {
                true => m,
                false => beats[i],
            }
        })
        .collect()
}

/// Sections of steady tempo, at least `min` beats long; shorter stretches
/// between two of them become one glide, a section of its own.
pub fn grid(beats: &[f64], min: usize) -> Vec<Section> {
    let n = beats.len();
    if n < 2 {
        return Vec::new();
    }
    // Small numbers keep the sums exact.
    let base = beats[0];
    let v: Vec<f64> = calm(beats).iter().map(|b| b - base).collect();
    let sums = Sums::new(&v);
    // The best way to cut 0..b; a section shares its last beat with the next.
    let unit = 1.0 / (LOOSE * LOOSE);
    let mut cost = vec![0f64; n + 1];
    let mut from = vec![0usize; n + 1];
    for b in 2..=n {
        let mut best = (f64::MAX, 0usize);
        for a in 0..b - 1 {
            let before = match a {
                0 => 0.0,
                a => cost[a + 1],
            };
            let c = before + SECTION + sums.line(a, b).2 * unit;
            if c < best.0 {
                best = (c, a);
            }
        }
        cost[b] = best.0;
        from[b] = best.1;
    }
    let mut parts = Vec::new();
    let mut b = n;
    while b >= 2 {
        let a = from[b];
        parts.push((a, b));
        if a == 0 {
            break;
        }
        b = a + 1;
    }
    parts.reverse();
    let mut out: Vec<Section> = Vec::new();
    for (i, &(a, b)) in parts.iter().enumerate() {
        let long = b - a >= min;
        let mut s = Section {
            start_beat: a,
            start: beats[a],
            bpm: 60.0 / sums.line(a, b).1.max(1e-6),
            ramp: false,
        };
        match out.last() {
            // A short stretch between sections: it glides from the one
            // before to the one after, however many pieces it has.
            Some(prev) if !long && i + 1 < parts.len() => {
                if prev.ramp {
                    continue;
                }
                s.bpm = prev.bpm;
                s.ramp = true;
            }
            _ => {}
        }
        out.push(s);
    }
    // A glide needs a section after it.
    if let Some(last) = out.last_mut() {
        last.ramp = false;
    }
    out
}

/// How many of `beats` an even glide from `a` to `b` BPM does not meet: a
/// stretch that speeds up and slows down again is none.
fn off_glide(beats: &[f64], a: f64, b: f64) -> usize {
    let (Some(first), Some(last)) = (beats.first(), beats.last()) else {
        return 0;
    };
    let n = beats.len().saturating_sub(1).max(1) as f64;
    // As long as it really took: only its shape counts.
    let more = b / a - 1.0;
    let part = |x: f64| match more.abs() < 1e-6 {
        true => x,
        false => (more * x).ln_1p() / more.ln_1p(),
    };
    beats
        .iter()
        .enumerate()
        .filter(|(i, t)| {
            let want = first + (last - first) * part(*i as f64 / n);
            // Nobody glides by the ruler.
            (*t - want).abs() > 2.0 * WORST
        })
        .count()
}

/// The sections do not say where the beats are: the tempo floats.
pub(crate) fn floats(beats: &[f64], sections: &[Section]) -> bool {
    let n = beats.len();
    if n < 8 {
        return false;
    }
    // A song made of many tempos was not made to a click.
    if sections.iter().filter(|s| !s.ramp).count() > 2 + n / 64 {
        return true;
    }
    let mut off = 0;
    for (i, s) in sections.iter().enumerate() {
        let next = sections.get(i + 1);
        let end = next.map_or(n - 1, |s| s.start_beat);
        if end <= s.start_beat {
            continue;
        }
        if let Some(next) = next.filter(|_| s.ramp) {
            off += off_glide(&beats[s.start_beat..=end], s.bpm, next.bpm);
            continue;
        }
        // As the click would be: from the first beat to the last.
        let p = 60.0 / s.bpm;
        let mid = |f: &dyn Fn(usize) -> f64| {
            let v: Vec<f64> = (s.start_beat..=end).map(f).collect();
            median(&v)
        };
        let c = mid(&|j| beats[j] - p * (j - s.start_beat) as f64);
        off += (s.start_beat..end)
            .filter(|j| (beats[*j] - c - p * (*j - s.start_beat) as f64).abs() > WORST)
            .count();
    }
    off * 10 > n
}

/// Beats in a bar and which beat is bar 1: where the bass comes in, what is
/// loudest, and where the harmony changes.
pub(crate) fn meter(o: &Onsets, beats: &[f64]) -> (u32, usize) {
    let n = beats.len();
    if n < 8 {
        return (4, 0);
    }
    let sounds: Vec<Vec<f64>> = (0..n)
        .map(|i| {
            let len = match i + 1 < n {
                true => beats[i + 1] - beats[i],
                false => beats[i] - beats[i - 1],
            };
            o.sound(beats[i] + 0.1 * len, beats[i] + 0.9 * len)
        })
        .collect();
    let change = |i: usize| match i {
        0 => 0.0,
        i => {
            1.0 - sounds[i]
                .iter()
                .zip(&sounds[i - 1])
                .map(|(a, b)| a * b)
                .sum::<f64>()
        }
    };
    let row = |f: &dyn Fn(usize) -> f64| {
        let v: Vec<f64> = (0..n).map(f).collect();
        let mean = v.iter().sum::<f64>() / n as f64;
        let dev = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n as f64).sqrt();
        v.into_iter()
            // Where all are alike, small differences mean nothing.
            .map(|x| ((x - mean) / dev.max(0.05)).clamp(-3.0, 3.0))
            .collect::<Vec<f64>>()
    };
    let bass = row(&|i| o.near(&o.bass, beats[i]));
    let loud = row(&|i| o.near(&o.strength, beats[i]));
    let harmony = row(&change);
    let accent: Vec<f64> = (0..n)
        .map(|i| bass[i] + 0.4 * loud[i] + 0.8 * harmony[i])
        .collect();
    // Per meter: the best phase and how much it stands out.
    let best = |m: usize| {
        (0..m)
            .map(|phase| {
                let on: Vec<f64> = accent.iter().skip(phase).step_by(m).copied().collect();
                (phase, on.iter().sum::<f64>() / on.len().max(1) as f64)
            })
            // The first beat found, unless another is clearly better.
            .max_by(|a, b| {
                let worth = |(phase, v): &(usize, f64)| match phase {
                    0 => v + FIRST,
                    _ => *v,
                };
                worth(a).total_cmp(&worth(b))
            })
            .unwrap_or((0, 0.0))
    };
    let (four, three) = (best(4), best(3));
    // 4/4 unless 3/4 is clearly better.
    match three.1 > 1.25 * four.1 + 0.15 {
        true => (3, three.0),
        false => (4, four.0),
    }
}
