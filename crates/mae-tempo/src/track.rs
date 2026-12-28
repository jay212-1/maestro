//! The beats: tempo and position searched together.
//!
//! The best row of beats is looked for by dynamic programming over (frame of
//! a beat, length of the beat before it). A beat earns the onset strength it
//! lies on, pays a little for being there at all, and pays for being longer
//! or shorter than the one before: little for what a band does by itself, a
//! limited price for a real change of tempo.

use crate::onset::{moving_mean, Onsets};
use crate::{median, stopped, Cancelled, MAX_BPM, MIN_BPM};
use std::sync::atomic::AtomicBool;

/// What a beat pays for being there: beats on nothing are worth nothing.
const BEAT: f32 = 0.22;
/// How strongly a beat keeps the length of the one before.
const TIGHT: f64 = 70.0;
/// The most a change of tempo costs.
const JUMP: f64 = 3.0;
/// How much the tempo most people would tap is preferred.
const PRIOR: f64 = 0.55;
/// What repeats at the length of a beat speaks for it.
const REPEAT: f64 = 0.7;
/// What a tempo other than the song's usual one costs at once, per half
/// second, and how far off (in octaves) it is another one.
const USUAL: f64 = 0.25;
const OTHER: f64 = 0.2;
/// The tempo most people would tap (BPM), as long as nothing is known.
const COMMON: f64 = 112.0;
/// Beats faster than this (BPM) are looked at: are they eighths?
const SPLIT: f64 = 100.0;
/// They are if every other one is so much weaker.
const ALTERNATE: f64 = 0.32;
/// Tempo window and its step, in seconds.
const WINDOW: f64 = 8.0;
const STEP: f64 = 1.0;
/// How far from a tap its beat may be, in seconds, and what taps weigh.
const TAP: f64 = 0.055;
const TAPS: f32 = 4.0;
/// Everybody taps a little early or late, and so does a sound that comes
/// late: at most this much, in seconds.
const LATE: f64 = 0.15;

/// The shortest and the longest beat, in frames.
fn lengths(fps: f64) -> (usize, usize) {
    let lo = (60.0 * fps / MAX_BPM).floor().max(2.0) as usize;
    let hi = (60.0 * fps / MIN_BPM).ceil() as usize;
    (lo, hi.max(lo + 1))
}

/// How much each beat length repeats in the music: `[step][length - lo]`, 0..1.
fn repeats(
    o: &Onsets,
    lo: usize,
    hi: usize,
    cancel: &AtomicBool,
) -> Result<Vec<Vec<f32>>, Cancelled> {
    let n = o.strength.len();
    let win = (WINDOW * o.fps) as usize;
    let step = ((STEP * o.fps) as usize).max(1);
    // Wide enough for a player who is not a machine.
    let smooth = moving_mean(&o.strength, 2);
    let mean = moving_mean(&smooth, (o.fps * 0.5) as usize);
    let x: Vec<f32> = smooth
        .iter()
        .zip(&mean)
        .map(|(a, b)| (a - b) as f32)
        .collect();
    let mut out = Vec::new();
    let mut centre = 0;
    while centre < n + step {
        stopped(cancel)?;
        let a = centre.saturating_sub(win / 2);
        let seg = &x[a.min(n)..(centre + win / 2).min(n)];
        let lags: Vec<f32> = (0..=hi * 2 + 1)
            .map(|lag| match seg.get(lag..) {
                Some(late) if late.len() > win / 8 => {
                    let s: f32 = seg.iter().zip(late).map(|(p, q)| p * q).sum();
                    // Longer lags see less of the window.
                    s / late.len() as f32
                }
                _ => 0.0,
            })
            .collect();
        let zero = lags[0].max(1e-9);
        // A little to each side: beats are not all the same length.
        let at = |lag: usize| {
            let r = 1 + lag / 60;
            lags[lag.saturating_sub(r)..(lag + r + 1).min(lags.len())]
                .iter()
                .cloned()
                .fold(0f32, f32::max)
                / zero
        };
        let mut row: Vec<f32> = (lo..=hi).map(|p| at(p) + 0.6 * at(2 * p)).collect();
        let top = row.iter().cloned().fold(0f32, f32::max);
        if top > 0.05 {
            row.iter_mut().for_each(|v| *v /= top);
        } else {
            row.iter_mut().for_each(|v| *v = 0.0);
        }
        out.push(row);
        centre += step;
    }
    Ok(out)
}

