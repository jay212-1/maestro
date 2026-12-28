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
    guided(x, mode, &[])
}

fn guided(x: &[f32], mode: Mode, taps: &[f64]) -> Analysis {
    analyze(x, RATE, mode, taps, &AtomicBool::new(false), &mut |_| {}).unwrap()
}

/// `n` beats from `start` on; `bpm` says how fast it is at beat `i`.
fn played(start: f64, n: usize, bpm: impl Fn(usize) -> f64) -> Vec<f64> {
    let mut t = start;
    (0..n)
        .map(|i| {
            let at = t;
            t += 60.0 / bpm(i);
            at
        })
        .collect()
}

fn scaled(x: &[f32], by: f32) -> Vec<f32> {
    x.iter().map(|v| v * by).collect()
}

/// A band on these beats in 4/4: kick on 1 and 3, snare on 2 and 4, a soft
/// hat on the eighths (`hat`: how loud). `level`: how loud it plays at beat `i`.
fn band(want: &[f64], hat: f32, level: impl Fn(usize) -> f32) -> Vec<f32> {
    let mut rng = Rng(11);
    let mut x = Vec::new();
    for (i, b) in want.iter().enumerate() {
        let l = level(i);
        let main = match i % 4 {
            0 => kick(),
            2 => scaled(&kick(), 0.8),
            _ => noise_burst(&mut rng, 8000, 25.0, 0.5),
        };
        add(&mut x, *b, &scaled(&main, l));
        if let Some(next) = want.get(i + 1) {
            let h = noise_burst(&mut rng, 1500, 200.0, hat * l);
            add(&mut x, (b + next) / 2.0, &h);
        }
    }
    x.resize(x.len() + RATE as usize / 2, 0.0);
    x
}

/// Found and wanted beats as one share: beats missing count, and beats too many.
fn score(found: &[f64], want: &[f64], tol: f64) -> f64 {
    matches(found, want, tol).min(matches(want, found, tol))
}

/// Every beat found within `tol` of one wanted, and few missing.
fn matches(found: &[f64], want: &[f64], tol: f64) -> f64 {
    let hit = want
        .iter()
        .filter(|w| found.iter().any(|f| (f - *w).abs() <= tol))
        .count();
    hit as f64 / want.len().max(1) as f64
}

