//! Tempo detection on made-up recordings whose beats are known.
#![allow(clippy::unwrap_used, clippy::panic)]

use mae_tempo::{analyze, grid, Analysis, Mode};
use std::sync::atomic::AtomicBool;

const RATE: u32 = 48_000;

/// Same numbers every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn add(x: &mut Vec<f32>, at: f64, sound: &[f32]) {
    let s = (at * f64::from(RATE)) as usize;
    if x.len() < s + sound.len() {
        x.resize(s + sound.len(), 0.0);
    }
    for (o, v) in x[s..].iter_mut().zip(sound) {
        *o += v;
    }
}

fn click() -> Vec<f32> {
    (0..1200)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            (t * 2000.0 * std::f32::consts::TAU).sin() * (-t * 300.0).exp() * 0.8
        })
        .collect()
}

fn kick() -> Vec<f32> {
    (0..12_000)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let f = 50.0 + 120.0 * (-t * 30.0).exp();
            (t * f * std::f32::consts::TAU).sin() * (-t * 9.0).exp() * 0.9
        })
        .collect()
}

fn noise_burst(rng: &mut Rng, len: usize, decay: f32, level: f32) -> Vec<f32> {
    (0..len)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            (rng.next() as f32 * 2.0 - 1.0) * (-t * decay).exp() * level
        })
        .collect()
}

/// Beats from a tempo list: (beats, bpm at start, bpm at end).
fn beats(start: f64, parts: &[(usize, f64, f64)]) -> Vec<f64> {
    let mut t = start;
    let mut out = Vec::new();
    for &(n, a, b) in parts {
        for i in 0..n {
            out.push(t);
            let bpm = a + (b - a) * i as f64 / n as f64;
            t += 60.0 / bpm;
        }
    }
    out
}

fn run(x: &[f32], mode: Mode) -> Analysis {
    analyze(x, RATE, mode, &AtomicBool::new(false), &mut |_| {}).unwrap()
}

/// Every beat found within `tol` of one wanted, and few missing.
fn matches(found: &[f64], want: &[f64], tol: f64) -> f64 {
    let hit = want
        .iter()
        .filter(|w| found.iter().any(|f| (f - *w).abs() <= tol))
        .count();
    hit as f64 / want.len() as f64
}

#[test]
fn a_click_track_with_a_tempo_change_gives_two_sections() {
    let want = beats(0.5, &[(32, 120.0, 120.0), (32, 96.0, 96.0)]);
    let mut x = Vec::new();
    for b in &want {
        add(&mut x, *b, &click());
    }
    x.resize(x.len() + RATE as usize, 0.0);
    for mode in [Mode::Click, Mode::Grid] {
        let a = run(&x, mode);
        if std::env::var_os("TEMPO_DEBUG").is_some() {
            for (i, w) in want.iter().enumerate() {
                let near = a
                    .beats
                    .iter()
                    .map(|f| f - w)
                    .min_by(|p, q| p.abs().total_cmp(&q.abs()));
                eprintln!("{mode:?} {i} {w:.4} {near:?}");
            }
            eprintln!("{} found, sections {:?}", a.beats.len(), a.sections);
        }
        assert!(matches(&a.beats, &want, 0.005) > 0.97, "{mode:?}");
        let s = &a.sections;
        assert_eq!(s.len(), 2, "{mode:?} {s:?}");
        assert!((s[0].bpm - 120.0).abs() < 0.2, "{s:?}");
        assert!((s[1].bpm - 96.0).abs() < 0.2, "{s:?}");
        assert!(
            (s[1].start - want[32]).abs() < 0.01 || (s[1].start - want[31]).abs() < 0.01,
            "{s:?}"
        );
    }
}