/// The time between taps, usually; none with fewer than two, or if they are
/// too far apart (or too close) to be beats.
fn tapped(taps: &[f64]) -> Option<f64> {
    let gaps: Vec<f64> = taps.windows(2).map(|w| w[1] - w[0]).collect();
    let beat = median(&gaps);
    (60.0 / MAX_BPM..=60.0 / MIN_BPM)
        .contains(&beat)
        .then_some(beat)
}

/// The taps, moved together to where the music has its attacks.
fn settled(o: &Onsets, taps: &[f64], beat: f64) -> Vec<f64> {
    let most = LATE.min(beat / 5.0);
    let steps = (most / 0.01).floor() as i32;
    let mut best = (f64::MIN, 0.0);
    for i in -steps..=steps {
        let by = f64::from(i) * 0.01;
        let on: f64 = taps.iter().map(|t| o.near(&o.strength, t + by)).sum();
        // Not further than the music asks for.
        let worth = on / taps.len().max(1) as f64 - 0.15 * by.abs() / LATE;
        if worth > best.0 {
            best = (worth, by);
        }
    }
    taps.iter().map(|t| t + best.1).collect()
}

/// What the taps say about each frame; none: nothing.
fn led(taps: &[f64], n: usize, fps: f64) -> Vec<f32> {
    let mut out = vec![0f32; n];
    let Some(beat) = tapped(taps) else {
        return out;
    };
    // Somebody who stopped tapping for a while leaves the music to itself.
    let mut from = 0;
    for i in 0..taps.len() {
        if i + 1 < taps.len() && taps[i + 1] - taps[i] < 2.5 * beat {
            continue;
        }
        let part = &taps[from..=i];
        from = i + 1;
        if part.len() < 2 {
            continue;
        }
        let a = ((part[0] - beat / 2.0) * fps).max(0.0) as usize;
        let b = (((part[part.len() - 1] + beat / 2.0) * fps) as usize).min(n);
        let mut k = 0;
        for (f, v) in out.iter_mut().enumerate().take(b).skip(a) {
            let t = f as f64 / fps;
            while k + 1 < part.len() && (part[k + 1] - t).abs() < (part[k] - t).abs() {
                k += 1;
            }
            // A tap left out: the music says what is there.
            if (t - part[k]).abs() > 0.6 * beat {
                continue;
            }
            let d = (t - part[k]) / TAP;
            *v = TAPS * (2.0 * (-0.5 * d * d).exp() as f32 - 1.0);
        }
    }
    out
}

/// The tempo most of the music has, from beats found; each counts as much as
/// it lies on something.
fn usual(o: &Onsets, beats: &[usize]) -> f64 {
    let mut v: Vec<(f64, f64)> = beats
        .windows(2)
        .map(|w| ((w[1] - w[0]) as f64, o.strength[w[0]] + 0.05))
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Where most lie within a tenth of each other.
    let mut best = (0.0, 0.0);
    let (mut a, mut sum, mut mid) = (0, 0.0, 0.0);
    for i in 0..v.len() {
        // In seconds, not in beats: slow parts have fewer.
        sum += v[i].1 * v[i].0;
        mid += v[i].1 * v[i].0 * v[i].0;
        while v[a].0 < v[i].0 / 1.1 {
            sum -= v[a].1 * v[a].0;
            mid -= v[a].1 * v[a].0 * v[a].0;
            a += 1;
        }
        if sum > best.0 {
            best = (sum, mid / sum);
        }
    }
    best.1
}