#[test]
fn a_click_track_with_a_tempo_change_gives_two_sections() {
    let want = beats(0.5, &[(32, 120.0, 120.0), (32, 96.0, 96.0)]);
    let mut x = Vec::new();
    for b in &want {
        add(&mut x, *b, &click());
    }
    x.resize(x.len() + RATE as usize, 0.0);
    for mode in [Mode::Click, Mode::Music] {
        let a = run(&x, mode);
        assert!(matches(&a.beats, &want, 0.005) > 0.97, "{mode:?}");
        let s = &a.sections;
        assert_eq!(s.len(), 2, "{mode:?} {s:?}");
        assert!((s[0].bpm - 120.0).abs() < 0.2, "{s:?}");
        assert!((s[1].bpm - 96.0).abs() < 0.2, "{s:?}");
        assert!(!a.floating, "{mode:?}");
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
    let a = run(&x, Mode::Music);
    assert!(matches(&a.beats, &want, 0.010) > 0.95, "{:?}", a.beats);
    assert_eq!(a.sections.len(), 1, "{:?}", a.sections);
    assert!((a.sections[0].bpm - 128.0).abs() < 0.2, "{:?}", a.sections);
    assert!(!a.floating);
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
    let a = run(&x, Mode::Music);
    assert!(matches(&a.beats, &want, 0.010) > 0.93, "{:?}", a.beats);
}

#[test]
fn a_glide_is_a_section_of_its_own() {
    // Steady 100, glide to 140 over 8 beats, steady 140.
    let b = beats(
        0.0,
        &[(16, 100.0, 100.0), (8, 100.0, 140.0), (16, 140.0, 140.0)],
    );
    let s = grid(&b, 8);
    assert_eq!(s.len(), 3, "{s:?}");
    assert!(!s[0].ramp && s[1].ramp && !s[2].ramp, "{s:?}");
    // It starts at the tempo before it, where the steady part ends.
    assert_eq!(s[0].bpm, s[1].bpm);
    assert!((14..=20).contains(&s[1].start_beat), "{s:?}");
    assert!((20..=26).contains(&s[2].start_beat), "{s:?}");
    assert!((s[0].bpm - 100.0).abs() < 1.0, "{s:?}");
    assert!((s[2].bpm - 140.0).abs() < 2.0, "{s:?}");
}

#[test]
fn five_minutes_are_quick_and_stopping_works() {
    let want = beats(0.0, &[(600, 120.0, 120.0)]);
    let mut x = Vec::new();
    for b in &want {
        add(&mut x, *b, &click());
    }
    let t = std::time::Instant::now();
    let a = run(&x, Mode::Music);
    let took = t.elapsed();
    assert!(matches(&a.beats, &want, 0.005) > 0.98);
    eprintln!("5 minutes took {took:?}");
    let stop = AtomicBool::new(true);
    assert!(analyze(&x, RATE, Mode::Music, &[], &stop, &mut |_| {}).is_err());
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
    let a = run(&x, Mode::Music);
    assert_eq!(a.meter, 3);
    assert!(
        (a.beats[a.bar_one] - want[0]).abs() < 0.01
            || a.bar_one % 3 == 0 && (a.beats[0] - want[0]).abs() < 0.01
    );
    assert!((a.sections[0].bpm - 150.0).abs() < 0.2, "{:?}", a.sections);
}

#[test]
fn rubato_is_followed_and_floats() {
    // 15 % faster and slower again, every 32 beats.
    let want = played(0.5, 128, |i| {
        100.0 * (1.0 + 0.15 * (i as f64 / 32.0 * std::f64::consts::TAU).sin())
    });
    let a = run(&band(&want, 0.1, |_| 1.0), Mode::Music);
    assert!(score(&a.beats, &want, 0.03) > 0.9, "{:?}", a.beats);
    assert!(a.floating, "{:?}", a.sections);
}

#[test]
fn slowing_down_and_a_tempo() {
    // Steady, 8 beats slowing down to two thirds, then as before.
    let want = played(0.5, 104, |i| match i {
        48..=55 => 120.0 - 5.0 * (i - 47) as f64,
        _ => 120.0,
    });
    let a = run(&band(&want, 0.1, |_| 1.0), Mode::Music);
    assert!(score(&a.beats, &want, 0.03) > 0.9, "{:?}", a.beats);
    let (first, last) = (a.sections[0], a.sections[a.sections.len() - 1]);
    assert!((first.bpm - 120.0).abs() < 1.0, "{:?}", a.sections);
    assert!((last.bpm - 120.0).abs() < 1.0, "{:?}", a.sections);
}

#[test]
fn a_jump_to_another_tempo_is_two_sections() {
    let want = beats(0.5, &[(64, 92.0, 92.0), (64, 126.0, 126.0)]);
    let a = run(&band(&want, 0.1, |_| 1.0), Mode::Music);
    assert!(score(&a.beats, &want, 0.03) > 0.93, "{:?}", a.beats);
    let steady: Vec<f64> = a
        .sections
        .iter()
        .filter(|s| !s.ramp)
        .map(|s| s.bpm)
        .collect();
    assert!((steady[0] - 92.0).abs() < 1.0, "{:?}", a.sections);
    let last = steady[steady.len() - 1];
    assert!((last - 126.0).abs() < 1.0, "{:?}", a.sections);
    assert!(!a.floating, "{:?}", a.sections);
}

#[test]
fn a_quiet_verse_counts_like_a_loud_chorus() {
    let want = beats(0.5, &[(96, 104.0, 104.0)]);
    // The verse 26 dB below the chorus.
    let a = run(
        &band(&want, 0.1, |i| if i < 48 { 0.05 } else { 1.0 }),
        Mode::Music,
    );
    assert!(score(&a.beats[..], &want, 0.03) > 0.93, "{:?}", a.beats);
    assert!(
        matches(&a.beats, &want[..48], 0.03) > 0.9,
        "the verse: {:?}",
        a.beats
    );
    assert!(!a.floating, "{:?}", a.sections);
}

#[test]
fn syncopation_does_not_move_the_beat() {
    let want = beats(0.5, &[(96, 116.0, 116.0)]);
    let mut x = band(&want, 0.15, |_| 1.0);
    // A bass drum between the beats, before each 3 and each 1.
    let half = 30.0 / 116.0;
    for b in want.iter().skip(1).step_by(2).take(47) {
        add(&mut x, b + half, &scaled(&kick(), 0.7));
    }
    let a = run(&x, Mode::Music);
    assert!(score(&a.beats, &want, 0.03) > 0.93, "{:?}", a.beats);
}

#[test]
fn a_slow_ballad_is_not_counted_in_eighths() {
    let want = beats(0.5, &[(64, 68.0, 68.0)]);
    let a = run(&band(&want, 0.08, |_| 1.0), Mode::Music);
    assert!(score(&a.beats, &want, 0.03) > 0.9, "{:?}", a.beats);
    assert!((a.sections[0].bpm - 68.0).abs() < 0.5, "{:?}", a.sections);
}

#[test]
fn taps_say_which_beat_is_meant() {
    // Eighths as loud as the beats: 75 or 150, nobody can know.
    let eighths = beats(0.5, &[(128, 150.0, 150.0)]);
    let mut x = Vec::new();
    for b in &eighths {
        add(&mut x, *b, &click());
    }
    x.resize(x.len() + RATE as usize, 0.0);
    let slow: Vec<f64> = eighths.iter().step_by(2).copied().collect();
    for (name, want) in [("slow", &slow), ("fast", &eighths)] {
        // A few beats from the middle, a little late and uneven.
        let mut rng = Rng(5);
        let from = want.len() / 2;
        let taps: Vec<f64> = want[from..from + 12]
            .iter()
            .map(|t| t + 0.03 + (rng.next() - 0.5) * 0.03)
            .collect();
        let a = guided(&x, Mode::Music, &taps);
        assert!(score(&a.beats, want, 0.03) > 0.9, "{name}: {:?}", a.beats);
    }
}

#[test]
fn taps_that_are_no_beats_do_no_harm() {
    let want = beats(0.5, &[(48, 120.0, 120.0)]);
    let x = band(&want, 0.1, |_| 1.0);
    for taps in [
        vec![3.0],
        vec![f64::NAN, -4.0, f64::INFINITY],
        vec![1.0, 9.0, 18.0],
        vec![1e9, 1e9 + 0.5, 1e9 + 1.0],
    ] {
        let a = guided(&x, Mode::Music, &taps);
        assert!(
            score(&a.beats, &want, 0.03) > 0.9,
            "{taps:?}: {:?}",
            a.beats
        );
    }
}

#[test]
fn silence_and_scraps_have_no_beats_and_no_trouble() {
    let second = RATE as usize;
    let nan = vec![f32::NAN; second];
    for (x, what) in [
        (vec![], "nothing"),
        (vec![0.0; 1], "one sample"),
        (vec![0.0; second * 20], "silence"),
        (nan, "no numbers"),
    ] {
        for mode in [Mode::Music, Mode::Click] {
            for taps in [vec![], vec![0.5, 1.0, 1.5, 2.0]] {
                let a = guided(&x, mode, &taps);
                assert!(a.beats.is_empty(), "{what}: {:?}", a.beats);
                assert!(a.sections.is_empty() && !a.floating && a.bar_one == 0);
                assert_eq!(a.meter, 4, "{what}");
            }
        }
    }
    // Too short to have a tempo: whatever comes out is in order.
    for n in [1, 100, 5_000, second / 2, second] {
        let mut x = vec![0f32; n];
        x[n / 2] = 1.0;
        for mode in [Mode::Music, Mode::Click] {
            let a = guided(&x, mode, &[]);
            assert!(a.beats.iter().all(|b| b.is_finite() && *b >= 0.0));
            assert!(a.beats.windows(2).all(|w| w[0] < w[1]), "{:?}", a.beats);
            assert!(!a.floating);
        }
    }
    assert!(analyze(
        &[1.0; 100],
        0,
        Mode::Music,
        &[],
        &AtomicBool::new(false),
        &mut |_| {}
    )
    .unwrap()
    .beats
    .is_empty());
}

#[test]
fn damaged_samples_do_not_hide_the_beat() {
    let want = beats(0.5, &[(48, 120.0, 120.0)]);
    let mut x = band(&want, 0.1, |_| 1.0);
    for i in (0..x.len()).step_by(100_003) {
        x[i] = if i % 2 == 0 { f32::NAN } else { f32::INFINITY };
    }
    let a = run(&x, Mode::Music);
    assert!(score(&a.beats, &want, 0.03) > 0.9, "{:?}", a.beats);
}
