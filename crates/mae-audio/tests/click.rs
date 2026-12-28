//! Every click on its sample, and what comes out of the renderer: the stream
//! as it is, nothing allocated on the audio thread.
#![allow(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::panic)]

use mae_audio::render::{pair, Controller, Renderer};
use mae_audio::score::{Bus, Hit, Score};
use mae_core::show::{Click, Cue, Song, Tempo};
use mae_core::tempo::Timeline;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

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

const RATE: u32 = 48_000;

/// Render `frames` in changing block sizes; heap use while rendering.
fn render(r: &mut Renderer, out: &mut Vec<f32>, frames: usize, channels: usize) -> u64 {
    let sizes = [64usize, 333, 512, 1, 1000, 127];
    let (mut left, mut i) = (frames, 0);
    let before = COUNT.with(Cell::get);
    while left > 0 {
        let n = sizes[i % sizes.len()].min(left);
        let mut buf = vec![0.0; n * channels];
        COUNTING.with(|c| c.set(true));
        r.stamp(Duration::ZERO);
        r.render(&mut buf, channels);
        COUNTING.with(|c| c.set(false));
        out.extend(buf);
        left -= n;
        i += 1;
    }
    COUNT.with(Cell::get) - before
}

/// Send a stream of these stereo frames.
fn play(c: &mut Controller, frames: &[[f32; 2]]) {
    let (mut tx, rx) = rtrb::RingBuffer::new(frames.len() * 2);
    for x in frames.iter().flatten() {
        tx.push(*x).unwrap();
    }
    assert!(c.stream(rx));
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
        .map(|b| (b.t * f64::from(RATE)).round() as u64)
        .collect();
    let s = Score::new(&song, &time, &Click::default(), RATE, |_| None);
    let got: Vec<u64> = s.hits.iter().map(|h| h.at).collect();
    assert_eq!(got, want);
    assert!(s.hits.iter().all(|h| h.bus == Bus::Click));
}

#[test]
fn announcements_are_apart_from_the_click() {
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
    let s = Score::new(&song, &time, &Click::default(), RATE, |f| {
        assert_eq!(f, "x.wav");
        Some(Arc::new(vec![0.5; 10]))
    });
    let said: Vec<&Hit> = s.hits.iter().filter(|h| h.bus == Bus::Say).collect();
    assert_eq!(said.len(), 1);
    // Four beats before bar 2: at the start.
    assert_eq!(said[0].at, 0);
    assert_eq!(s.sounds[said[0].sound].len(), 10);
}

#[test]
fn a_stream_is_heard_on_the_first_two_outputs() {
    let frames: Vec<[f32; 2]> = (0..3000)
        .map(|i| [i as f32 / 4000.0, -(i as f32) / 8000.0])
        .collect();
    let (mut c, mut r) = pair(RATE);
    play(&mut c, &frames);
    let mut out = Vec::new();
    render(&mut r, &mut out, 4000, 4);
    for (i, f) in out.chunks(4).enumerate() {
        let want = frames.get(i).copied().unwrap_or_default();
        assert_eq!(f, [want[0], want[1], 0.0, 0.0], "frame {i}");
    }
    assert_eq!((c.streamed(), c.clock()), (3000, 4000));
    // One output: both sides on it.
    play(&mut c, &[[0.5, 0.25]]);
    let mut out = Vec::new();
    render(&mut r, &mut out, 2, 1);
    assert_eq!(out, [0.375, 0.0]);
    assert_eq!(c.streamed(), 1, "counted from its own start");
}

#[test]
fn ending_is_quick_and_smooth() {
    let (mut c, mut r) = pair(RATE);
    play(&mut c, &[[0.8, 0.8]; 9600]);
    let mut out = Vec::new();
    render(&mut r, &mut out, 4800, 2);
    assert!(c.end_stream());
    render(&mut r, &mut out, 4800, 2);
    let ch: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
    assert!((ch[4799] - 0.8).abs() < 1e-6);
    assert!(
        ch[4800 + 242..].iter().all(|x| *x == 0.0),
        "over after 5 ms"
    );
    assert!(ch[4700..].windows(2).all(|w| (w[0] - w[1]).abs() < 0.01));
    // The next one is as loud as ever.
    play(&mut c, &[[0.8, 0.8]; 10]);
    let mut out = Vec::new();
    render(&mut r, &mut out, 10, 2);
    assert_eq!(out, [0.8; 20]);
}

#[test]
fn the_position_is_what_is_heard_not_what_was_rendered() {
    let (mut c, mut r) = pair(RATE);
    play(&mut c, &[[0.1, 0.1]; 9600]);
    let mut buf = vec![0.0; 9600];
    assert_eq!(c.heard(Instant::now()), 0.0);
    // The device takes the stream, then holds back a second of sound.
    r.render(&mut buf, 2);
    r.stamp(Duration::from_secs(1));
    let now = Instant::now();
    r.render(&mut buf, 2);
    assert_eq!(c.streamed(), 9600);
    assert_eq!(c.heard(now), 0.0);
    // 4800 frames were rendered at the stamp: heard one second after it.
    let at = c.heard(now + Duration::from_secs(1));
    assert!((4800.0..4900.0).contains(&at), "{at}");
    // Never further than what there is.
    assert_eq!(c.heard(now + Duration::from_secs(9)), 9600.0);
}

#[test]
fn the_audio_thread_never_touches_the_heap() {
    let (mut c, mut r) = pair(RATE);
    let (mut out, mut used) = (Vec::new(), 0);
    let feeds: Vec<_> = (0..60)
        .map(|i| {
            let (mut tx, rx) = rtrb::RingBuffer::new(4000);
            for _ in 0..4000 {
                tx.push(0.5f32).unwrap();
            }
            assert!(c.stream(rx));
            if i % 3 == 0 {
                c.end_stream();
                c.end_stream();
            }
            // Often faster than a fade takes.
            used += render(&mut r, &mut out, if i % 2 == 0 { 100 } else { 4000 }, 2);
            tx
        })
        .collect();
    c.end_stream();
    used += render(&mut r, &mut out, 4000, 2);
    assert_eq!(used, 0);
    c.clean();
    assert!(feeds.iter().all(|t| t.is_abandoned()), "all freed here");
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