/// The frames of the beats.
pub(crate) fn track(
    o: &Onsets,
    taps: &[f64],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<usize>, Cancelled> {
    let (lo, hi) = lengths(o.fps);
    if o.strength.len() < 2 * lo {
        return Ok(Vec::new());
    }
    let beat = tapped(taps);
    // Taps that cannot be beats say nothing.
    let taps = beat.map_or(Vec::new(), |b| settled(o, taps, b));
    let repeat = repeats(o, lo, hi, cancel)?;
    let lead = led(&taps, o.strength.len(), o.fps);
    let first = search(o, &repeat, &lead, None, cancel, &mut |p| {
        progress(0.6 + 0.18 * p)
    })?;
    if first.len() < 8 {
        return Ok(first);
    }
    // Again, knowing how fast the song is: a break or an intro does not
    // go off at a tempo of its own.
    let mut len = usual(o, &first);
    let times: Vec<f64> = first.iter().map(|f| o.time(*f)).collect();
    if let Some(b) = beat.map(|b| b * o.fps) {
        // Tapped twice as fast or slow as found: so is the whole song.
        if (b / len).log2().abs() > 0.4 {
            len = b;
        }
    } else if 60.0 * o.fps / len > SPLIT && o.alternates(&times) > ALTERNATE {
        // Every other one is much weaker: those are the eighths.
        len *= 2.0;
    }
    search(o, &repeat, &lead, Some(len), cancel, &mut |p| {
        progress(0.78 + 0.18 * p)
    })
}

/// The best row of beats. `repeat`, `lead`: from [`repeats`] and [`led`];
/// `usual`: about how many frames apart they are.
fn search(
    o: &Onsets,
    repeat: &[Vec<f32>],
    lead: &[f32],
    usual: Option<f64>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<usize>, Cancelled> {
    let n = o.strength.len();
    let (lo, hi) = lengths(o.fps);
    let count = hi - lo + 1;
    let step = ((STEP * o.fps) as usize).max(1);
    // What a beat length earns by itself: per second, not per beat.
    let prior: Vec<f32> = (lo..=hi)
        .map(|p| {
            // Around the song's own tempo once that is known: a slow song
            // must not be pulled back to twice its tempo.
            let oct = (p as f64 / usual.unwrap_or(60.0 * o.fps / COMMON)).log2();
            let known = usual.map_or(0.0, |_| {
                let off = oct / OTHER;
                USUAL * (1.0 - (-0.5 * off * off).exp())
            });
            (-(PRIOR * oct * oct + known) * p as f64 / o.fps * 2.0) as f32
        })
        .collect();
    // The price of going from one length to another, by distance, as far as
    // it is below that of a jump.
    let price = |a: usize, b: usize| {
        let r = ((a + lo) as f64 / (b + lo) as f64).ln();
        (TIGHT * r * r) as f32
    };
    let reach: Vec<(usize, Vec<f32>)> = (0..count)
        .map(|b| {
            let near = |a: &usize| f64::from(price(*a, b)) < JUMP;
            let from = (0..count).find(near).unwrap_or(b);
            let all = (from..count).take_while(near).map(|a| price(a, b));
            (from, all.collect())
        })
        .collect();
    // `gone[t][p]`: the best way to a beat at t, if the next beat has length
    // p; only the last `hi` frames are still needed.
    const NONE: u8 = u8::MAX;
    // More lengths than fit a byte are taken two by two.
    let unit = count.div_ceil(usize::from(NONE)).max(1);
    let ring = hi + 1;
    let mut gone = vec![0f32; ring * count];
    let mut back = vec![NONE; n * count];
    let mut now = vec![f32::MIN; count];
    let mut best = (f32::MIN, 0usize, 0usize);
    for t in 0..n {
        if t % 1024 == 0 {
            stopped(cancel)?;
            progress(t as f32 / n as f32);
        }
        // Within a frame: the attack may lie between two.
        let on = o.strength[t]
            .max(0.8 * o.strength[t.saturating_sub(1)])
            .max(0.8 * o.strength[(t + 1).min(n - 1)]) as f32;
        let here = on - BEAT + lead[t];
        let rep = &repeat[(t / step).min(repeat.len() - 1)];
        let mut top = (f32::MIN, 0usize);
        for (p, now) in now.iter_mut().enumerate() {
            let own = here + prior[p] + (REPEAT as f32) * (rep[p] - 0.5) * 0.5;
            let len = p + lo;
            // From the beat before, or as the first one.
            let came = match t.checked_sub(len) {
                Some(s) => gone[(s % ring) * count + p],
                None => 0.0,
            };
            *now = own + came.max(0.0);
            if *now > top.0 {
                top = (*now, p);
            }
        }
        if top.0 > best.0 {
            best = (top.0, t, top.1);
        }
        // For the beats to come.
        let row = &mut gone[(t % ring) * count..(t % ring + 1) * count];
        let backs = &mut back[t * count..(t + 1) * count];
        for ((g, b), (from, prices)) in row.iter_mut().zip(backs).zip(&reach) {
            let mut m = (top.0 - JUMP as f32, top.1);
            for (k, (v, c)) in now[*from..].iter().zip(prices).enumerate() {
                let s = v - c;
                if s > m.0 {
                    m = (s, from + k);
                }
            }
            *g = m.0;
            *b = match m.0 > 0.0 {
                true => (m.1 / unit) as u8,
                false => NONE,
            };
        }
    }
    let (_, mut t, mut p) = best;
    let mut beats = vec![t];
    while let Some(s) = t.checked_sub(p + lo) {
        let b = back[s * count + p];
        if b == NONE {
            break;
        }
        t = s;
        p = usize::from(b) * unit;
        beats.push(t);
    }
    beats.reverse();
    // Beats on nothing at the start and the end are not beats, unless tapped.
    let real = |b: &usize| {
        let a = b.saturating_sub(4);
        lead[*b] > 0.0 || o.strength[a..(b + 5).min(n)].iter().any(|s| *s > 0.12)
    };
    match (beats.iter().position(real), beats.iter().rposition(real)) {
        (Some(first), Some(last)) => Ok(beats[first..=last].to_vec()),
        _ => Ok(Vec::new()),
    }
}

/// The attack near `t`: where the energy rises fastest, at most `reach`
/// seconds away; near ones before far ones.
fn attack(x: &[f32], rate: u32, t: f64, reach: f64) -> Option<f64> {
    let r = f64::from(rate);
    let hop = (r / 1000.0).max(1.0) as usize; // 1 ms
    let win = hop * 2;
    let a = ((t - reach) * r).max(0.0) as usize;
    let b = (((t + reach) * r).max(0.0) as usize).min(x.len());
    if b <= a + 4 * win {
        return None;
    }
    // Energy of the first difference (the attack is in the highs).
    let e: Vec<f64> = (a..b - win)
        .step_by(hop)
        .map(|s| {
            let sum: f64 = (s.max(1)..s + win)
                .map(|i| {
                    let d = f64::from(x[i] - x[i - 1]);
                    d * d
                })
                .sum();
            (sum + 1e-9).ln()
        })
        .collect();
    let mut best = (0usize, 0.0f64);
    for i in 2..e.len() {
        let far = ((a + i * hop) as f64 / r - t) / reach;
        let rise = (e[i] - e[i - 2]) * (1.0 - 0.5 * far * far);
        if rise > best.1 {
            best = (i, rise);
        }
    }
    // A clear rise (more than 6 dB in 2 ms).
    (best.1 > 1.4).then(|| (a + best.0 * hop) as f64 / r)
}

/// Beats on their attacks; those without one, or far off their neighbours,
/// where an even pulse would have them.
#[allow(clippy::needless_range_loop)]
pub(crate) fn refine(x: &[f32], rate: u32, beats: &[f64]) -> Vec<f64> {
    let found: Vec<(f64, f64)> = beats
        .iter()
        .map(|b| match attack(x, rate, *b, 0.04) {
            Some(t) => (t, 1.0),
            None => (*b, 0.08),
        })
        .collect();
    // A single hit beside the pulse (a fill, a flam) does not pull the click.
    let mut v: Vec<(f64, f64)> = found.clone();
    // How much each beat holds the steps before and after it alike.
    let mut hold = vec![0.12; found.len()];
    for i in 2..found.len().saturating_sub(2) {
        let even =
            (-found[i - 2].0 + 4.0 * found[i - 1].0 + 4.0 * found[i + 1].0 - found[i + 2].0) / 6.0;
        // Where the tempo changes it lies in the row of one side.
        let (before, after) = (
            2.0 * found[i - 1].0 - found[i - 2].0,
            2.0 * found[i + 1].0 - found[i + 2].0,
        );
        let in_row = |t: f64| (found[i].0 - t).abs() < 0.015;
        if (found[i].0 - even).abs() > 0.03 {
            match in_row(before) || in_row(after) {
                true => hold[i] = 0.002,
                false => v[i].1 = 0.25,
            }
        }
    }
    even(&v, &hold)
}

/// Times near those given (time, weight) whose steps change as little as
/// that allows: least squares with a price on the change of the steps,
/// `hold` for each beat between two.
#[allow(clippy::needless_range_loop)]
fn even(v: &[(f64, f64)], hold: &[f64]) -> Vec<f64> {
    let n = v.len();
    if n < 3 {
        return v.iter().map(|x| x.0).collect();
    }
    // Symmetric, two bands beside the diagonal; solved as L D L'.
    let (mut d, mut e, mut f) = (vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let mut y: Vec<f64> = v.iter().map(|(t, w)| t * w).collect();
    for (o, (_, w)) in d.iter_mut().zip(v) {
        *o = *w;
    }
    for i in 0..n - 2 {
        let k = hold[i + 1];
        d[i] += k;
        d[i + 1] += 4.0 * k;
        d[i + 2] += k;
        e[i] -= 2.0 * k;
        e[i + 1] -= 2.0 * k;
        f[i] += k;
    }
    for i in 0..n {
        let (di, ei, fi) = (d[i], e[i], f[i]);
        if i + 1 < n {
            let l = ei / di;
            d[i + 1] -= l * ei;
            if i + 2 < n {
                e[i + 1] -= l * fi;
            }
            y[i + 1] -= l * y[i];
            e[i] = l;
        }
        if i + 2 < n {
            let l = fi / di;
            d[i + 2] -= l * fi;
            y[i + 2] -= l * y[i];
            f[i] = l;
        }
    }
    for i in 0..n {
        y[i] /= d[i];
    }
    for i in (0..n).rev() {
        if i + 1 < n {
            y[i] -= e[i] * y[i + 1];
        }
        if i + 2 < n {
            y[i] -= f[i] * y[i + 2];
        }
    }
    y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_beat_without_an_attack_lies_between_its_neighbours() {
        let mut v: Vec<(f64, f64)> = (0..20).map(|i| (f64::from(i) * 0.5, 1.0)).collect();
        let same = even(&v, &[0.12; 20]);
        for (a, b) in same.iter().zip(&v) {
            assert!((a - b.0).abs() < 1e-9, "an even row stays as it is");
        }
        v[7] = (3.55, 0.05);
        let got = even(&v, &[0.12; 20]);
        assert!((got[7] - 3.5).abs() < 0.008, "{}", got[7]);
    }
}
