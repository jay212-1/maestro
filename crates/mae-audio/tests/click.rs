//! What comes out of the renderer: every click on its sample, nothing
//! allocated on the audio thread.
#![allow(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::panic)]

use mae_audio::render::{pair, Controller, Renderer};
use mae_audio::score::{Bus, Hit, Score};
use mae_core::show::{Click, Cue, Song, Tempo};
use mae_core::tempo::Timeline;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

struct Counting;

fn note() {
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        let _ = COUNT.try_with(|c| c.set(c.get() + 1));
    }
}

// SAFETY: defers to the system allocator; the bookkeeping never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note();
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        note();
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        note();
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// Render `frames` in changing block sizes; heap use while rendering.
fn render(r: &mut Renderer, out: &mut Vec<f32>, frames: usize, channels: usize) -> u64 {
    let sizes = [64usize, 333, 512, 1, 1000, 127];
    let (mut left, mut i) = (frames, 0);
    let before = COUNT.with(Cell::get);
    while left > 0 {
        let n = sizes[i % sizes.len()].min(left);
        let mut buf = vec![0.0; n * channels];
        COUNTING.with(|c| c.set(true));
        r.render(&mut buf, channels);
        COUNTING.with(|c| c.set(false));
        out.extend(buf);
        left -= n;
        i += 1;
    }
    COUNT.with(Cell::get) - before
}

fn setup() -> (Controller, Renderer) {
    let (c, r) = pair(48_000);
    c.set_bus(0, &[0], 1.0);
    c.set_bus(1, &[1], 1.0);
    (c, r)
}

/// One-sample sounds: the output shows exactly where they start.
fn impulses(at: &[u64]) -> Arc<Score> {
    Arc::new(Score {
        hits: at
            .iter()
            .map(|at| Hit {
                at: *at,
                sound: 0,
                bus: Bus::Click,
                gain: 0.5,
            })
            .collect(),
        sounds: vec![Arc::new(vec![1.0])],
        end: at.last().map_or(0, |a| a + 1),
    })
}

fn peaks(out: &[f32], channel: usize) -> Vec<u64> {
    out.chunks(2)
        .enumerate()
        .filter(|(_, f)| f[channel] != 0.0)
        .map(|(i, _)| i as u64)
        .collect()
}

#[test]
fn every_click_is_on_its_sample() {
    // A glide, an odd meter, a tempo that is no whole number of samples.
    let t = |bar, bpm, beats, unit, ramp| Tempo {
        bar,
        bpm,
        beats,
        unit,
        ramp,
    };
    let song = Song {
        bars: 60,
        tempo: vec![
            t(1, 93.7, 4, 4, false),
            t(9, 93.7, 7, 8, true),
            t(21, 141.3, 4, 4, false),
        ],
        ..Song::default()
    };
    let time = Timeline::new(&song);
    let want: Vec<u64> = time
        .beats
        .iter()
        .map(|b| (b.t * 48_000.0).round() as u64)
        .collect();
    let (mut c, mut r) = setup();
    assert!(c.play(impulses(&want), 1000));
    let mut out = Vec::new();
    render(&mut r, &mut out, (time.end * 48_000.0) as usize + 2000, 2);
    let got: Vec<u64> = peaks(&out, 0).iter().map(|p| p - 1000).collect();
    assert_eq!(got, want);
    assert!(peaks(&out, 1).is_empty(), "the click stays on its output");
}

#[test]
fn announcements_have_their_own_output() {
    let song = Song {
        bars: 2,
        count_in: 0,
        cues: vec![Cue {
            bar: 2,
            audio: "x.wav".into(),
            ..Cue::default()
        }],
        ..Song::default()
    };
    let time = Timeline::new(&song);
    let s = Score::new(&song, &time, &Click::default(), 48_000, |f| {
        assert_eq!(f, "x.wav");
        Some(Arc::new(vec![0.5; 10]))
    });
    let (mut c, mut r) = setup();
    c.play(Arc::new(s), 0);
    let mut out = Vec::new();
    render(&mut r, &mut out, 200_000, 2);
    // Four beats before bar 2: at the start.
    assert_eq!(peaks(&out, 1), (0..10).collect::<Vec<_>>());
}