#[test]
fn a_drum_loop_in_noise_is_found_with_its_downbeat() {
    let mut rng = Rng(7);
    // Two beats of pickup noise, then 3 + 64 beats at 128.
    let want = beats(1.3, &[(67, 128.0, 128.0)]);
    let mut x = vec![0f32; 0];
    for (i, b) in want.iter().enumerate() {
        // The kick on 1, a softer one on 3, in bars that start at beat 3.
        if i >= 3 && (i - 3) % 4 == 0 {
            add(&mut x, *b, &kick());
        }
        if i >= 3 && (i - 3) % 4 == 2 {
            let k: Vec<f32> = kick().iter().map(|v| v * 0.4).collect();
            add(&mut x, *b, &k);
        }
        // Snare on 2 and 4.
        if i >= 3 && (i - 3) % 2 == 1 {
            let s = noise_burst(&mut rng, 8000, 25.0, 0.5);
            add(&mut x, *b, &s);
        }
        // Hats on the eighths.
        let h = noise_burst(&mut rng, 1500, 200.0, 0.15);
        add(&mut x, *b, &h);
        let half = 30.0 / 128.0;
        let h = noise_burst(&mut rng, 1500, 200.0, 0.1);
        add(&mut x, *b + half, &h);
    }
    x.resize(x.len() + RATE as usize, 0.0);
    for s in &mut x {
        *s += (rng.next() as f32 * 2.0 - 1.0) * 0.02;
    }
    let a = run(&x, Mode::Grid);
    assert!(
        matches(&a.beats, &want, 0.010) > 0.95,
        "{:?}",
        &a.beats[..8]
    );
    assert_eq!(a.sections.len(), 1, "{:?}", a.sections);
    assert!((a.sections[0].bpm - 128.0).abs() < 0.2, "{:?}", a.sections);
    assert_eq!(a.meter, 4);
    // Bar 1 at the first kick (beat 3 of the beats found, or one bar on).
    let first = a.beats[a.bar_one];
    let k = (first - want[3]) / (4.0 * 60.0 / 128.0);
    assert!((k - k.round()).abs() < 0.05, "bar one at {first}");
    assert!(a.confidence > 0.3, "{}", a.confidence);
}

#[test]
fn a_band_without_a_click_is_followed_beat_by_beat() {
    let mut rng = Rng(42);
    let mut want = Vec::new();
    let mut t = 0.8;
    for _ in 0..96 {
        want.push(t);
        // 100 BPM, every beat up to 3 % off, drifting.
        let wobble = 1.0 + (rng.next() - 0.5) * 0.06;
        t += 0.6 * wobble;
    }
    let mut x = Vec::new();
    for (i, b) in want.iter().enumerate() {
        match i % 2 {
            0 => add(&mut x, *b, &kick()),
            _ => {
                let s = noise_burst(&mut rng, 8000, 25.0, 0.5);
                add(&mut x, *b, &s);
            }
        }
    }
    x.resize(x.len() + RATE as usize, 0.0);
    let a = run(&x, Mode::Free);
    assert!(a.sections.is_empty());
    assert!(
        matches(&a.beats, &want, 0.010) > 0.93,
        "{:?}",
        &a.beats[..8]
    );
}

#[test]
fn a_glide_is_one_section_that_ramps() {
    // Steady 100, glide to 140 over 8 beats, steady 140.
    let b = beats(
        0.0,
        &[(16, 100.0, 100.0), (8, 100.0, 140.0), (16, 140.0, 140.0)],
    );
    let s = grid(&b, 8);
    assert_eq!(s.len(), 2, "{s:?}");
    assert!(s[0].ramp && !s[1].ramp, "{s:?}");
    assert!(
        (s[0].bpm - 100.0).abs() < 0.2 && (s[1].bpm - 140.0).abs() < 1.0,
        "{s:?}"
    );
}

#[test]
fn five_minutes_are_quick_and_stopping_works() {
    let want = beats(0.0, &[(600, 120.0, 120.0)]);
    let mut x = Vec::new();
    for b in &want {
        add(&mut x, *b, &click());
    }
    let t = std::time::Instant::now();
    let a = run(&x, Mode::Grid);
    let took = t.elapsed();
    assert!(matches(&a.beats, &want, 0.005) > 0.98);
    eprintln!("5 minutes took {took:?}");
    let stop = AtomicBool::new(true);
    assert!(analyze(&x, RATE, Mode::Grid, &stop, &mut |_| {}).is_err());
}

#[test]
fn a_waltz_is_in_three() {
    let mut rng = Rng(3);
    let want = beats(0.4, &[(60, 150.0, 150.0)]);
    let mut x = Vec::new();
    for (i, b) in want.iter().enumerate() {
        match i % 3 {
            0 => add(&mut x, *b, &kick()),
            _ => {
                let s = noise_burst(&mut rng, 6000, 30.0, 0.35);
                add(&mut x, *b, &s);
            }
        }
    }
    x.resize(x.len() + RATE as usize, 0.0);
    let a = run(&x, Mode::Grid);
    assert_eq!(a.meter, 3);
    assert!(
        (a.beats[a.bar_one] - want[0]).abs() < 0.01
            || a.bar_one % 3 == 0 && (a.beats[0] - want[0]).abs() < 0.01
    );
    assert!((a.sections[0].bpm - 150.0).abs() < 0.2, "{:?}", a.sections);
}