#[test]
fn joins_in_the_middle_and_skips_what_is_past() {
    let (mut c, mut r) = setup();
    c.play(impulses(&[0, 1000, 2000, 3000]), -1500);
    let mut out = Vec::new();
    render(&mut r, &mut out, 4000, 2);
    assert_eq!(peaks(&out, 0), [500, 1500]);
}

#[test]
fn stopping_is_quick_and_smooth() {
    let (mut c, mut r) = setup();
    let long = Arc::new(Score {
        hits: vec![Hit {
            at: 0,
            sound: 0,
            bus: Bus::Click,
            gain: 1.0,
        }],
        sounds: vec![Arc::new(vec![0.8; 48_000])],
        end: 48_000,
    });
    c.play(long, 0);
    let mut out = Vec::new();
    render(&mut r, &mut out, 4800, 2);
    c.stop();
    render(&mut r, &mut out, 4800, 2);
    let ch: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
    assert!((ch[4799] - 0.8).abs() < 1e-6);
    assert!(
        ch[4800 + 241..].iter().all(|x| *x == 0.0),
        "over after 5 ms"
    );
    assert!(ch[4700..].windows(2).all(|w| (w[0] - w[1]).abs() < 0.01));
}

#[test]
fn the_audio_thread_never_touches_the_heap() {
    let song = Song {
        bars: 100,
        subdivision: 4,
        tempo: vec![Tempo {
            bpm: 300.0,
            ..Tempo::default()
        }],
        ..Song::default()
    };
    let time = Timeline::new(&song);
    let (mut c, mut r) = setup();
    let (mut out, mut used) = (Vec::new(), 0);
    let weak: Vec<_> = (0..60)
        .map(|i| {
            let s = Arc::new(Score::new(&song, &time, &Click::default(), 48_000, |_| {
                None
            }));
            let weak = Arc::downgrade(&s);
            c.play(s, (i * 4000) as i64);
            if i % 3 == 0 {
                c.stop();
                c.stop();
            }
            // Often faster than a fade takes.
            used += render(&mut r, &mut out, if i % 2 == 0 { 100 } else { 4000 }, 2);
            c.set_bus(0, &[0, 1], i as f32 / 60.0);
            weak
        })
        .collect();
    c.stop();
    used += render(&mut r, &mut out, 4000, 2);
    assert_eq!(used, 0);
    c.clean();
    assert!(weak.iter().all(|w| w.upgrade().is_none()), "all freed here");
    assert!(out.iter().all(|x| x.abs() <= 1.0));
}

#[test]
fn a_spoken_count_in_starts_each_word_on_its_beat() {
    let song = Song {
        bars: 1,
        count_in: 1,
        spoken_count: true,
        tempo: vec![Tempo {
            beats: 3,
            ..Tempo::default()
        }],
        ..Song::default()
    };
    let time = Timeline::new(&song);
    let mut asked = Vec::new();
    let s = Score::new(&song, &time, &Click::default(), 48_000, |f| {
        asked.push(f.to_string());
        // Number 3 is missing; the others: a click, silence, then the word.
        (!f.ends_with("/3.wav")).then(|| {
            let mut x = vec![0.0; 4800];
            x[0] = 0.4;
            x.extend((0..4800).map(|i| 0.5 * (i as f32 * 0.07).sin()));
            Arc::new(x)
        })
    });
    assert_eq!(
        asked,
        [
            "Announcements/Count-in/1.wav",
            "Announcements/Count-in/2.wav",
            "Announcements/Count-in/3.wav"
        ]
    );
    // Where a word's beat point (half its loudness) lands.
    let lands = |h: &Hit| {
        let x = &s.sounds[h.sound];
        h.at + x.iter().position(|v| v.abs() > 0.35 * 0.5).unwrap() as u64
    };
    let words: Vec<&Hit> = s.hits.iter().filter(|h| h.sound >= 3).collect();
    // Beats of the count-in at 120 BPM: 0, 0.5 s, 1 s; the third one clicks.
    assert_eq!(words.len(), 2);
    for (h, beat) in words.iter().zip([0u64, 24_000]) {
        assert!(lands(h).abs_diff(beat) < 300, "{} {beat}", lands(h));
    }
    assert!(s.hits.iter().any(|h| h.at == 48_000 && h.sound == 1));
    // The song's own bar clicks as before.
    assert!(s.hits.iter().any(|h| h.at == 72_000 && h.sound == 0));
}
